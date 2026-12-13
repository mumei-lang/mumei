#!/usr/bin/env python3
"""Recompute the stage-3 head coverage inventory from pinned raw observations."""

from __future__ import annotations

import base64
import gzip
import hashlib
import io
import json
import re
import sys
from collections import Counter
from pathlib import Path

from verify_machine_tv_f0_measurement import (
    MAX_JSON_DOCUMENT_BYTES,
    independent_totals,
    is_sha256_hex,
    outcome_counts,
    strict_json_load_bytes,
    verify_case_cohort_bindings,
)

MODES = {"advisory": "opt_in_advisory", "required": "required_fail_closed"}
VARIANTS = ("fixed", "buggy")
SCHEMA = "mumei.machine-tv-stage3-head-measurement/v1"
ARTIFACTS = (
    "machine_tv_bench.json",
    "retained-observations.json.gz",
    "toolchain.json",
    "machine-tv-controls.log.gz",
)
CONTROLS = {
    "direct": "array_parameter_sib_displacement_composition_matches_independent_reference_semantics",
    "copy": "sib_pointer_copy_base_reads_the_same_array_element",
    "composed": "array_parameter_leaq_composed_load_matches_independent_reference_semantics",
    "fallback": "array_parameter_leaq_non_eight_scales_read_disconnected_input_memory",
    "store_rejection": "caller_array_reads_agree_but_real_byte_stores_remain_outside_profile",
    "boundary_mismatch_rejection": "tampered_boundary_states_are_rejected_as_mismatches_in_every_enabled_mode",
    "unencodable_rejection": "sib_rsp_index_and_unencodable_scale_are_fail_closed",
    "real_byte_decode": "real_byte_decode_replay_matches_independent_scale_one_semantics",
}


def require(condition: bool, label: str) -> None:
    if not condition:
        raise ValueError(label)


def keys(doc: object, expected, label: str) -> None:
    require(isinstance(doc, dict) and set(doc) == set(expected), f"{label}: unexpected shape")


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def strict_json(text: str) -> object:
    return strict_json_load_bytes(text.encode())


def decompress(data: bytes) -> bytes:
    with gzip.GzipFile(fileobj=io.BytesIO(data)) as stream:
        result = stream.read(MAX_JSON_DOCUMENT_BYTES + 1)
    require(len(result) <= MAX_JSON_DOCUMENT_BYTES, "expanded artifact exceeds byte cap")
    return result


def invocation(doc: dict) -> None:
    keys(doc, {"exit", "stdout", "stderr"}, "invocation")
    require(type(doc["exit"]) is int, "invocation: invalid exit code")
    require(all(isinstance(doc[k], str) for k in ("stdout", "stderr")), "invocation: invalid output")


def summarize(bench: dict, raw: dict, control_log: str, toolchain: dict) -> dict:
    require(bench["schema_version"] == "mumei-demo.machine-tv-bench/v1", "benchmark schema mismatch")
    require(bench["settings"] == {"jobs": 8, "timeout_seconds": 300, "model_calls": 0},
            "measurement settings mismatch")
    cases = {c["id"]: c for c in bench["cases"]}
    require(len(cases) == len(bench["cases"]), "benchmark: duplicate case ID")
    require(bench["toolchain"] == {"status": "observed", "observation": toolchain},
            "benchmark/toolchain mismatch")
    require(toolchain["solvers"]["z3"] == {"binding": "linked", "version": "4.14.1.0"},
            "unexpected linked Z3")
    keys(raw, {"machine_tv_bench_sha256", "mumei_binary_sha256", "objdump_version", "records"},
         "observations")
    invocation(raw["objdump_version"])
    require(raw["objdump_version"]["exit"] == 0
            and re.search(r"\bLLVM version 17\.", raw["objdump_version"]["stdout"]) is not None,
            "objdump version not observed")
    expected = {(case_id, v) for case_id, c in cases.items()
                for v in VARIANTS if c[v]["native"].get("build_id") is not None}
    records = {}
    independent = []
    not_performed = {mode: Counter() for mode in MODES}
    read_only_sites = {mode: {} for mode in MODES}
    without_descriptors = {mode: {} for mode in MODES}
    for record in raw["records"]:
        keys(record, {"id", "variant", "build_id", "source", "bundle_manifest", "object_base64",
                      "object_sha256", "disassembly", "disassembly_sha256", "modes"}, "observation")
        case_id, variant = pair = (record["id"], record["variant"])
        require(pair in expected and pair not in records, "unexpected/duplicate build record")
        case = cases[case_id]
        records[pair] = record
        build_id = case[variant]["native"]["build_id"]
        require(record["build_id"] == build_id == sha(record["bundle_manifest"].encode()),
                "bundle build ID mismatch")
        bundle = strict_json(record["bundle_manifest"])
        require(bundle["source"]["source_sha256"] == sha(record["source"].encode()),
                "source digest mismatch")
        obj = base64.b64decode(record["object_base64"], validate=True)
        require(obj.startswith(b"\x7fELF") and bundle["files"]["object"] ==
                {"sha256": record["object_sha256"], "bytes": len(obj)}
                and sha(obj) == record["object_sha256"], "object digest mismatch")
        invocation(record["disassembly"])
        require(record["disassembly"]["exit"] == 0
                and "file format elf64-x86-64" in record["disassembly"]["stdout"]
                and record["disassembly_sha256"] == sha(record["disassembly"]["stdout"].encode()),
                "object disassembly not observed")
        accepted = variant == "fixed" and case[variant]["native"]["outcome"] == "accepted"
        keys(record["modes"], MODES if accepted else (), "recheck modes")
        if not accepted:
            continue
        entry = {"id": case_id, "atom": case["atom"], "build_id": build_id,
                 "manifest_sha256": build_id}
        for mode, run in record["modes"].items():
            invocation(run)
            if not run["stdout"]:
                require(run["exit"] == 3 and bool(run["stderr"]), "recheck missing descriptor")
                without_descriptors[mode][case_id] = run["exit"]
                continue
            desc = strict_json(run["stdout"])
            require(desc["schema_version"] == "mumei.machine-code-tv/v1"
                    and desc["build_id"] == build_id, "recheck descriptor not bound")
            report = desc["independent_semantics"]
            require(report["mode"] == MODES[mode], "recheck mode mismatch")
            require(run["exit"] == 0 and report["mismatch_count"] == 0
                    and (mode != "required" or report["unchecked_instruction_count"] == 0),
                    "recheck verdict/report disagreement")
            excluded = desc["checks_not_performed"]
            require(isinstance(excluded, list) and all(isinstance(x, str) for x in excluded)
                    and len(set(excluded)) == len(excluded)
                    and excluded == desc["source_machine_tv"]["unchecked_domains"],
                    "recheck exclusion lists disagree")
            require(("machine_tv_independent_semantics" in excluded) ==
                    (report["status"] != "checked_all"), "independent exclusion mismatch")
            require(("machine_tv_independent_semantics" in desc["checks_performed"]) ==
                    (report["status"] == "checked_all"), "independent performed check mismatch")
            not_performed[mode].update(excluded)
            for role, fn in report["functions"].items():
                count = fn["checked_forms"].get("read_only_sib", 0)
                if count:
                    read_only_sites[mode].setdefault(case_id, {})[role] = count
            entry[mode] = {"exit": run["exit"], "stdout_json": desc}
        independent.append(entry)
    require(set(records) == expected, "missing build records")
    require(not any(without_descriptors.values()),
            f"recheck descriptor unavailable: {without_descriptors}")
    errors: list[str] = []
    verify_case_cohort_bindings(bench, independent, errors, require_production_admission=True)
    require(not errors, "; ".join(errors))
    for control in CONTROLS.values():
        require(re.search(rf"^test [\w:]+::{control} \.\.\. ok$", control_log, re.MULTILINE)
                is not None, f"control missing or failed: {control}")
    require(re.search(r"^test result: ok\. \d+ passed; 0 failed;", control_log, re.MULTILINE)
            is not None, "control suite did not pass")
    return {
        "default": {v: outcome_counts(bench, v) for v in VARIANTS},
        "false_acceptance": {v: sum(c[v]["z3"]["outcome"] == "refuted"
                                    and c[v]["native"]["outcome"] == "accepted"
                                    for c in cases.values()) for v in VARIANTS},
        "objects": dict(Counter(v for _, v in records)),
        "opt_in": {m: independent_totals(independent, m) for m in MODES},
        "not_performed_case_counts": {m: dict(not_performed[m]) for m in MODES},
        "read_only_sib": read_only_sites,
        "passing_controls": CONTROLS,
    }


def verify(path: Path) -> dict:
    manifest = strict_json_load_bytes(path.read_bytes())
    keys(manifest, {"schema_version", "artifacts", "measurement", "expected"}, "manifest")
    require(manifest["schema_version"] == SCHEMA, "unknown measurement schema")
    keys(manifest["artifacts"], ARTIFACTS, "artifact population")
    artifacts = {}
    for name, spec in manifest["artifacts"].items():
        keys(spec, {"sha256", "bytes"}, name)
        file = path.parent / name
        require(file.is_file() and not file.is_symlink(), f"{name}: not a regular evidence file")
        require(file.stat().st_size <= MAX_JSON_DOCUMENT_BYTES, f"{name}: artifact exceeds byte cap")
        data = file.read_bytes()
        require(spec == {"sha256": sha(data), "bytes": len(data)}, f"{name}: digest/size mismatch")
        artifacts[name] = data
    bench = strict_json_load_bytes(artifacts["machine_tv_bench.json"])
    raw = strict_json_load_bytes(decompress(artifacts["retained-observations.json.gz"]))
    measurement = manifest["measurement"]
    keys(measurement, {"mumei_commit", "demo_commit", "mumei_binary_sha256"}, "measurement")
    for key in ("mumei_commit", "demo_commit"):
        require(re.fullmatch(r"[0-9a-f]{40}", measurement[key]) is not None, f"bad {key}")
    require(bench["verifier"]["commit"] == measurement["mumei_commit"]
            and bench["demo"]["commit"] == measurement["demo_commit"]
            and bench["verifier"]["dirty"] is False and bench["demo"]["dirty"] is False,
            "benchmark revision mismatch or dirty worktree")
    require(is_sha256_hex(measurement["mumei_binary_sha256"])
            and measurement["mumei_binary_sha256"] == raw["mumei_binary_sha256"]
            and raw["machine_tv_bench_sha256"] == sha(artifacts["machine_tv_bench.json"]),
            "benchmark/binary binding mismatch")
    result = summarize(bench, raw, decompress(artifacts["machine-tv-controls.log.gz"]).decode(),
                       strict_json_load_bytes(artifacts["toolchain.json"]))
    require(result == manifest["expected"], "recomputed coverage differs from manifest")
    return result


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: verify_machine_tv_stage3_measurement.py MANIFEST.json", file=sys.stderr)
        return 2
    try:
        result = verify(Path(sys.argv[1]))
    except (EOFError, OSError, TypeError, KeyError, AttributeError, ValueError) as error:
        print(f"Stage-3 measurement evidence rejected: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, sort_keys=True))
    print("Stage-3 measurement evidence verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
