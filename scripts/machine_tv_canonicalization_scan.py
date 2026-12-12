"""Machine-TV canonicalization cohort scan: deterministic offline aggregation machinery.

Scans the pinned Machine-TV F0-A0 production-admission evidence set and emits a
canonical JSON artifact answering exactly one question: how much F0-A0
canonicalization fired across the pre-registered natural cohort, as recorded in
the committed per-case ``production_admission`` provenance. Optionally compares
the F0 predecessor measurement for the conservative-fallback invariance surface
the two measurements share.

Honesty boundaries this module is written to preserve:

- the population is derived from the pinned input artifacts (fixed-side
  ``accepted`` cases in the pinned benchmark JSON), never selected after
  outcomes; the independent-semantics case set must match it exactly or the
  scan fails closed
- input artifacts are digest-pinned (sha256 + byte counts) and verified against
  the measurement manifest before any number is read
- canonicalization counts are semantic provenance emitted by the measured
  verifier; the lexical immediate-operand scan is a strictly lexical subset
  signal and is never presented as semantic evidence
- nothing here claims correctness, semantic equivalence in general, defect
  absence, production acceptance, or that compiler-generated natural code will
  use the canonicalization fragment

The module also provides the generalized lexical zero-immediate scanner
(:func:`scan_objdump_lines`) that generalizes the one-off read-only scan
documented in the F0-A0 measurement report (docs/analysis/
2026-12-11-machine-tv-f0a0-production-admission-measurement.md section 4).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import sys
from pathlib import Path

SCAN_SCHEMA = "mumei.machine-tv-canonicalization-cohort-scan/v1"
PRODUCTION_ADMISSION_SCHEMA = "mumei.machine-tv-production-admission/v1"
MANIFEST_SCHEMA = "mumei.machine-tv-f0a0-measurement-manifest/v1"

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_EVIDENCE_DIR = Path("docs/evidence/machine-tv/2026-12-11-f0a0-production-admission")
DEFAULT_PREDECESSOR_DIR = Path("docs/evidence/machine-tv/2026-12-10-f0-qword-store")
DEFAULT_OUTPUT = Path("docs/evidence/machine-tv/canonicalization-cohort-scan/canonicalization-cohort-scan.v1.json")

CANONICALIZATION_FRAGMENT = "semantic_exact_right_zero_qword_add_sub"

RECOGNITION_VOCABULARY = {"direct_exact_ast", "f0a0_canonicalized_exact_right_zero"}

REWRITE_OPERATION_VOCABULARY = {"bvadd", "bvsub"}

STORE_ROW_KEYS = {
    "displacement",
    "function",
    "instruction",
    "instruction_offset",
    "path_occurrences",
    "recognition",
    "rewrite_operations",
}

INDEPENDENT_SEMANTICS_TOP_KEYS = {
    "accepted_cases",
    "cases",
    "machine_tv_bench_sha256",
    "mumei_binary_sha256",
    "recorded_at",
    "schema_version",
    "seconds",
    "summary",
}

MODE_ENTRY_KEYS = {"exit", "seconds", "stderr", "stdout_json"}

EXPECTED_FALLBACK_PROVENANCE = {
    "direct_exact_ast": "unchanged_by_fallback_provenance",
    "memory_loads": "opaque_to_canonicalized_fallback",
    "memory_source_arithmetic": "not_canonicalized",
}

COUNT_KEYS = (
    "bvadd_zero_right_rewrite_count",
    "bvsub_zero_right_rewrite_count",
    "direct_exact_ast_store_count",
    "distinct_static_store_site_count",
    "f0a0_canonicalized_exact_right_zero_store_count",
    "path_occurrence_count",
    "store_count",
    "zero_right_rewrite_count",
)

BOUNDARY_STATEMENTS = [
    "population_derived_from_pinned_inputs_never_post_outcome",
    "canonicalization_counts_are_semantic_provenance_of_the_measured_verifier_not_independent_recomputation",
    "lexical_scan_is_a_strictly_lexical_subset_signal_not_semantic_evidence",
    "no_correctness_claim",
    "no_general_semantic_equivalence_claim",
    "no_defect_absence_claim",
    "no_production_acceptance_claim",
    "no_claim_that_natural_compiler_output_will_use_the_fragment",
    "natural_cohort_object_bytes_are_not_committed_in_this_repository",
    "predecessor_binary_digest_is_not_bound_by_the_predecessor_manifest_schema",
]


class ScanError(Exception):
    """A scan input or invariant failed; the scan fails closed."""


def strict_json_loads(data: bytes, label: str):
    """Parse JSON rejecting duplicate object keys and non-finite constants, fail-closed."""

    def no_duplicates(pairs):
        keys = [key for key, _ in pairs]
        if len(keys) != len(set(keys)):
            raise ScanError(f"{label}: duplicate object keys")
        return dict(pairs)

    def reject_nonfinite(value):
        raise ScanError(f"{label}: non-finite JSON constant {value}")

    def finite_float(value):
        result = float(value)
        if not math.isfinite(result):
            raise ScanError(f"{label}: non-finite JSON number {value}")
        return result

    try:
        return json.loads(
            data.decode("utf-8"),
            object_pairs_hook=no_duplicates,
            parse_constant=reject_nonfinite,
            parse_float=finite_float,
        )
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise ScanError(f"{label}: invalid JSON: {exc}") from exc


def canonical_json(document) -> bytes:
    return (json.dumps(document, sort_keys=True, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _load_pinned_artifacts(evidence_dir: Path, expected_manifest_schema: str | None = None) -> tuple[dict, dict, dict]:
    """Read a measurement evidence dir, verify its manifest digest pins, return (docs, pins).

    Fails closed on: missing/invalid manifest, wrong schema, digest mismatch,
    missing artifact file, or any artifact file not pinned by the manifest
    beyond the allowlisted manifest itself.
    """
    if evidence_dir.is_symlink():
        raise ScanError(f"evidence dir must not be a symlink: {evidence_dir}")
    # every existing ancestor component must be real before a single byte is read:
    # a symlinked ancestor silently relocates the entire evidence tree
    probe = evidence_dir
    while probe != probe.parent:
        if probe.is_symlink():
            raise ScanError(f"evidence dir ancestor path has a symlink component: {probe}")
        probe = probe.parent
    manifest_path = evidence_dir / "manifest.json"
    if not manifest_path.is_file():
        raise ScanError(f"manifest missing: {manifest_path}")
    manifest_bytes = manifest_path.read_bytes()
    manifest = strict_json_loads(manifest_bytes, "manifest.json")
    if expected_manifest_schema is not None and manifest.get("schema_version") != expected_manifest_schema:
        raise ScanError(
            f"manifest.json: unexpected schema_version {manifest.get('schema_version')!r} "
            f"(expected exactly {expected_manifest_schema!r})"
        )
    expected_keys = MANIFEST_TOP_KEYS_BY_SCHEMA.get(manifest.get("schema_version"))
    if expected_keys is not None and set(manifest) != expected_keys:
        raise ScanError(f"manifest.json: top-level keys must be exactly {sorted(expected_keys)}")
    artifacts = manifest.get("artifacts")
    if not isinstance(artifacts, dict) or not artifacts:
        raise ScanError("manifest.json: artifacts must be a non-empty object")
    expected_artifact_sets = {
        F0A0_MANIFEST_SCHEMA: {"machine_tv_bench", "independent_semantics", "synthetic_positive"},
        F0_MANIFEST_SCHEMA: {"machine_tv_bench", "independent_semantics"},
    }
    artifact_set = expected_artifact_sets.get(manifest.get("schema_version"))
    if artifact_set is not None and set(artifacts) != artifact_set:
        raise ScanError(f"manifest.json: artifacts must be exactly {sorted(artifact_set)}")
    expected = manifest.get("expected")
    if expected_keys is not None and not isinstance(expected, dict):
        raise ScanError("manifest.json: expected must be an object")
    if manifest.get("schema_version") == F0_MANIFEST_SCHEMA:
        commit = manifest.get("measured_implementation_commit")
        if not isinstance(commit, str) or not re.fullmatch(r"[0-9a-f]{40}", commit or ""):
            raise ScanError("manifest.json: measured_implementation_commit must be lowercase hex40")

    docs = {}
    pins = {}
    for logical_name, entry in sorted(artifacts.items()):
        if not isinstance(entry, dict) or set(entry) != {"path", "sha256"}:
            raise ScanError(f"manifest artifact {logical_name}: exact keys path/sha256 required")
        rel = entry["path"]
        if not isinstance(rel, str) or rel.startswith("/") or ".." in rel.split("/") or not rel:
            raise ScanError(f"manifest artifact {logical_name}: unsafe path {rel!r}")
        if any(component in ("", ".") for component in rel.split("/")):
            raise ScanError(f"manifest artifact {logical_name}: unsafe path {rel!r}")
        probe = evidence_dir
        for component in rel.split("/"):
            probe = probe / component
            if probe.is_symlink():
                raise ScanError(f"pinned artifact path has a symlink component: {probe}")
        target = evidence_dir / rel
        if target.is_symlink() or not target.is_file():
            raise ScanError(f"pinned artifact missing or symlink: {target}")
        data = target.read_bytes()
        if sha256_hex(data) != entry["sha256"]:
            raise ScanError(f"pinned artifact digest mismatch: {target}")
        docs[logical_name] = strict_json_loads(data, rel)
        pins[logical_name] = {"path": rel, "sha256": entry["sha256"], "bytes": len(data)}
    pins["manifest"] = {
        "path": "manifest.json",
        "sha256": sha256_hex(manifest_bytes),
        "bytes": len(manifest_bytes),
    }

    # exact artifact closure: the evidence dir must contain exactly the manifest-pinned
    # inputs plus allowlisted non-input metadata. Anything else is unaccounted bytes in a
    # closed evidence set and fails closed. Metadata digests are recorded in the scan
    # artifact for transparency; they are never inputs to any derived number.
    pinned_paths = {entry["path"] for entry in artifacts.values() if isinstance(entry, dict)} | {"manifest.json"}
    extras = {}
    needed_dirs = set()
    for rel in pinned_paths:
        parts = rel.split("/")
        for depth in range(1, len(parts)):
            needed_dirs.add("/".join(parts[:depth]))
    for item in sorted(evidence_dir.rglob("*")):
        rel = item.relative_to(evidence_dir).as_posix()
        if rel in pinned_paths:
            continue
        if item.is_symlink():
            raise ScanError(f"symlink in closed evidence set: {rel}")
        if item.is_dir():
            if rel in needed_dirs:
                continue
            if not any(item.iterdir()):
                raise ScanError(f"unpinned empty directory in closed evidence set: {rel}")
            continue  # non-empty dirs are closed by the recursive file walk
        pin = NON_INPUT_METADATA_PINS.get(item.name)
        if pin is not None and item.parent == evidence_dir:
            data = item.read_bytes()
            digest = sha256_hex(data)
            if digest != pin["sha256"] or len(data) != pin["bytes"]:
                raise ScanError(f"non-input metadata bytes differ from the exact pin: {item.name}")
            extras[item.name] = {"sha256": digest, "bytes": len(data)}
            continue
        raise ScanError(f"unpinned artifact in closed evidence set: {rel}")
    pins["non_input_metadata"] = extras
    return docs, pins, manifest


BENCH_SCHEMA = "mumei-demo.machine-tv-bench/v1"
F0A0_MANIFEST_SCHEMA = "mumei.machine-tv-f0a0-measurement-manifest/v1"
F0_MANIFEST_SCHEMA = "mumei.machine-tv-f0-measurement-manifest/v1"
F0_INDEPENDENT_SEMANTICS_SCHEMA = "mumei.machine-tv-f0-independent-semantics/v1"
MACHINE_CODE_TV_SCHEMA = "mumei.machine-code-tv/v1"

MANIFEST_TOP_KEYS_BY_SCHEMA = {
    F0A0_MANIFEST_SCHEMA: {"artifacts", "expected", "measured_implementation", "schema_version"},
    F0_MANIFEST_SCHEMA: {"artifacts", "expected", "measured_implementation_commit", "schema_version"},
}
# Non-input metadata pinned by exact name/sha256/bytes, derived from the committed
# historical evidence bytes. These files are never inputs to any derived number;
# the pins exist so the closed evidence set contains zero unaccounted bytes while
# the immutable historical evidence dirs remain scannable.
NON_INPUT_METADATA_PINS = {
    ".gitattributes": {
        "sha256": "705fd4d6451a31d36b3df7de96f83f30ac976c9b4a6d1e51671d8e2f33e2d0da",
        "bytes": 8,
    },
    "MANIFEST.md": {
        "sha256": "c5619c4a37e6342ea9008262e589e4c2a27d1831bd71bcf246343c4bbd721386",
        "bytes": 678,
    },
}
CASE_KEYS = {"advisory", "atom", "build_id", "id", "manifest_sha256", "required"}
EMBEDDED_SEMANTICS_KEYS = {
    "checked_instruction_count", "functions", "mismatch_count", "mode",
    "status", "unchecked_instruction_count", "unchecked_reasons",
}
STDOUT_JSON_KEYS_WITH_PA = {
    "build_id", "checks_not_performed", "checks_performed", "functions",
    "independent_semantics", "input_domain", "object_translation", "production_admission",
    "register_convention_assumed", "schema_version", "scope", "source_machine_tv",
}
STDOUT_JSON_KEYS_WITHOUT_PA = STDOUT_JSON_KEYS_WITH_PA - {"production_admission"}


def derive_population(bench: dict) -> list[str]:
    """Fixed-side accepted case ids from the pinned benchmark JSON — the pre-registered population."""
    if bench.get("schema_version") != BENCH_SCHEMA:
        raise ScanError(f"machine_tv_bench.json: unexpected schema_version {bench.get('schema_version')!r}")
    cases = bench.get("cases")
    if not isinstance(cases, list) or not cases:
        raise ScanError("machine_tv_bench.json: cases must be a non-empty list")
    population = []
    for case in cases:
        if not isinstance(case, dict) or not isinstance(case.get("id"), str):
            raise ScanError("machine_tv_bench.json: every case needs a string id")
        fixed = case.get("fixed", {})
        native = fixed.get("native", {}) if isinstance(fixed, dict) else {}
        if isinstance(native, dict) and native.get("outcome") == "accepted":
            population.append(case["id"])
    if not population:
        raise ScanError("machine_tv_bench.json: empty accepted population")
    if len(population) != len(set(population)):
        raise ScanError("machine_tv_bench.json: duplicate case ids in population")
    return sorted(population)


PRODUCTION_ADMISSION_TOP_KEYS = {
    "canonicalization_fragment", "count_semantics", "counts", "fallback_provenance",
    "schema_version", "scope", "stores",
}


def _validate_production_admission(pa: dict, label: str) -> dict:
    if set(pa) != PRODUCTION_ADMISSION_TOP_KEYS:
        raise ScanError(f"{label}: production_admission must have exact keys {sorted(PRODUCTION_ADMISSION_TOP_KEYS)}")
    if pa.get("schema_version") != PRODUCTION_ADMISSION_SCHEMA:
        raise ScanError(f"{label}: unexpected production_admission schema {pa.get('schema_version')!r}")
    if pa.get("scope") != "f0_scalar_qword_callee_sret_result_store_admission":
        raise ScanError(f"{label}: unexpected production_admission scope {pa.get('scope')!r}")
    semantics = pa.get("count_semantics")
    if semantics != {
        "rewrite_operations": "row_attributions_not_path_occurrences",
        "stores": "grouped_admission_rows_not_unique_static_store_sites",
    }:
        raise ScanError(f"{label}: unexpected count_semantics pins")
    counts = pa.get("counts")
    if not isinstance(counts, dict) or set(counts) != set(COUNT_KEYS):
        raise ScanError(f"{label}: counts keys must be exactly {sorted(COUNT_KEYS)}")
    for key in COUNT_KEYS:
        if not isinstance(counts[key], int) or isinstance(counts[key], bool) or counts[key] < 0:
            raise ScanError(f"{label}: counts.{key} must be a non-negative integer")
    fallback = pa.get("fallback_provenance")
    if fallback != EXPECTED_FALLBACK_PROVENANCE:
        raise ScanError(f"{label}: fallback provenance deviates from pinned expectation: {fallback!r}")
    if pa.get("canonicalization_fragment") != CANONICALIZATION_FRAGMENT:
        raise ScanError(
            f"{label}: canonicalization_fragment must be exactly {CANONICALIZATION_FRAGMENT!r}, "
            f"got {pa.get('canonicalization_fragment')!r}"
        )
    stores = pa.get("stores")
    if not isinstance(stores, list):
        raise ScanError(f"{label}: stores must be a list")
    for index, row in enumerate(stores):
        row_label = f"{label} stores[{index}]"
        if not isinstance(row, dict) or set(row) != STORE_ROW_KEYS:
            raise ScanError(f"{row_label}: exact keys required: {sorted(STORE_ROW_KEYS)}")
        if row["recognition"] not in RECOGNITION_VOCABULARY:
            raise ScanError(f"{row_label}: unknown recognition {row['recognition']!r}")
        if not isinstance(row["function"], str) or not isinstance(row["instruction"], str):
            raise ScanError(f"{row_label}: function/instruction must be strings")
        for int_field in ("instruction_offset", "displacement", "path_occurrences"):
            value = row[int_field]
            if not isinstance(value, int) or isinstance(value, bool):
                raise ScanError(f"{row_label}: {int_field} must be an integer")
        if row["instruction_offset"] < 0 or row["path_occurrences"] < 0:
            raise ScanError(f"{row_label}: instruction_offset/path_occurrences must be non-negative")
        if not isinstance(row["rewrite_operations"], list) or any(
            not isinstance(operation, str) or operation not in REWRITE_OPERATION_VOCABULARY
            for operation in row["rewrite_operations"]
        ):
            raise ScanError(f"{row_label}: rewrite_operations must be a list of {sorted(REWRITE_OPERATION_VOCABULARY)}")
        if row["path_occurrences"] < 1:
            raise ScanError(f"{row_label}: path_occurrences must be at least 1 for a completed-path admission row")
        if row["recognition"] == "direct_exact_ast" and row["rewrite_operations"]:
            raise ScanError(f"{row_label}: direct_exact_ast rows never carry rewrite operations")
        if row["recognition"] == "f0a0_canonicalized_exact_right_zero" and not row["rewrite_operations"]:
            raise ScanError(f"{row_label}: canonicalized rows must carry at least one rewrite operation")
    # recomputation cross-check: every count is re-derived from the rows, matching the producer
    # semantics in src/commands/native_bundle.rs production_admission_json exactly.
    canonical_rows = sum(1 for row in stores if row["recognition"] == "f0a0_canonicalized_exact_right_zero")
    if canonical_rows != counts["f0a0_canonicalized_exact_right_zero_store_count"]:
        raise ScanError(f"{label}: canonicalized row recount disagrees with counts")
    direct_rows = sum(1 for row in stores if row["recognition"] == "direct_exact_ast")
    if direct_rows != counts["direct_exact_ast_store_count"]:
        raise ScanError(f"{label}: direct row recount disagrees with counts")
    if direct_rows + canonical_rows != counts["store_count"]:
        raise ScanError(f"{label}: grouped row count disagrees with counts.store_count")
    bvadd = sum(row["rewrite_operations"].count("bvadd") for row in stores)
    if bvadd != counts["bvadd_zero_right_rewrite_count"]:
        raise ScanError(f"{label}: bvadd rewrite recount disagrees with counts")
    bvsub = sum(row["rewrite_operations"].count("bvsub") for row in stores)
    if bvsub != counts["bvsub_zero_right_rewrite_count"]:
        raise ScanError(f"{label}: bvsub rewrite recount disagrees with counts")
    if bvadd + bvsub != counts["zero_right_rewrite_count"]:
        raise ScanError(f"{label}: zero-right rewrite recount disagrees with counts")
    path_occurrences = sum(row["path_occurrences"] for row in stores)
    if path_occurrences != counts["path_occurrence_count"]:
        raise ScanError(f"{label}: path occurrence recount disagrees with counts")
    distinct_sites = {
        (row["function"], row["instruction_offset"], row["instruction"], row["displacement"]) for row in stores
    }
    if len(distinct_sites) != counts["distinct_static_store_site_count"]:
        raise ScanError(f"{label}: distinct static store site recount disagrees with counts")
    return counts


HEX64 = re.compile(r"^[0-9a-f]{64}$")
HEX40 = re.compile(r"^[0-9a-f]{40}$")
MEASURED_IMPLEMENTATION_KEYS = {"binary_sha256", "commit", "dirty"}


def validate_independent_semantics_crosslinks(
    isem: dict, pins: dict, manifest: dict, label: str, require_measured_implementation: bool
) -> None:
    """Bind the independent-semantics document to the evidence set it lives in.

    The document records which bench bytes and which binary produced it; both must
    match the digest-pinned inputs of the same closed evidence set, or the scan has
    no evidence the numbers came from the pinned measurement at all.
    """
    bench_pin = pins.get("machine_tv_bench")
    if bench_pin is None:
        raise ScanError(f"{label}: manifest does not pin machine_tv_bench")
    recorded_bench = isem.get("machine_tv_bench_sha256")
    if not isinstance(recorded_bench, str) or not HEX64.fullmatch(recorded_bench or ""):
        raise ScanError(f"{label}: machine_tv_bench_sha256 must be lowercase hex64")
    if recorded_bench != bench_pin["sha256"]:
        raise ScanError(
            f"{label}: machine_tv_bench_sha256 does not match the pinned bench bytes of this evidence set"
        )
    recorded_binary = isem.get("mumei_binary_sha256")
    if not isinstance(recorded_binary, str) or not HEX64.fullmatch(recorded_binary or ""):
        raise ScanError(f"{label}: mumei_binary_sha256 must be lowercase hex64")
    if require_measured_implementation:
        measured = manifest.get("measured_implementation")
        if not isinstance(measured, dict) or set(measured) != MEASURED_IMPLEMENTATION_KEYS:
            raise ScanError(f"{label}: manifest measured_implementation must have exact keys {sorted(MEASURED_IMPLEMENTATION_KEYS)}")
        if not isinstance(measured["binary_sha256"], str) or not HEX64.fullmatch(measured["binary_sha256"] or ""):
            raise ScanError(f"{label}: measured_implementation.binary_sha256 must be lowercase hex64")
        if not isinstance(measured["commit"], str) or not HEX40.fullmatch(measured["commit"] or ""):
            raise ScanError(f"{label}: measured_implementation.commit must be lowercase hex40")
        if measured["dirty"] is not False:
            raise ScanError(f"{label}: measured_implementation.dirty must be exactly false")
        if recorded_binary != measured["binary_sha256"]:
            raise ScanError(
                f"{label}: mumei_binary_sha256 does not match manifest measured_implementation.binary_sha256"
            )


SUMMARY_MODE_KEYS = {
    "cases_passing", "cases_total", "checked_instructions", "family_counts",
    "function_roles", "functions_checked_all", "functions_total", "mismatches",
    "unchecked_instructions", "unchecked_reason_case_counts", "unchecked_reason_case_ids",
}
SUMMARY_INT_FIELDS = (
    "cases_passing", "cases_total", "checked_instructions",
    "functions_checked_all", "functions_total", "mismatches", "unchecked_instructions",
)
FUNCTION_ROLE_KEYS = {"checked", "checked_all", "total", "unchecked"}


def _nonneg_int(value) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def validate_mode_entry_shape(entry, label: str) -> None:
    """Closed validation of one per-case mode entry, derived from the pinned artifacts."""
    if not isinstance(entry, dict) or set(entry) != MODE_ENTRY_KEYS:
        raise ScanError(f"{label}: mode entry must have exact keys {sorted(MODE_ENTRY_KEYS)}")
    if not isinstance(entry["exit"], int) or isinstance(entry["exit"], bool):
        raise ScanError(f"{label}: exit must be an integer")
    seconds = entry["seconds"]
    if not isinstance(seconds, (int, float)) or isinstance(seconds, bool) or not math.isfinite(seconds) or seconds < 0:
        raise ScanError(f"{label}: seconds must be a finite non-negative number")
    if not isinstance(entry["stderr"], str):
        raise ScanError(f"{label}: stderr must be a string")
    if not isinstance(entry["stdout_json"], dict):
        raise ScanError(f"{label}: stdout_json must be an object")


def validate_summary_shape(summary, label: str) -> None:
    """Closed validation of the document summary block, derived from the pinned artifacts.

    The summary is compared field-by-field across measurements, so every compared
    field must exist with the right type; otherwise None == None comparisons pass
    vacuously and malformed summaries crash with AttributeError instead of failing
    closed.
    """
    if not isinstance(summary, dict) or set(summary) != {"advisory", "required"}:
        raise ScanError(f"{label}: summary must have exact keys ['advisory', 'required']")
    for mode in ("advisory", "required"):
        mode_summary = summary[mode]
        where = f"{label} summary.{mode}"
        if not isinstance(mode_summary, dict) or set(mode_summary) != SUMMARY_MODE_KEYS:
            raise ScanError(f"{where}: must have exact keys {sorted(SUMMARY_MODE_KEYS)}")
        for field in SUMMARY_INT_FIELDS:
            if not _nonneg_int(mode_summary[field]):
                raise ScanError(f"{where}.{field}: must be a non-negative integer")
        family_counts = mode_summary["family_counts"]
        if not isinstance(family_counts, dict) or not family_counts:
            raise ScanError(f"{where}.family_counts: must be a non-empty object")
        for family, count in family_counts.items():
            if not isinstance(family, str) or not family:
                raise ScanError(f"{where}.family_counts: family names must be non-empty strings")
            if not _nonneg_int(count):
                raise ScanError(f"{where}.family_counts.{family}: must be a non-negative integer")
        roles = mode_summary["function_roles"]
        if not isinstance(roles, dict) or not roles:
            raise ScanError(f"{where}.function_roles: must be a non-empty object")
        for role, counts in roles.items():
            if not isinstance(counts, dict) or set(counts) != FUNCTION_ROLE_KEYS:
                raise ScanError(f"{where}.function_roles.{role!r}: must have exact keys {sorted(FUNCTION_ROLE_KEYS)}")
            for field, count in counts.items():
                if not _nonneg_int(count):
                    raise ScanError(f"{where}.function_roles.{role!r}.{field}: must be a non-negative integer")
        reason_counts = mode_summary["unchecked_reason_case_counts"]
        if not isinstance(reason_counts, dict) or any(not _nonneg_int(v) for v in reason_counts.values()):
            raise ScanError(f"{where}.unchecked_reason_case_counts: must map reasons to non-negative integers")
        reason_ids = mode_summary["unchecked_reason_case_ids"]
        if not isinstance(reason_ids, dict) or any(
            not isinstance(v, list) or any(not isinstance(item, str) for item in v) for v in reason_ids.values()
        ):
            raise ScanError(f"{where}.unchecked_reason_case_ids: must map reasons to string id lists")
        if set(reason_counts) != set(reason_ids):
            raise ScanError(f"{where}: unchecked reason keys must agree between counts and case-id lists")


def validate_embedded_semantics_shape(isem, label: str) -> None:
    """Closed validation of the per-mode embedded independent_semantics object,
    shape derived from the pinned artifacts."""
    if not isinstance(isem, dict) or set(isem) != EMBEDDED_SEMANTICS_KEYS:
        raise ScanError(f"{label}: embedded independent_semantics must have exact keys {sorted(EMBEDDED_SEMANTICS_KEYS)}")
    for field in ("checked_instruction_count", "unchecked_instruction_count", "mismatch_count"):
        if not _nonneg_int(isem[field]):
            raise ScanError(f"{label}: independent_semantics.{field} must be a non-negative integer")
    if not isinstance(isem["mode"], str) or not isem["mode"]:
        raise ScanError(f"{label}: independent_semantics.mode must be a non-empty string")
    if not isinstance(isem["status"], str) or not isem["status"]:
        raise ScanError(f"{label}: independent_semantics.status must be a non-empty string")
    if not isinstance(isem["functions"], dict):
        raise ScanError(f"{label}: independent_semantics.functions must be an object")
    if not isinstance(isem["unchecked_reasons"], list) or any(not isinstance(item, str) for item in isem["unchecked_reasons"]):
        raise ScanError(f"{label}: independent_semantics.unchecked_reasons must be a list of strings")


def validate_stdout_json_shape(stdout, label: str) -> None:
    """Closed validation of the per-mode stdout_json object. Exactly two keysets
    exist in the pinned artifacts: with production_admission (current evidence)
    and without (predecessor evidence). Nothing else is accepted."""
    if not isinstance(stdout, dict):
        raise ScanError(f"{label}: stdout_json must be an object")
    keys = set(stdout)
    if keys not in (STDOUT_JSON_KEYS_WITH_PA, STDOUT_JSON_KEYS_WITHOUT_PA):
        raise ScanError(f"{label}: stdout_json keys must be exactly one of the two pinned artifact keysets")
    if stdout.get("schema_version") != MACHINE_CODE_TV_SCHEMA:
        raise ScanError(f"{label}: stdout_json schema must be exactly {MACHINE_CODE_TV_SCHEMA!r}")
    validate_embedded_semantics_shape(stdout.get("independent_semantics"), label)


def validate_isem_top_level_scalars(doc, label: str) -> None:
    """Top-level scalar shape derived from the pinned artifacts."""
    accepted = doc.get("accepted_cases")
    if not _nonneg_int(accepted):
        raise ScanError(f"{label}: accepted_cases must be a non-negative integer")
    if not isinstance(doc.get("recorded_at"), str) or not doc["recorded_at"]:
        raise ScanError(f"{label}: recorded_at must be a non-empty string")
    seconds = doc.get("seconds")
    if not isinstance(seconds, (int, float)) or isinstance(seconds, bool) or not math.isfinite(seconds) or seconds < 0:
        raise ScanError(f"{label}: seconds must be a finite non-negative number")


def validate_isem_case_shape(case, label: str) -> None:
    """Per-case exact keyset and scalar types derived from the pinned artifacts."""
    if not isinstance(case, dict) or set(case) != CASE_KEYS:
        raise ScanError(f"{label}: case must have exact keys {sorted(CASE_KEYS)}")
    for field in ("atom", "build_id", "manifest_sha256"):
        if not isinstance(case[field], str) or not case[field]:
            raise ScanError(f"{label}: case.{field} must be a non-empty string")


def validate_cohort_binding(bench: dict, doc: dict, label: str) -> None:
    """Bind the independent-semantics cases back to the exact fixed-accepted bench
    cohort — the scan-specific equivalent of verify_case_cohort_bindings in
    verify_machine_tv_f0_measurement.py. Count equality alone is not evidence:
    atom, build identity and manifest digest must match the bench bytes that
    selected the population, in both execution modes.
    """
    accepted = {}
    for bench_case in bench.get("cases", []):
        if not isinstance(bench_case, dict):
            continue
        native = bench_case.get("fixed", {}).get("native") if isinstance(bench_case.get("fixed"), dict) else None
        if isinstance(native, dict) and native.get("outcome") == "accepted" and isinstance(bench_case.get("id"), str):
            accepted[bench_case["id"]] = (bench_case.get("atom"), native.get("build_id"))
    for case_id, (_, build_id) in accepted.items():
        if not (isinstance(build_id, str) and HEX64.fullmatch(build_id)):
            raise ScanError(f"{label} bench case {case_id}: fixed.native build_id must be lowercase hex64")
    cases = doc.get("cases")
    if not isinstance(cases, list):
        raise ScanError(f"{label}: cases must be a list")
    for case in cases:
        if not isinstance(case, dict) or not isinstance(case.get("id"), str):
            raise ScanError(f"{label}: every case needs a string id")
        case_id = case["id"]
        if case_id not in accepted:
            raise ScanError(f"{label} case {case_id}: not a fixed-accepted bench case")
        expected_atom, expected_build = accepted[case_id]
        where = f"{label} case {case_id}"
        if case.get("atom") != expected_atom:
            raise ScanError(f"{where}: atom does not match the bench fixed-accepted atom")
        if case.get("build_id") != expected_build:
            raise ScanError(f"{where}: build_id does not match the bench fixed-accepted build")
        for field in ("build_id", "manifest_sha256"):
            value = case.get(field)
            if not (isinstance(value, str) and HEX64.fullmatch(value)):
                raise ScanError(f"{where}: {field} must be lowercase hex64")
        if case.get("manifest_sha256") != case.get("build_id"):
            raise ScanError(f"{where}: manifest_sha256 does not match the case build identity")
        for mode in ("advisory", "required"):
            entry = case.get(mode)
            stdout = entry.get("stdout_json") if isinstance(entry, dict) else None
            if isinstance(stdout, dict):
                if stdout.get("build_id") != expected_build:
                    raise ScanError(f"{where} {mode}: stdout_json build_id does not match the bench fixed-accepted build")
                if not (isinstance(stdout.get("build_id"), str) and HEX64.fullmatch(stdout["build_id"])):
                    raise ScanError(f"{where} {mode}: stdout_json build_id must be lowercase hex64")


def scan_independent_semantics(doc: dict, population: list[str], label: str) -> dict:
    """Extract per-case production_admission counts in both modes, fail-closed.

    Returns {case_id: {mode: counts}} plus validates exact population match and
    per-case cross-mode agreement.
    """
    if not isinstance(doc, dict) or set(doc) != INDEPENDENT_SEMANTICS_TOP_KEYS:
        raise ScanError(f"{label}: top-level keys must be exactly {sorted(INDEPENDENT_SEMANTICS_TOP_KEYS)}")
    if doc.get("schema_version") != F0_INDEPENDENT_SEMANTICS_SCHEMA:
        raise ScanError(f"{label}: unexpected schema_version {doc.get('schema_version')!r}")
    validate_summary_shape(doc.get("summary"), label)
    validate_isem_top_level_scalars(doc, label)
    cases = doc.get("cases")
    if not isinstance(cases, list):
        raise ScanError(f"{label}: cases must be a list")
    if isinstance(doc.get("accepted_cases"), int) and not isinstance(doc.get("accepted_cases"), bool) and doc["accepted_cases"] != len(cases):
        raise ScanError(f"{label}: accepted_cases does not match the case count")
    by_id = {}
    for case in cases:
        if not isinstance(case, dict) or not isinstance(case.get("id"), str):
            raise ScanError(f"{label}: every case needs a string id")
        if case["id"] in by_id:
            raise ScanError(f"{label}: duplicate case id {case['id']}")
        by_id[case["id"]] = case
    artifact_ids = sorted(by_id)
    if artifact_ids != population:
        raise ScanError(
            f"{label}: case set does not equal the derived population "
            f"(missing: {sorted(set(population) - set(artifact_ids))}, extra: {sorted(set(artifact_ids) - set(population))})"
        )
    result = {}
    for case_id in population:
        case = by_id[case_id]
        modes = {}
        full = {}
        validate_isem_case_shape(case, f"{label} case {case_id}")
        for mode in ("advisory", "required"):
            entry = case.get(mode)
            if not isinstance(entry, dict):
                raise ScanError(f"{label} case {case_id}: missing mode {mode}")
            validate_mode_entry_shape(entry, f"{label} case {case_id} {mode}")
            stdout = entry.get("stdout_json")
            if not isinstance(stdout, dict):
                raise ScanError(f"{label} case {case_id} {mode}: missing stdout_json")
            validate_stdout_json_shape(stdout, f"{label} case {case_id} {mode}")
            pa = stdout.get("production_admission")
            if not isinstance(pa, dict):
                raise ScanError(f"{label} case {case_id} {mode}: missing production_admission")
            modes[mode] = _validate_production_admission(pa, f"{label} case {case_id} {mode}")
            full[mode] = pa
        if modes["advisory"] != modes["required"]:
            raise ScanError(f"{label} case {case_id}: advisory/required production counts diverge")
        if full["advisory"] != full["required"]:
            raise ScanError(
                f"{label} case {case_id}: advisory/required production_admission objects diverge "
                "(rows/provenance differ even though counts agree)"
            )
        result[case_id] = {
            "atom": case.get("atom"),
            "modes": modes,
            "modes_agree": True,
        }
    return result


def aggregate_cohort(per_case: dict) -> dict:
    totals = {key: 0 for key in COUNT_KEYS}
    canonical_cases = []
    for case_id in sorted(per_case):
        counts = per_case[case_id]["modes"]["advisory"]
        for key in COUNT_KEYS:
            totals[key] += counts[key]
        if counts["f0a0_canonicalized_exact_right_zero_store_count"] > 0:
            canonical_cases.append(case_id)
    return {
        "case_count": len(per_case),
        "totals": totals,
        "canonicalized_firing_case_ids": canonical_cases,
        "canonicalized_firing_case_count": len(canonical_cases),
    }


def compare_predecessor(current: dict, predecessor: dict) -> dict:
    """Mechanize the conservative-fallback negative-evidence surface shared by both measurements.

    Compares exactly the invariance surface the two pinned measurements share:
    case-id sets, per-case exit codes, mismatches, checked/unchecked instruction
    totals and family counts. It does not compare production_admission (absent
    from the predecessor schema) and says so explicitly.
    """
    problems = []

    def case_index(doc, label):
        cases = doc.get("cases")
        if not isinstance(cases, list) or not cases:
            problems.append(f"{label}: cases must be a non-empty list")
            return {}
        index = {}
        for case in cases:
            if not isinstance(case, dict) or not isinstance(case.get("id"), str):
                problems.append(f"{label}: every case needs a string id")
                return {}
            if case["id"] in index:
                problems.append(f"{label}: duplicate case id {case['id']}")
                return {}
            index[case["id"]] = case
        return index

    def validate_independent_doc(doc, label):
        """Closed-shape validation of an independent-semantics document before comparing.

        Malformed input is a validation failure, never an invariance outcome: shape
        violations raise ScanError rather than degrading to invariant_holds=False,
        because a malformed document is not evidence at all — it cannot even be
        compared. Only well-formed documents with differing values produce
        invariance problems.
        """
        if not isinstance(doc, dict) or set(doc) != INDEPENDENT_SEMANTICS_TOP_KEYS:
            raise ScanError(f"{label}: top-level keys must be exactly {sorted(INDEPENDENT_SEMANTICS_TOP_KEYS)}")
        if doc.get("schema_version") != F0_INDEPENDENT_SEMANTICS_SCHEMA:
            raise ScanError(f"{label}: unexpected schema_version {doc.get('schema_version')!r}")
        validate_summary_shape(doc.get("summary"), label)
        validate_isem_top_level_scalars(doc, label)
        cases = doc.get("cases")
        if not isinstance(cases, list):
            raise ScanError(f"{label}: cases must be a list")
        for case in cases:
            validate_isem_case_shape(case, f"{label} case {case.get('id') if isinstance(case, dict) else '?'}")
            for mode in ("advisory", "required"):
                entry = case.get(mode)
                validate_mode_entry_shape(entry, f"{label} case {case.get('id')} {mode}")
                validate_stdout_json_shape(entry.get("stdout_json"), f"{label} case {case.get('id')} {mode}")
        return True

    validate_independent_doc(current, "current")
    validate_independent_doc(predecessor, "predecessor")
    cur_shape_ok = pre_shape_ok = True

    cur_cases = case_index(current, "current")
    pre_cases = case_index(predecessor, "predecessor")
    case_set_equal = sorted(cur_cases) == sorted(pre_cases)
    if not case_set_equal:
        problems.append("case-id sets differ between measurements")

    per_case_exit_equal = True
    mismatches_equal = True
    for case_id in sorted(set(cur_cases) & set(pre_cases)):
        for mode in ("advisory", "required"):
            cur_mode = cur_cases[case_id].get(mode, {})
            pre_mode = pre_cases[case_id].get(mode, {})
            if cur_mode.get("exit") != pre_mode.get("exit"):
                per_case_exit_equal = False
                problems.append(f"case {case_id} {mode}: exit differs")
            cur_stdout = cur_mode.get("stdout_json") if isinstance(cur_mode, dict) else None
            pre_stdout = pre_mode.get("stdout_json") if isinstance(pre_mode, dict) else None
            cur_isem = cur_stdout.get("independent_semantics") if isinstance(cur_stdout, dict) else None
            pre_isem = pre_stdout.get("independent_semantics") if isinstance(pre_stdout, dict) else None
            cur_mism = cur_isem.get("mismatch_count") if isinstance(cur_isem, dict) else None
            pre_mism = pre_isem.get("mismatch_count") if isinstance(pre_isem, dict) else None
            if cur_mism is None or pre_mism is None:
                # fail closed: a missing mismatch count means the comparison cannot run,
                # never a vacuous pass (the shape validator already recorded the problem)
                if cur_shape_ok and pre_shape_ok:
                    problems.append(f"case {case_id} {mode}: mismatch count missing; comparison impossible")
                mismatches_equal = False
            elif cur_mism != pre_mism:
                mismatches_equal = False
                problems.append(f"case {case_id} {mode}: mismatch count differs")

    def nested_summary(doc_summary, mode, field):
        if not isinstance(doc_summary, dict):
            return None
        mode_summary = doc_summary.get(mode)
        if not isinstance(mode_summary, dict):
            return None
        return mode_summary.get(field)

    summary_equal = {}
    for mode in ("advisory", "required"):
        for field in ("cases_passing", "cases_total", "checked_instructions", "unchecked_instructions", "mismatches", "family_counts", "functions_checked_all", "functions_total"):
            cur_value = nested_summary(current.get("summary"), mode, field)
            pre_value = nested_summary(predecessor.get("summary"), mode, field)
            summary_equal[f"{mode}.{field}"] = cur_value == pre_value
            if cur_value != pre_value:
                problems.append(f"summary.{mode}.{field} differs: {cur_value!r} vs {pre_value!r}")

    return {
        "scope": "shared_measurement_surface_only",
        "compared_fields": sorted(summary_equal),
        "not_compared": ["production_admission (absent from the predecessor schema)"],
        "case_set_equal": case_set_equal,
        "per_case_exit_equal": per_case_exit_equal,
        "mismatches_equal": mismatches_equal,
        "summary_fields_equal": summary_equal,
        "invariant_holds": not problems,
        "problems": problems,
    }


# ---------------------------------------------------------------------------
# Generalized lexical zero-immediate scan (strictly lexical subset signal)
# ---------------------------------------------------------------------------

# objdump AT&T disassembly lines look like:
#    3:\t48 83 c7 00          \tadd    $0x0,%rdi
_OBJDUMP_LINE = re.compile(r"^\s*([0-9a-f]+):\t(?:[0-9a-f]{2} )+\s*\t?([a-z0-9.]+)\s+(.*)$")
_ZERO_IMMEDIATE = re.compile(r"^\$0x0+(?:,|$)")


def scan_objdump_lines(lines, source_label: str) -> list[dict]:
    """Detect literal zero-immediate add/sub instruction rows in objdump AT&T text.

    Strictly lexical: a hit means the instruction text carries a literal zero
    immediate on add/sub; it says nothing about whether the register is an F0
    store-base candidate, whether the arithmetic is semantically neutral in
    context, or whether canonicalization would fire. Subtract forms using
    objdump's Intel operand order are not supported; AT&T only.
    """
    rows = []
    for line in lines:
        match = _OBJDUMP_LINE.match(line)
        if not match:
            continue
        offset, mnemonic, operands = match.groups()
        if not re.fullmatch(r"(add|sub)([bwlq])?", mnemonic):
            continue
        if _ZERO_IMMEDIATE.match(operands.strip()):
            rows.append({
                "source": source_label,
                "instruction_offset": int(offset, 16),
                "mnemonic": mnemonic,
                "operands": operands.strip(),
            })
    return rows


def scan_synthetic_positive_fixture(fixture: dict) -> dict:
    """Recompute the positive-control canonicalization counts from the pinned fixture rows.

    Shape validation is shared with verify_machine_tv_f0_measurement.validate_synthetic_positive
    — exact keys, pinned schema/fixture_id/outcome, source atom text, machine hex and
    admission-row shape — converted to fail-closed ScanError.
    """
    import importlib.util

    verifier_path = Path(__file__).resolve().parent / "verify_machine_tv_f0_measurement.py"
    spec = importlib.util.spec_from_file_location("verify_machine_tv_f0_measurement", verifier_path)
    f0verify = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(f0verify)

    errors: list[str] = []
    f0verify.validate_synthetic_positive(fixture, errors)
    if errors:
        raise ScanError(f"synthetic positive fixture: {'; '.join(errors)}")
    admissions = fixture.get("expected_admissions")
    canonical = sum(1 for row in admissions if row.get("recognition") == "f0a0_canonicalized_exact_right_zero")
    bvadd = sum(1 for row in admissions if row.get("rewrite_operations") == ["bvadd"])
    bvsub = sum(1 for row in admissions if row.get("rewrite_operations") == ["bvsub"])
    return {
        "fixture_id": fixture.get("fixture_id"),
        "grouped_admission_rows": len(admissions),
        "canonicalized_rows": canonical,
        "bvadd_zero_right_rewrites": bvadd,
        "bvsub_zero_right_rewrites": bvsub,
        "fires_canonicalization": canonical > 0,
    }


def canonical_input_path(path: Path) -> str:
    """Stable repo-relative rendering of an input path, independent of how the caller wrote it.

    Artifact bytes must not depend on whether the evidence dir was passed as a
    relative or absolute path; both resolve to the same canonical form.
    """
    try:
        return str(Path(path).resolve().relative_to(REPO_ROOT))
    except ValueError:
        return str(path)


def build_scan(evidence_dir: Path, predecessor_dir: Path | None) -> dict:
    docs, pins, manifest = _load_pinned_artifacts(evidence_dir, expected_manifest_schema=F0A0_MANIFEST_SCHEMA)
    for required in ("machine_tv_bench", "independent_semantics"):
        if required not in docs:
            raise ScanError(f"evidence manifest does not pin required artifact {required!r}")

    manifest_schema_docs = strict_json_loads((evidence_dir / "manifest.json").read_bytes(), "manifest.json")
    if manifest_schema_docs.get("schema_version") != MANIFEST_SCHEMA:
        raise ScanError(f"unexpected measurement manifest schema {manifest_schema_docs.get('schema_version')!r}")

    validate_independent_semantics_crosslinks(
        docs["independent_semantics"], pins, manifest, "independent_semantics", require_measured_implementation=True
    )

    bench = docs["machine_tv_bench"]
    population = derive_population(bench)
    per_case = scan_independent_semantics(docs["independent_semantics"], population, "independent_semantics")
    validate_cohort_binding(bench, docs["independent_semantics"], "independent_semantics")
    cohort = aggregate_cohort(per_case)

    artifact = {
        "schema_version": SCAN_SCHEMA,
        "inputs": {
            "evidence_dir": canonical_input_path(evidence_dir),
            "artifact_digests": pins,
            "measured_implementation": manifest_schema_docs.get("measured_implementation"),
        },
        "population": {
            "derivation": "fixed.native.outcome == 'accepted' in the pinned machine_tv_bench.json; never selected after outcomes",
            "case_count": len(population),
            "case_ids": population,
        },
        "per_case": [
            {
                "id": case_id,
                "atom": per_case[case_id]["atom"],
                "modes_agree": per_case[case_id]["modes_agree"],
                "counts": per_case[case_id]["modes"]["advisory"],
            }
            for case_id in population
        ],
        "cohort": cohort,
        "boundary": list(BOUNDARY_STATEMENTS),
    }

    if "synthetic_positive" in docs:
        artifact["synthetic_positive_control"] = scan_synthetic_positive_fixture(docs["synthetic_positive"])

    if predecessor_dir is not None:
        pre_docs, pre_pins, pre_manifest = _load_pinned_artifacts(predecessor_dir, expected_manifest_schema=F0_MANIFEST_SCHEMA)
        if "independent_semantics" not in pre_docs:
            raise ScanError("predecessor manifest does not pin independent_semantics")
        validate_independent_semantics_crosslinks(
            pre_docs["independent_semantics"], pre_pins, pre_manifest,
            "predecessor independent_semantics", require_measured_implementation=False,
        )
        if "machine_tv_bench" not in pre_docs:
            raise ScanError("predecessor manifest does not pin machine_tv_bench")
        artifact["predecessor_invariance"] = compare_predecessor(
            docs["independent_semantics"], pre_docs["independent_semantics"]
        )
        validate_cohort_binding(pre_docs["machine_tv_bench"], pre_docs["independent_semantics"], "predecessor independent_semantics")
        artifact["inputs"]["predecessor_dir"] = canonical_input_path(predecessor_dir)
        artifact["inputs"]["predecessor_artifact_digests"] = pre_pins

    return artifact


def validate_scan_artifact(artifact_bytes: bytes, evidence_dir: Path, predecessor_dir: Path | None) -> list[str]:
    """Strict fail-closed validation of a committed scan artifact.

    Recomputes the scan from the pinned inputs and requires byte identity, then
    applies structural checks the recomputation cannot see (schema id, exact
    boundary statements, key sets). Returns a list of problems; empty means valid.
    """
    problems = []
    try:
        artifact = strict_json_loads(artifact_bytes, "scan artifact")
    except ScanError as exc:
        return [str(exc)]
    if artifact.get("schema_version") != SCAN_SCHEMA:
        problems.append(f"unexpected schema_version {artifact.get('schema_version')!r}")
    expected_keys = {"schema_version", "inputs", "population", "per_case", "cohort", "boundary"}
    if "synthetic_positive_control" in artifact:
        expected_keys.add("synthetic_positive_control")
    if predecessor_dir is not None or "predecessor_invariance" in artifact:
        expected_keys.add("predecessor_invariance")
    if set(artifact) != expected_keys:
        problems.append(f"top-level keys {sorted(artifact)} != expected {sorted(expected_keys)}")
    boundary = artifact.get("boundary")
    if boundary != BOUNDARY_STATEMENTS:
        problems.append("boundary statements deviate from the pinned non-claim list")
    try:
        recomputed = build_scan(evidence_dir, predecessor_dir)
        if canonical_json(recomputed) != artifact_bytes:
            problems.append("artifact bytes differ from deterministic recomputation over the pinned inputs")
    except ScanError as exc:
        problems.append(f"recomputation failed closed: {exc}")
    return problems


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    scan = sub.add_parser("scan", help="build the canonical cohort-scan artifact deterministically")
    scan.add_argument("--evidence-dir", type=Path, default=DEFAULT_EVIDENCE_DIR)
    scan.add_argument("--predecessor-dir", type=Path, default=DEFAULT_PREDECESSOR_DIR)
    scan.add_argument("--no-predecessor", action="store_true")
    scan.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)

    validate = sub.add_parser("validate", help="strict fail-closed validation of a committed scan artifact")
    validate.add_argument("artifact", type=Path)
    validate.add_argument("--evidence-dir", type=Path, default=DEFAULT_EVIDENCE_DIR)
    validate.add_argument("--predecessor-dir", type=Path, default=DEFAULT_PREDECESSOR_DIR)
    validate.add_argument("--no-predecessor", action="store_true")

    lexical = sub.add_parser("scan-objdump", help="lexical zero-immediate scan over objdump AT&T text on stdin")
    lexical.add_argument("--source-label", default="stdin")

    return parser


def path_has_symlink_component(path: Path) -> bool:
    """True when any existing component of the path is a symlink.

    A symlinked intermediate directory defeats containment checks based on
    lexical paths, so such outputs are rejected fail-closed. Missing trailing
    components are fine — they are exactly what a fresh output looks like.
    """
    current = path if path.is_absolute() else Path.cwd() / path
    probe = current
    while not probe.exists():
        parent = probe.parent
        if parent == probe:
            return False
        probe = parent
    while True:
        if probe.is_symlink():
            return True
        parent = probe.parent
        if parent == probe:
            return False
        probe = parent


def output_containment_problems(output_path: Path, protected_roots: list[Path]) -> list[str]:
    """Fail-closed containment check for scan outputs.

    The scan derives from closed evidence sets; writing the output inside (or
    as, or around) a protected root would contaminate the evidence it claims
    to leave untouched. Rejects output inside a root, output equal to a root,
    a root inside the output path, and any symlink component.
    """
    problems = []
    if path_has_symlink_component(output_path):
        problems.append(f"output path has a symlink component: {output_path}")
        return problems
    out_real = Path(os.path.realpath(output_path))
    for root in protected_roots:
        if root is None:
            continue
        root_real = Path(os.path.realpath(root))
        if out_real == root_real:
            problems.append(f"output path is the evidence root itself: {output_path}")
            continue
        if root_real in out_real.parents or out_real == root_real:
            problems.append(f"output path is inside the closed evidence root {root}: {output_path}")
        elif out_real in root_real.parents:
            problems.append(f"output path contains the closed evidence root {root}: {output_path}")
    return problems


def _write_bytes_once_or_identical(path: Path, payload: bytes) -> str:
    if path.is_symlink():
        raise ScanError(f"refusing symlink output path: {path}")
    if path.exists():
        if path.read_bytes() == payload:
            return "identical"
        raise ScanError(f"refusing to overwrite differing existing artifact: {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(payload)
    return "written"


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "scan":
            predecessor = None if args.no_predecessor else args.predecessor_dir
            problems = output_containment_problems(
                args.output, [args.evidence_dir, predecessor]
            )
            if problems:
                raise ScanError("output containment violation: " + "; ".join(problems))
            artifact = build_scan(args.evidence_dir, predecessor)
            payload = canonical_json(artifact)
            outcome = _write_bytes_once_or_identical(args.output, payload)
            print(json.dumps({
                "outcome": outcome,
                "output": str(args.output),
                "sha256": sha256_hex(payload),
                "bytes": len(payload),
                "cohort_cases": artifact["cohort"]["case_count"],
                "canonicalized_firing_cases": artifact["cohort"]["canonicalized_firing_case_count"],
            }, sort_keys=True))
            return 0
        if args.command == "validate":
            if args.artifact.is_symlink() or not args.artifact.is_file():
                print(f"scan artifact missing or symlink: {args.artifact}", file=sys.stderr)
                return 1
            predecessor = None if args.no_predecessor else args.predecessor_dir
            problems = validate_scan_artifact(args.artifact.read_bytes(), args.evidence_dir, predecessor)
            if problems:
                for problem in problems:
                    print(f"invalid: {problem}", file=sys.stderr)
                return 1
            print(json.dumps({"outcome": "verified", "artifact": str(args.artifact)}, sort_keys=True))
            return 0
        if args.command == "scan-objdump":
            rows = scan_objdump_lines(sys.stdin.read().splitlines(), args.source_label)
            print(json.dumps({"rows": rows, "zero_immediate_row_count": len(rows)}, sort_keys=True, indent=2))
            return 0
    except ScanError as exc:
        print(f"scan error: {exc}", file=sys.stderr)
        return 2
    return 2


if __name__ == "__main__":
    sys.exit(main())
