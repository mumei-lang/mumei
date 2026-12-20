#!/usr/bin/env python3
"""Check a proof bundle against certificate and metrics baselines.

``docs/STDLIB_METRICS.md`` is the committed baseline the regeneration is
compared against.  ``scripts/std_proof_baseline.json`` is the committed
certificate-derived baseline.  This checker is deterministic and offline: it
reads JSON and Markdown only and never invokes cargo or the mumei binary.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

from bundle_std_certs import build_bundle, read_identity_object

MODULE_ROW_RE = re.compile(r"^\|\s*`([^`]+\.mm)`\s*\|", re.MULTILINE)
SUMMARY_RE = re.compile(
    r"Atoms total:\*\*\s*(\d+)\s*\((\d+)\s*proven\s*[·\u00b7]\s*(\d+)\s*trusted\)"
)


def _metric_modules(text: str) -> set[str]:
    return {path[:-3] for path in MODULE_ROW_RE.findall(text)}


def _metric_summary(text: str) -> tuple[int, int, int] | None:
    match = SUMMARY_RE.search(text)
    if not match:
        return None
    return tuple(int(value) for value in match.groups())


def _artifact_file(path: str, certs_dir: Path) -> Path:
    candidate = Path(path)
    if candidate.is_absolute():
        return candidate
    parts = candidate.parts
    marker = ("std", "certs")
    if len(parts) >= 3 and parts[:2] == marker:
        return certs_dir.joinpath(*parts[2:])
    return candidate


BASELINE_FIELDS = (
    "total_modules",
    "total_atoms",
    "proven_atoms",
    "lean_verified_atoms",
    "trusted_atoms",
)
ENVELOPE_IDENTITY_EXCLUSIONS = ("generated_at", "mumei_version")


def _observed_baseline(bundle: dict) -> dict:
    summary = bundle.get("summary") or {}
    non_proven_modules: dict[str, list[dict[str, str]]] = {}
    trusted_modules: dict[str, list[str]] = {}
    for module, certificate in (bundle.get("modules") or {}).items():
        atoms = certificate.get("atoms", [])
        trusted_names = sorted(
            {
                str(atom.get("name", ""))
                for atom in atoms
                if atom.get("status") == "trusted"
            }
        )
        if trusted_names:
            trusted_modules[module] = trusted_names
        pairs = {
            (str(atom.get("name", "")), str(atom.get("z3_check_result", "")))
            for atom in atoms
            if atom.get("status") != "trusted"
            and atom.get("z3_check_result") not in {"unsat", "lean_verified"}
        }
        non_proven = [
            {"name": name, "z3_check_result": result}
            for name, result in sorted(pairs)
        ]
        if non_proven:
            non_proven_modules[module] = non_proven
    return {
        **{field: summary.get(field) for field in BASELINE_FIELDS},
        "modules": non_proven_modules,
        "trusted": trusted_modules,
    }


def _baseline_update_message(observed: dict) -> str:
    return (
        "update scripts/std_proof_baseline.json with:\n"
        f"{json.dumps(observed, indent=2, ensure_ascii=False, default=str)}"
    )


def _bundle_identity(bundle: dict) -> dict:
    # The envelope's distribution label is caller-supplied, not the compiler
    # version recorded in each certificate. Nothing inside a certificate is dropped.
    return {
        key: value
        for key, value in bundle.items()
        if key not in ENVELOPE_IDENTITY_EXCLUSIONS
    }


def _identity_json(value: object) -> object:
    if isinstance(value, dict):
        return {key: _identity_json(item) for key, item in value.items()}
    if isinstance(value, list):
        return [_identity_json(item) for item in value]
    # Preserve JSON types and the exact value of decimal tokens.
    return type(value), value


def _compare_bundle_identity(loaded: dict, generated: dict) -> list[str]:
    observed = _bundle_identity(loaded)
    expected = _bundle_identity(generated)
    failures = [
        f"artifact_identity_invalid: bundle field {field} must be a nonempty string"
        for field in ENVELOPE_IDENTITY_EXCLUSIONS
        if not isinstance(loaded.get(field), str) or not loaded[field]
    ]
    for field in sorted(observed.keys() | expected.keys()):
        if (
            field not in observed
            or field not in expected
            or _identity_json(observed[field]) != _identity_json(expected[field])
        ):
            detail = f"bundle field {field}" if field in expected else "unexpected bundle field"
            failures.append(f"artifact_identity_mismatch: {detail}")
    return failures


def check_drift(
    bundle_path: Path,
    metrics_path: Path,
    baseline_path: Path,
    certs_dir: Path | None = None,
) -> dict:
    bundle = read_identity_object(bundle_path)
    metrics_text = metrics_path.read_text(encoding="utf-8")
    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    failures: list[str] = []
    modules = set((bundle.get("modules") or {}).keys())
    metric_modules = _metric_modules(metrics_text)

    for module in sorted(metric_modules - modules):
        failures.append(f"module_missing: metrics lists {module}.mm but bundle does not")
    for module in sorted(modules - metric_modules):
        failures.append(f"module_extra: bundle lists {module} but metrics does not")

    summary = bundle.get("summary") or {}
    observed_baseline = _observed_baseline(bundle)
    baseline_values = {
        field: baseline.get(field) for field in BASELINE_FIELDS
    }
    if any(baseline_values[field] is None for field in BASELINE_FIELDS):
        failures.append("baseline_missing: certificate baseline is incomplete")
    else:
        differences = [
            f"{field}: baseline={baseline_values[field]} observed={observed_baseline[field]}"
            for field in BASELINE_FIELDS
            if baseline_values[field] != observed_baseline[field]
        ]
        if differences:
            failures.append("baseline_mismatch: " + "; ".join(differences))
            if observed_baseline["proven_atoms"] > baseline_values["proven_atoms"]:
                failures.append(_baseline_update_message(observed_baseline))

    baseline_trusted = baseline.get("trusted", {})
    if not isinstance(baseline_trusted, dict) or any(
        not isinstance(module, str)
        or not isinstance(names, list)
        or not all(isinstance(name, str) for name in names)
        for module, names in baseline_trusted.items()
    ):
        failures.append("baseline_invalid: trusted must map modules to atom-name lists")
        baseline_trusted = {}
    normalized_trusted = {
        module: normalized_names
        for module, names in baseline_trusted.items()
        if (normalized_names := sorted(set(names)))
    }
    if normalized_trusted != observed_baseline["trusted"]:
        failures.append(
            "baseline_mismatch: trusted: "
            f"baseline={normalized_trusted} "
            f"observed={observed_baseline['trusted']}"
        )
        failures.append(_baseline_update_message(observed_baseline))

    metric_counts = _metric_summary(metrics_text)
    if metric_counts is None:
        failures.append("summary_missing: metrics Summary line is absent or malformed")
    else:
        metric_total, _metric_proven, metric_trusted = metric_counts
        bundle_total = summary.get("total_atoms")
        bundle_trusted = summary.get("trusted_atoms")
        if bundle_total != metric_total:
            failures.append(
                f"atom_count_mismatch: bundle total_atoms={bundle_total}, "
                f"metrics total={metric_total}"
            )
        if bundle_trusted != metric_trusted:
            failures.append(
                f"trusted_count_mismatch: bundle trusted_atoms={bundle_trusted}, "
                f"metrics trusted={metric_trusted}"
            )

    for index, entry in enumerate(bundle.get("lean_provenance") or []):
        if not entry.get("translator_version") or not entry.get("bridge_lemma_hash"):
            failures.append(
                f"stale_translator: lean_provenance[{index}] has empty "
                "translator_version or bridge_lemma_hash"
            )

    artifact_paths = list(bundle.get("artifact_paths") or [])
    if certs_dir is not None:
        for path in artifact_paths:
            artifact = _artifact_file(path, certs_dir)
            if not artifact.is_file():
                failures.append(f"artifact_missing: {path}")
        try:
            generated = build_bundle(certs_dir, "unknown", strict=True)
            failures.extend(_compare_bundle_identity(bundle, generated))
        except (OSError, ValueError, TypeError, AttributeError, ArithmeticError):
            failures.append("artifact_reference_invalid: cannot rebuild bundle from certificates")

    return {
        "ok": not failures,
        "failures": failures,
        "artifact_paths": artifact_paths,
        "baseline": baseline_values,
        "observed": observed_baseline,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--metrics", type=Path, required=True)
    parser.add_argument(
        "--baseline",
        type=Path,
        default=Path(__file__).with_name("std_proof_baseline.json"),
    )
    parser.add_argument("--certs-dir", type=Path)
    parser.add_argument("--json", action="store_true", dest="as_json")
    args = parser.parse_args(argv)
    try:
        result = check_drift(
            args.bundle,
            args.metrics,
            args.baseline,
            args.certs_dir,
        )
    except (OSError, TypeError, ValueError, AttributeError, ArithmeticError) as exc:
        result = {
            "ok": False,
            "failures": [f"input_error: {exc}"],
            "artifact_paths": [],
            "baseline": {},
            "observed": {},
        }
    if args.as_json:
        print(json.dumps(result, indent=2, ensure_ascii=False, default=str))
    elif result["ok"]:
        print("proof bundle drift check passed")
        print("artifact_paths:")
        for path in result["artifact_paths"]:
            print(f"- {path}")
    else:
        print("proof bundle drift check failed:", file=sys.stderr)
        for failure in result["failures"]:
            print(f"- {failure}", file=sys.stderr)
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
