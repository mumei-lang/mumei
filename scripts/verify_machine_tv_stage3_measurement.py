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
import zlib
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
FAMILIES = {
    "integer_alu", "flags", "width_conversion", "shift", "read_only_sib",
    "sib_address", "frame", "call_boundary", "return", "control_flow", "sret_byte_content",
}
COUNT_FIELDS = ("checked_instruction_count", "unchecked_instruction_count", "mismatch_count")
STAGE4_REVISION = "37ee74bfa6e8c83a40242c2edf99f1661afa2583"
STAGE4_RERUN_REVISION = "736392cc93f0cefa860833ff78a5bc6928756d8e"
STAGE4_BASELINE = Path(__file__).resolve().parent.parent / (
    "docs/evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json"
)
STAGE4_BASELINE_SHA = "5d22c3e3a7b1386315574d8399a82aca847ed28d50dc78faeea4c675e5bff797"
STAGE4_CONTROLS = (
    "pinned_f0_transfer_store_trace_matches_controlled_captures",
    "pinned_inputs_reject_byte_mutations_and_substituted_captures",
    "pinned_object_trace_rejects_invisible_writes_and_changed_order",
    "pinned_f0_all_feasible_paths_match_source_ir_and_captured_post_state",
    "pinned_f0_adapter_raw_controls_and_object_lease",
    "caller_memory_overtime_loop_matches_finite_sum_modulo_word_size",
    "wrong_folds_and_widened_signed_results_have_counterexamples",
    "py02_d05_sum_postcondition_stays_outside_native_source_admission",
)
STAGE4_RERUN_CONTROLS = (
    *STAGE4_CONTROLS,
    "py02_d05_compiled_ports_match_bounded_body_and_check_original_sum",
)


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


def string_list(value: object) -> bool:
    return (isinstance(value, list) and all(isinstance(x, str) and x for x in value)
            and len(set(value)) == len(value))


def verify_independent_report(report: dict, mode: str) -> None:
    keys(report, {*COUNT_FIELDS, "mode", "status", "unchecked_reasons", "functions"},
         "independent report")
    require(report["mode"] == MODES[mode], "recheck mode mismatch")
    functions = report["functions"]
    require(isinstance(functions, dict) and functions and all(functions),
            "independent report: missing function reports")
    totals = Counter()
    reasons = set()
    for fn in functions.values():
        # Additive views that carry no counter or verdict.
        keys({k: v for k, v in fn.items()
              if k not in ("exact_step_observation", "profile_conformance")},
             {*COUNT_FIELDS, "status", "checked_forms", "unchecked_forms", "mismatches"},
             "independent function")
        forms = fn["checked_forms"]
        require(isinstance(forms, dict) and set(forms) <= FAMILIES
                and all(type(n) is int and n > 0 for n in forms.values()),
                "invalid checked family counts")
        unchecked = fn["unchecked_forms"]
        require(isinstance(unchecked, list) and fn["mismatches"] == [],
                "invalid unchecked or mismatched instruction rows")
        for row in unchecked:
            keys(row, {"offset", "instruction", "reason"}, "unchecked instruction")
            require(type(row["offset"]) is int and row["offset"] >= 0
                    and all(isinstance(row[k], str) and row[k] for k in ("instruction", "reason")),
                    "invalid unchecked instruction")
            reasons.add(row["reason"])
        checked_count = sum(forms.values())
        counts = (checked_count, len(unchecked), 0)
        require(all(type(fn[k]) is int and fn[k] == n for k, n in zip(COUNT_FIELDS, counts)),
                "function counters disagree with instruction rows")
        status = ("not_performed" if not checked_count else
                  "checked_partial" if unchecked else "checked_all")
        require(fn["status"] == status, "function status disagrees with instruction rows")
        totals.update(dict(zip(COUNT_FIELDS, counts)))
    require(all(type(report[k]) is int and report[k] == totals[k] for k in COUNT_FIELDS),
            "report counters disagree with function totals")
    require(report["unchecked_reasons"] == sorted(reasons), "report unchecked reasons disagree")
    status = ("not_performed" if not totals["checked_instruction_count"] else
              "checked_all" if all(fn["status"] == "checked_all" for fn in functions.values())
              else "checked_partial")
    require(report["status"] == status and (mode != "required" or status == "checked_all"),
            "recheck report status disagreement")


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
            require(run["exit"] == 0 and bool(run["stdout"]), "unsuccessful recheck or missing descriptor")
            desc = strict_json(run["stdout"])
            require(desc["schema_version"] == "mumei.machine-code-tv/v1"
                    and desc["build_id"] == build_id, "recheck descriptor not bound")
            report = desc["independent_semantics"]
            verify_independent_report(report, mode)
            excluded = desc["checks_not_performed"]
            performed = desc["checks_performed"]
            require(string_list(excluded) and string_list(performed) and not set(excluded) & set(performed)
                    and excluded == desc["source_machine_tv"]["unchecked_domains"],
                    "recheck check lists disagree")
            require(("machine_tv_independent_semantics" in excluded) ==
                    (report["status"] != "checked_all"), "independent exclusion mismatch")
            require(("machine_tv_independent_semantics" in performed) ==
                    (report["status"] == "checked_all"), "independent performed check mismatch")
            not_performed[mode].update(excluded)
            for role, fn in report["functions"].items():
                count = fn["checked_forms"].get("read_only_sib", 0)
                if count:
                    read_only_sites[mode].setdefault(case_id, {})[role] = count
            entry[mode] = {"exit": run["exit"], "stdout_json": desc}
        independent.append(entry)
    require(set(records) == expected, "missing build records")
    errors: list[str] = []
    verify_case_cohort_bindings(bench, independent, errors, require_production_admission=True)
    require(not errors, "; ".join(errors))
    for control in CONTROLS.values():
        require(re.findall(rf"^test [\w:]+::{control} \.\.\. (.+)$", control_log, re.MULTILINE)
                == ["ok"], f"control missing, duplicate or failed: {control}")
    results = re.findall(r"^test result: (.+)$", control_log, re.MULTILINE)
    require(len(results) == 1 and re.match(r"ok\. \d+ passed; 0 failed;", results[0]) is not None,
            "control suite did not pass uniquely")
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


def load_evidence(path: Path, expected_manifest_sha: str | None = None) -> tuple[dict, dict]:
    with path.open("rb") as file:
        data = file.read(MAX_JSON_DOCUMENT_BYTES + 1)
    if expected_manifest_sha is not None:
        require(sha(data) == expected_manifest_sha, "unexpected Stage 3 baseline manifest")
    manifest = strict_json_load_bytes(data)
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
        require(type(spec["bytes"]) is int and spec == {"sha256": sha(data), "bytes": len(data)},
                f"{name}: digest/size mismatch")
        artifacts[name] = data
    return manifest, artifacts


def verify_observations(manifest: dict, artifacts: dict) -> tuple[dict, dict, dict, str]:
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
    log = decompress(artifacts["machine-tv-controls.log.gz"]).decode()
    result = summarize(bench, raw, log, strict_json_load_bytes(artifacts["toolchain.json"]))
    require(json.dumps(result, sort_keys=True) == json.dumps(manifest["expected"], sort_keys=True),
            "recomputed coverage differs from manifest")
    return result, bench, raw, log


def verify(path: Path) -> dict:
    return verify_observations(*load_evidence(path))[0]


def verify_stage4(path: Path, *, rerun_after_frame_proof: bool = False) -> dict:
    _, baseline, baseline_raw, _ = verify_observations(
        *load_evidence(STAGE4_BASELINE, STAGE4_BASELINE_SHA)
    )
    result, rerun, rerun_raw, log = verify_observations(*load_evidence(path))
    revision = STAGE4_RERUN_REVISION if rerun_after_frame_proof else STAGE4_REVISION
    controls = STAGE4_RERUN_CONTROLS if rerun_after_frame_proof else STAGE4_CONTROLS
    require(rerun["verifier"]["commit"] == revision, "wrong Stage 4 measured revision")
    require(rerun["demo"]["commit"] == baseline["demo"]["commit"], "different demo revision")
    require({(c["id"], c["atom"]) for c in rerun["cases"]}
            == {(c["id"], c["atom"]) for c in baseline["cases"]}, "different pinned case inventory")
    old_sources = {(r["id"], r["variant"]): r["source"] for r in baseline_raw["records"]}
    for record in rerun_raw["records"]:
        pair = (record["id"], record["variant"])
        if pair in old_sources:
            require(record["source"] == old_sources[pair], f"changed pinned case source: {pair}")
    for control in controls:
        require(re.findall(rf"^test [\w:]+::{control} \.\.\. (.+)$", log, re.MULTILINE) == ["ok"],
                f"Stage 4 oracle missing, duplicate or failed: {control}")
    return result


def main() -> int:
    args = sys.argv[1:]
    option = args.pop(0) if args and args[0] in ("--stage4", "--stage4-rerun") else None
    if len(args) != 1:
        print("usage: verify_machine_tv_stage3_measurement.py [--stage4 | --stage4-rerun] MANIFEST.json",
              file=sys.stderr)
        return 2
    label = "Stage-4" if option else "Stage-3"
    try:
        path = Path(args[0])
        result = (verify_stage4(path, rerun_after_frame_proof=option == "--stage4-rerun")
                  if option else verify(path))
    except (EOFError, OSError, TypeError, KeyError, AttributeError, ValueError, RecursionError,
            zlib.error) as error:
        print(f"{label} measurement evidence rejected: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, sort_keys=True))
    print(f"{label} measurement evidence verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
