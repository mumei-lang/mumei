#!/usr/bin/env python3
"""Consumer-side consistency checks for digest-pinned F0 measurement artifacts.

This verifies byte identity and recomputes the published benchmark/independent-
semantics aggregate figures from the committed raw JSON artifacts. It does not
authenticate the producer, reproduce the measured binary, or prove machine-code
semantics; those limits must stay explicit in the analysis report.
"""

from __future__ import annotations

import hashlib
import json
import sys
from collections import Counter
from pathlib import Path

MAX_JSON_DOCUMENT_BYTES = 64 * 1024 * 1024


def reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key")
        result[key] = value
    return result


def reject_nonfinite_json_constant(_value: str) -> None:
    raise ValueError("non-finite JSON constant")


def strict_json_load_bytes(data: bytes) -> object:
    if len(data) > MAX_JSON_DOCUMENT_BYTES:
        raise ValueError("JSON document exceeds byte cap")
    return json.loads(
        data.decode("utf-8"),
        object_pairs_hook=reject_duplicate_keys,
        parse_constant=reject_nonfinite_json_constant,
    )



def is_sha256_hex(value: object) -> bool:
    return (
        isinstance(value, str)
        and len(value) == 64
        and all(c in "0123456789abcdef" for c in value)
    )


def verify_case_cohort_bindings(
    bench: dict,
    cases: list[dict],
    errors: list[str],
    require_production_admission: bool = False,
) -> None:
    """Bind the independent cohort to exactly the fixed-accepted bench cases.

    Count equality alone is not evidence: a duplicated case ID can hide a
    missing case. Each retained execution must also bind back to the same
    fixed build and bundle manifest digest selected from the benchmark bytes.
    """

    bench_cases = bench.get("cases")
    if not isinstance(bench_cases, list):
        errors.append("benchmark.cases: not a list")
        return

    accepted: dict[str, tuple[object, object]] = {}
    bench_ids: set[str] = set()
    for position, case in enumerate(bench_cases):
        label = f"benchmark.cases[{position}]"
        if not isinstance(case, dict):
            errors.append(f"{label}: not an object")
            continue
        case_id = case.get("id")
        if not isinstance(case_id, str) or not case_id:
            errors.append(f"{label}.id: missing or not a non-empty string")
            continue
        if case_id in bench_ids:
            errors.append(f"{label}.id: duplicate benchmark case ID {case_id!r}")
        bench_ids.add(case_id)
        fixed = case.get("fixed")
        native = fixed.get("native") if isinstance(fixed, dict) else None
        if not isinstance(native, dict):
            errors.append(f"{label}.fixed.native: missing or not an object")
            continue
        if native.get("outcome") == "accepted":
            accepted[case_id] = (case.get("atom"), native.get("build_id"))

    independent_cases: dict[str, dict] = {}
    independent_ids: set[str] = set()
    for position, case in enumerate(cases):
        label = f"independent.cases[{position}]"
        if not isinstance(case, dict):
            errors.append(f"{label}: not an object")
            continue
        case_id = case.get("id")
        if not isinstance(case_id, str) or not case_id:
            errors.append(f"{label}.id: missing or not a non-empty string")
            continue
        if case_id in independent_ids:
            errors.append(f"{label}.id: duplicate independent case ID {case_id!r}")
        independent_ids.add(case_id)
        independent_cases[case_id] = case

    missing = sorted(set(accepted) - set(independent_cases))
    unexpected = sorted(set(independent_cases) - set(accepted))
    if missing:
        errors.append(f"independent.cases: missing fixed-accepted case IDs {missing!r}")
    if unexpected:
        errors.append(
            f"independent.cases: IDs outside the fixed-accepted cohort {unexpected!r}"
        )

    for case_id in sorted(set(accepted) & set(independent_cases)):
        expected_atom, expected_build = accepted[case_id]
        case = independent_cases[case_id]
        label = f"independent.cases[{case_id}]"
        compare(f"{label}.atom", case.get("atom"), expected_atom, errors)
        compare(f"{label}.build_id", case.get("build_id"), expected_build, errors)
        compare(
            f"{label}.manifest_sha256",
            case.get("manifest_sha256"),
            case.get("build_id"),
            errors,
        )
        if not is_sha256_hex(case.get("build_id")):
            errors.append(f"{label}.build_id: not a lowercase sha256 hex digest")
        if not is_sha256_hex(case.get("manifest_sha256")):
            errors.append(f"{label}.manifest_sha256: not a lowercase sha256 hex digest")
        for mode in ("advisory", "required"):
            record = case.get(mode)
            stdout_json = record.get("stdout_json") if isinstance(record, dict) else None
            if not isinstance(stdout_json, dict):
                errors.append(f"{label}.{mode}.stdout_json: missing or not an object")
                continue
            compare(
                f"{label}.{mode}.stdout_json.build_id",
                stdout_json.get("build_id"),
                expected_build,
                errors,
            )
            if require_production_admission:
                validate_production_admission(
                    stdout_json.get("production_admission"),
                    f"{label}.{mode}.stdout_json.production_admission",
                    errors,
                )
        if require_production_admission:
            advisory = case.get("advisory")
            required = case.get("required")
            advisory_json = advisory.get("stdout_json") if isinstance(advisory, dict) else None
            required_json = required.get("stdout_json") if isinstance(required, dict) else None
            if isinstance(advisory_json, dict) and isinstance(required_json, dict):
                compare(
                    f"{label}.production_admission advisory/required equality",
                    required_json.get("production_admission"),
                    advisory_json.get("production_admission"),
                    errors,
                )


def outcome_counts(bench: dict, compiler: str) -> dict[str, int]:
    return dict(
        sorted(
            Counter(
                case[compiler]["native"].get("outcome") for case in bench["cases"]
            ).items()
        )
    )


def independent_totals(cases: list[dict], mode: str) -> dict:
    passing = checked = unchecked = mismatches = 0
    reasons: dict[str, int] = {}
    reason_cases: dict[str, set[str]] = {}
    function_total = functions_checked_all = 0
    family_counts: dict[str, int] = {}
    roles = {
        role: {"total": 0, "checked_all": 0, "checked": 0, "unchecked": 0}
        for role in ("target/helper atoms", "user entry atom", "C main wrapper")
    }
    for case in cases:
        record = case.get(mode) or {}
        doc = record.get("stdout_json") or {}
        source = doc.get("independent_semantics") or {}
        checked += source.get("checked_instruction_count", 0)
        unchecked += source.get("unchecked_instruction_count", 0)
        mismatches += source.get("mismatch_count", 0)
        passing += record.get("exit") == 0
        case_reasons: set[str] = set()
        functions = source.get("functions") or {}
        for function in functions.values():
            for form in function.get("unchecked_forms") or []:
                reason = form.get("reason")
                if reason:
                    reasons[reason] = reasons.get(reason, 0) + 1
                    case_reasons.add(reason)
        for reason in case_reasons:
            reason_cases.setdefault(reason, set()).add(case["id"])
        for name, function in functions.items():
            function_total += 1
            checked_all = function.get("status") == "checked_all"
            functions_checked_all += checked_all
            role = "target/helper atoms"
            if name == "main":
                role = "C main wrapper"
            elif name == "__mumei_user_main":
                role = "user entry atom"
            bucket = roles[role]
            bucket["total"] += 1
            bucket["checked_all"] += checked_all
            bucket["checked"] += function.get("checked_instruction_count", 0)
            bucket["unchecked"] += function.get("unchecked_instruction_count", 0)
            for family, count in (function.get("checked_forms") or {}).items():
                family_counts[family] = family_counts.get(family, 0) + count
    return {
        "cases_passing": passing,
        "cases_total": len(cases),
        "functions_checked_all": functions_checked_all,
        "functions_total": function_total,
        "checked_instructions": checked,
        "unchecked_instructions": unchecked,
        "mismatches": mismatches,
        "unchecked_reason_case_counts": reasons,
        "unchecked_reason_case_ids": {
            reason: sorted(ids) for reason, ids in sorted(reason_cases.items())
        },
        "family_counts": dict(sorted(family_counts.items())),
        "function_roles": roles,
    }



def expect_exact_keys(label: str, value: object, keys: set[str], errors: list[str]) -> bool:
    if not isinstance(value, dict):
        errors.append(f"{label}: missing or not an object")
        return False
    actual = set(value)
    if actual != keys:
        errors.append(
            f"{label}: key set mismatch, missing {sorted(keys - actual)!r}, unexpected {sorted(actual - keys)!r}"
        )
        return False
    return True


def nonnegative_int(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


PRODUCTION_STORE_KEYS = {
    "function",
    "instruction_offset",
    "instruction",
    "displacement",
    "recognition",
    "rewrite_operations",
    "path_occurrences",
}
SYNTHETIC_STORE_KEYS = PRODUCTION_STORE_KEYS - {"function"}
PRODUCTION_COUNT_KEYS = {
    "store_count",
    "distinct_static_store_site_count",
    "direct_exact_ast_store_count",
    "f0a0_canonicalized_exact_right_zero_store_count",
    "zero_right_rewrite_count",
    "bvadd_zero_right_rewrite_count",
    "bvsub_zero_right_rewrite_count",
    "path_occurrence_count",
}
RECOGNITIONS = {"direct_exact_ast", "f0a0_canonicalized_exact_right_zero"}
ZERO_OPERATIONS = {"bvadd", "bvsub"}


def validate_admission_stores(
    stores: object,
    label: str,
    errors: list[str],
    *,
    require_function: bool,
) -> dict[str, int]:
    totals = {
        "store_count": 0,
        "distinct_static_store_site_count": 0,
        "direct_exact_ast_store_count": 0,
        "f0a0_canonicalized_exact_right_zero_store_count": 0,
        "zero_right_rewrite_count": 0,
        "bvadd_zero_right_rewrite_count": 0,
        "bvsub_zero_right_rewrite_count": 0,
        "path_occurrence_count": 0,
    }
    if not isinstance(stores, list):
        errors.append(f"{label}: missing or not a list")
        return totals
    keys = PRODUCTION_STORE_KEYS if require_function else SYNTHETIC_STORE_KEYS
    totals["store_count"] = len(stores)
    static_sites = set()
    full_rows = set()
    for index, store in enumerate(stores):
        store_label = f"{label}[{index}]"
        if not expect_exact_keys(store_label, store, keys, errors):
            continue
        assert isinstance(store, dict)
        if require_function and (
            not isinstance(store.get("function"), str) or not store.get("function")
        ):
            errors.append(f"{store_label}.function: missing or not a non-empty string")
        if not nonnegative_int(store.get("instruction_offset")):
            errors.append(f"{store_label}.instruction_offset: not a non-negative integer")
        if not isinstance(store.get("instruction"), str) or not store.get("instruction"):
            errors.append(f"{store_label}.instruction: missing or not a non-empty string")
        if not nonnegative_int(store.get("displacement")):
            errors.append(f"{store_label}.displacement: not a non-negative integer")
        recognition = store.get("recognition")
        if recognition not in RECOGNITIONS:
            errors.append(f"{store_label}.recognition: unknown enum value {recognition!r}")
            continue
        operations = store.get("rewrite_operations")
        if not isinstance(operations, list) or any(
            operation not in ZERO_OPERATIONS for operation in operations
        ):
            errors.append(f"{store_label}.rewrite_operations: not a bvadd/bvsub enum list")
            continue
        if recognition == "direct_exact_ast" and operations:
            errors.append(
                f"{store_label}: direct exact-AST admission non-exclusively carries rewrites"
            )
        if recognition == "f0a0_canonicalized_exact_right_zero" and not operations:
            errors.append(
                f"{store_label}: canonicalized admission has no zero-right rewrite attribution"
            )
        static_site = (
            store.get("function") if require_function else None,
            store.get("instruction_offset"),
            store.get("instruction"),
            store.get("displacement"),
        )
        full_row = static_site + (
            recognition,
            tuple(operations),
        )
        if full_row in full_rows:
            errors.append(
                f"{store_label}: duplicate grouped admission row; rows must already be grouped"
            )
        full_rows.add(full_row)
        static_sites.add(static_site)
        occurrences = store.get("path_occurrences")
        if not nonnegative_int(occurrences) or occurrences == 0:
            errors.append(f"{store_label}.path_occurrences: not a positive integer")
            occurrences = 0
        if recognition == "direct_exact_ast":
            totals["direct_exact_ast_store_count"] += 1
        else:
            totals["f0a0_canonicalized_exact_right_zero_store_count"] += 1
        totals["zero_right_rewrite_count"] += len(operations)
        totals["bvadd_zero_right_rewrite_count"] += operations.count("bvadd")
        totals["bvsub_zero_right_rewrite_count"] += operations.count("bvsub")
        totals["path_occurrence_count"] += occurrences
    totals["distinct_static_store_site_count"] = len(static_sites)
    return totals


def validate_production_admission(
    admission: object, label: str, errors: list[str]
) -> dict[str, int]:
    empty = {key: 0 for key in PRODUCTION_COUNT_KEYS}
    if not expect_exact_keys(
        label,
        admission,
        {
            "schema_version",
            "scope",
            "canonicalization_fragment",
            "count_semantics",
            "fallback_provenance",
            "stores",
            "counts",
        },
        errors,
    ):
        return empty
    assert isinstance(admission, dict)
    compare(
        f"{label}.schema_version",
        admission.get("schema_version"),
        "mumei.machine-tv-production-admission/v1",
        errors,
    )
    compare(
        f"{label}.scope",
        admission.get("scope"),
        "f0_scalar_qword_callee_sret_result_store_admission",
        errors,
    )
    compare(
        f"{label}.canonicalization_fragment",
        admission.get("canonicalization_fragment"),
        "semantic_exact_right_zero_qword_add_sub",
        errors,
    )
    count_semantics = admission.get("count_semantics")
    if expect_exact_keys(
        f"{label}.count_semantics",
        count_semantics,
        {"stores", "rewrite_operations"},
        errors,
    ):
        assert isinstance(count_semantics, dict)
        compare(
            f"{label}.count_semantics.stores",
            count_semantics.get("stores"),
            "grouped_admission_rows_not_unique_static_store_sites",
            errors,
        )
        compare(
            f"{label}.count_semantics.rewrite_operations",
            count_semantics.get("rewrite_operations"),
            "row_attributions_not_path_occurrences",
            errors,
        )
    fallback_provenance = admission.get("fallback_provenance")
    if expect_exact_keys(
        f"{label}.fallback_provenance",
        fallback_provenance,
        {"memory_source_arithmetic", "memory_loads", "direct_exact_ast"},
        errors,
    ):
        assert isinstance(fallback_provenance, dict)
        for key, expected in {
            "memory_source_arithmetic": "not_canonicalized",
            "memory_loads": "opaque_to_canonicalized_fallback",
            "direct_exact_ast": "unchanged_by_fallback_provenance",
        }.items():
            compare(
                f"{label}.fallback_provenance.{key}",
                fallback_provenance.get(key),
                expected,
                errors,
            )
    recomputed = validate_admission_stores(
        admission.get("stores"), f"{label}.stores", errors, require_function=True
    )
    counts = admission.get("counts")
    if expect_exact_keys(f"{label}.counts", counts, PRODUCTION_COUNT_KEYS, errors):
        assert isinstance(counts, dict)
        for key in sorted(PRODUCTION_COUNT_KEYS):
            if not nonnegative_int(counts.get(key)):
                errors.append(f"{label}.counts.{key}: not a non-negative integer")
            compare(f"{label}.counts.{key}", counts.get(key), recomputed[key], errors)
    compare(
        f"{label}.counts recognition exclusivity",
        recomputed["direct_exact_ast_store_count"]
        + recomputed["f0a0_canonicalized_exact_right_zero_store_count"],
        recomputed["store_count"],
        errors,
    )
    compare(
        f"{label}.counts operation attribution",
        recomputed["bvadd_zero_right_rewrite_count"]
        + recomputed["bvsub_zero_right_rewrite_count"],
        recomputed["zero_right_rewrite_count"],
        errors,
    )
    return recomputed


def production_admission_totals(cases: list[dict], mode: str) -> dict[str, int]:
    totals = {key: 0 for key in PRODUCTION_COUNT_KEYS}
    for case in cases:
        record = case.get(mode)
        doc = record.get("stdout_json") if isinstance(record, dict) else None
        admission = doc.get("production_admission") if isinstance(doc, dict) else None
        counts = admission.get("counts") if isinstance(admission, dict) else None
        if not isinstance(counts, dict):
            continue
        for key in totals:
            value = counts.get(key)
            if nonnegative_int(value):
                totals[key] += value
    return totals


def validate_synthetic_positive(fixture: object, errors: list[str]) -> dict[str, int]:
    label = "synthetic_positive"
    empty = {key: 0 for key in PRODUCTION_COUNT_KEYS}
    if not expect_exact_keys(
        label,
        fixture,
        {
            "schema_version",
            "fixture_id",
            "source",
            "machine_code_hex",
            "expected_outcome",
            "expected_admissions",
        },
        errors,
    ):
        return empty
    assert isinstance(fixture, dict)
    compare(
        "synthetic_positive.schema_version",
        fixture.get("schema_version"),
        "mumei.machine-tv-f0a0-synthetic-positive/v1",
        errors,
    )
    compare(
        "synthetic_positive.fixture_id",
        fixture.get("fixture_id"),
        "f0a0_add_zero_hidden_pointer_qword_sret_store",
        errors,
    )
    compare(
        "synthetic_positive.expected_outcome",
        fixture.get("expected_outcome"),
        "equivalent_within_profile",
        errors,
    )
    if not isinstance(fixture.get("source"), str) or "atom make" not in fixture.get("source", ""):
        errors.append("synthetic_positive.source: missing pinned source text")
    machine_hex = fixture.get("machine_code_hex")
    if (
        not isinstance(machine_hex, str)
        or not machine_hex
        or len(machine_hex) % 2 != 0
        or any(c not in "0123456789abcdef" for c in machine_hex)
    ):
        errors.append("synthetic_positive.machine_code_hex: not non-empty lowercase hex bytes")
    totals = validate_admission_stores(
        fixture.get("expected_admissions"),
        "synthetic_positive.expected_admissions",
        errors,
        require_function=False,
    )
    if totals["f0a0_canonicalized_exact_right_zero_store_count"] == 0:
        errors.append("synthetic_positive: canonicalization did not fire in pinned positive fixture")
    if totals["direct_exact_ast_store_count"] != 0:
        errors.append("synthetic_positive: canonical firing is not exclusively attributed")
    if totals["zero_right_rewrite_count"] == 0:
        errors.append("synthetic_positive: no zero-right rewrite operation attributed")
    return totals


def compare(label: str, actual: object, expected: object, errors: list[str]) -> None:
    if actual != expected:
        errors.append(f"{label}: expected {expected!r}, recomputed {actual!r}")


def verify(manifest_path: Path) -> list[str]:
    errors: list[str] = []
    try:
        manifest_bytes = manifest_path.read_bytes()
        manifest = strict_json_load_bytes(manifest_bytes)
    except (OSError, UnicodeDecodeError, ValueError) as exc:
        return [f"manifest: {exc}"]
    if not isinstance(manifest, dict):
        return ["manifest: top-level JSON value is not an object"]
    root = manifest_path.parent
    schema_version = manifest.get("schema_version")
    manifest_versions = {
        "mumei.machine-tv-f0-measurement-manifest/v1": False,
        "mumei.machine-tv-f0a0-measurement-manifest/v1": True,
    }
    if schema_version not in manifest_versions:
        errors.append(f"manifest.schema_version: unknown schema version {schema_version!r}")
        return errors
    f0a0_manifest = manifest_versions[schema_version]
    expected_manifest_keys = {
        "schema_version",
        "artifacts",
        "expected",
        "measured_implementation" if f0a0_manifest else "measured_implementation_commit",
    }
    if not expect_exact_keys("manifest", manifest, expected_manifest_keys, errors):
        return errors
    artifacts = manifest.get("artifacts") or {}
    expected_artifact_keys = {"machine_tv_bench", "independent_semantics"}
    if f0a0_manifest:
        expected_artifact_keys.add("synthetic_positive")
    expect_exact_keys("manifest.artifacts", artifacts, expected_artifact_keys, errors)
    artifact_names = ["machine_tv_bench", "independent_semantics"]
    if f0a0_manifest or "synthetic_positive" in artifacts:
        artifact_names.append("synthetic_positive")
    loaded: dict[str, tuple[Path, object, str]] = {}
    for name in artifact_names:
        spec = artifacts.get(name) or {}
        relative = spec.get("path")
        expected_digest = spec.get("sha256")
        if (
            not isinstance(relative, str)
            or not relative
            or Path(relative).is_absolute()
            or ".." in Path(relative).parts
        ):
            errors.append(f"artifacts.{name}.path: missing or unsafe relative path")
            continue
        path = root / relative
        try:
            data = path.read_bytes()
        except OSError as exc:
            errors.append(f"artifacts.{name}: {exc}")
            continue
        digest = hashlib.sha256(data).hexdigest()
        compare(f"artifacts.{name}.sha256", digest, expected_digest, errors)
        try:
            document = strict_json_load_bytes(data)
        except (UnicodeDecodeError, ValueError) as exc:
            errors.append(f"artifacts.{name}: strict JSON rejected: {exc}")
            continue
        loaded[name] = (path, document, digest)

    if "machine_tv_bench" not in loaded or "independent_semantics" not in loaded:
        return errors

    bench = loaded["machine_tv_bench"][1]
    independent = loaded["independent_semantics"][1]
    bench_digest = loaded["machine_tv_bench"][2]
    if not isinstance(bench, dict) or not isinstance(independent, dict):
        errors.append("artifacts: top-level JSON values must be objects")
        return errors

    compare(
        "independent.machine_tv_bench_sha256",
        independent.get("machine_tv_bench_sha256"),
        bench_digest,
        errors,
    )
    binary_digest = independent.get("mumei_binary_sha256")
    if not is_sha256_hex(binary_digest):
        errors.append("independent.mumei_binary_sha256: not a lowercase sha256 hex digest")
    if f0a0_manifest:
        measured = manifest.get("measured_implementation")
        if expect_exact_keys(
            "manifest.measured_implementation",
            measured,
            {"commit", "dirty", "binary_sha256"},
            errors,
        ):
            assert isinstance(measured, dict)
            compare(
                "manifest.measured_implementation.binary_sha256",
                binary_digest,
                measured.get("binary_sha256"),
                errors,
            )
            if not is_sha256_hex(measured.get("binary_sha256")):
                errors.append(
                    "manifest.measured_implementation.binary_sha256: not a lowercase sha256 hex digest"
                )
            compare(
                "manifest.measured_implementation.commit",
                (bench.get("verifier") or {}).get("commit")
                if isinstance(bench.get("verifier"), dict)
                else None,
                measured.get("commit"),
                errors,
            )
            compare(
                "manifest.measured_implementation.dirty",
                (bench.get("verifier") or {}).get("dirty")
                if isinstance(bench.get("verifier"), dict)
                else None,
                measured.get("dirty"),
                errors,
            )

    cases = independent.get("cases")
    if not isinstance(cases, list):
        errors.append("independent.cases: not a list")
        return errors

    verify_case_cohort_bindings(
        bench, cases, errors, require_production_admission=f0a0_manifest
    )

    production_totals_by_mode = {}
    synthetic_totals = None
    if f0a0_manifest:
        if "synthetic_positive" not in loaded:
            errors.append("artifacts.synthetic_positive: required by F0-A0 manifest")
        else:
            synthetic_totals = validate_synthetic_positive(
                loaded["synthetic_positive"][1], errors
            )
        for mode in ("advisory", "required"):
            production_totals_by_mode[mode] = production_admission_totals(cases, mode)

    try:
        expected = manifest.get("expected") or {}
        expected_benchmark = expected.get("benchmark") or {}
        compare(
            "benchmark.fixed_outcomes",
            outcome_counts(bench, "fixed"),
            expected_benchmark.get("fixed_outcomes"),
            errors,
        )
        compare(
            "benchmark.buggy_outcomes",
            outcome_counts(bench, "buggy"),
            expected_benchmark.get("buggy_outcomes"),
            errors,
        )

        expected_independent = expected.get("independent") or {}
        compare(
            "independent.schema_version",
            independent.get("schema_version"),
            expected_independent.get("schema_version"),
            errors,
        )
        compare(
            "independent.accepted_cases",
            independent.get("accepted_cases"),
            len(cases),
            errors,
        )
        compare(
            "independent.expected_accepted_cases",
            independent.get("accepted_cases"),
            expected_independent.get("accepted_cases"),
            errors,
        )
        for mode in ("advisory", "required"):
            compare(
                f"independent.summary.{mode}",
                independent_totals(cases, mode),
                (independent.get("summary") or {}).get(mode),
                errors,
            )
            compare(
                f"expected.independent.{mode}",
                (independent.get("summary") or {}).get(mode),
                (expected_independent.get(mode) or {}),
                errors,
            )
        if f0a0_manifest:
            expected_production = expected.get("production_admission") or {}
            for mode in ("advisory", "required"):
                compare(
                    f"expected.production_admission.{mode}",
                    production_totals_by_mode.get(mode),
                    expected_production.get(mode),
                    errors,
                )
            compare(
                "expected.synthetic_positive",
                synthetic_totals,
                expected.get("synthetic_positive"),
                errors,
            )
    except (AttributeError, KeyError, TypeError) as exc:
        errors.append(f"artifact structure outside expected shape: {exc}")
    return errors


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: verify_machine_tv_f0_measurement.py MANIFEST.json", file=sys.stderr)
        return 2
    errors = verify(Path(sys.argv[1]))
    if errors:
        print("F0 measurement evidence rejected:", file=sys.stderr)
        for error in errors:
            print(f"- {error}", file=sys.stderr)
        return 1
    print("F0 measurement evidence verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
