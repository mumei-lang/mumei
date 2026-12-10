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
    artifacts = manifest.get("artifacts") or {}
    loaded: dict[str, tuple[Path, object, str]] = {}
    for name in ("machine_tv_bench", "independent_semantics"):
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
    if (
        not isinstance(binary_digest, str)
        or len(binary_digest) != 64
        or any(c not in "0123456789abcdef" for c in binary_digest)
    ):
        errors.append("independent.mumei_binary_sha256: not a lowercase sha256 hex digest")

    cases = independent.get("cases")
    if not isinstance(cases, list):
        errors.append("independent.cases: not a list")
        return errors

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
