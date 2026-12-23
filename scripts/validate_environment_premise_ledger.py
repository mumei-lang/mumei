"""Validate the ledger and optional scenario references, not premise truth."""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from jsonschema import Draft202012Validator

SCHEMA_PATH = Path(__file__).resolve().parents[1] / "schema" / "environment-premise-ledger.schema.json"


def _unique_object(pairs: list[tuple[str, object]]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key")
        result[key] = value
    return result


def _reject_nonfinite(_value: str) -> None:
    raise ValueError("non-finite JSON constant")


def _load(path: Path) -> object:
    return json.loads(
        path.read_text(encoding="utf-8"),
        object_pairs_hook=_unique_object,
        parse_constant=_reject_nonfinite,
    )


def validate_ledger(ledger: object) -> dict[str, dict]:
    """Index a shape-checked ledger, rejecting repeated IDs even on different rows."""
    error = next(Draft202012Validator(_load(SCHEMA_PATH)).iter_errors(ledger), None)
    if error is not None:
        raise ValueError(f"{error.json_path}: invalid ledger ({error.validator})")
    index = {}
    for i, premise in enumerate(ledger["premises"]):
        if premise["id"] in index:
            raise ValueError(f"$.premises[{i}].id: duplicate premise ID")
        index[premise["id"]] = premise
    return index


def resolve_premise_refs(refs: object, index: dict[str, dict]) -> list[dict]:
    """Resolve references without treating any status as proof or changing it."""
    if not isinstance(refs, list):
        raise ValueError("$.environment_premise_ids: expected a list")
    resolved = []
    seen = set()
    for i, ref in enumerate(refs):
        path = f"$.environment_premise_ids[{i}]"
        if not isinstance(ref, str) or not ref.strip():
            raise ValueError(f"{path}: expected a nonempty premise ID")
        if ref in seen:
            raise ValueError(f"{path}: duplicate premise reference")
        if ref not in index:
            raise ValueError(f"{path}: unknown premise ID")
        seen.add(ref)
        resolved.append(index[ref])
    return resolved


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ledger", type=Path)
    parser.add_argument("--scenario", type=Path, help="scenario JSON containing environment_premise_ids")
    args = parser.parse_args()
    try:
        index = validate_ledger(_load(args.ledger))
        if args.scenario is not None:
            scenario = _load(args.scenario)
            if not isinstance(scenario, dict):
                raise ValueError("scenario must be a JSON object")
            resolve_premise_refs(scenario.get("environment_premise_ids", []), index)
    except (OSError, UnicodeError, json.JSONDecodeError, RecursionError):
        print("Environment premise validation failed: unreadable or malformed JSON", file=sys.stderr)
        return 1
    except ValueError as exc:
        print(f"Environment premise validation failed: {exc}", file=sys.stderr)
        return 1
    print("Environment premise validation passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
