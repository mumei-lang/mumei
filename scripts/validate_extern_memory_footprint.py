"""Validate declarations of extern memory effects, not implementation behavior."""
from __future__ import annotations

import argparse
import json
import sys
from decimal import Decimal, InvalidOperation
from pathlib import Path

from jsonschema import Draft202012Validator, validators

SCHEMA_PATH = Path(__file__).resolve().parents[1] / "schema" / "extern-memory-footprint.schema.json"


def _is_integer(checker, instance: object) -> bool:
    if isinstance(instance, Decimal):
        return instance.is_finite() and instance == instance.to_integral_value()
    return Draft202012Validator.TYPE_CHECKER.is_type(instance, "integer")


FootprintValidator = validators.extend(
    Draft202012Validator,
    type_checker=Draft202012Validator.TYPE_CHECKER.redefine("integer", _is_integer),
)


def _unique_object(pairs: list[tuple[str, object]]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key")
        result[key] = value
    return result


def _reject_nonfinite(_value: str) -> None:
    raise ValueError("non-finite JSON constant")


def _parse_decimal(value: str) -> Decimal:
    # Binary floats can round a fractional count to an integer or a negative count to zero.
    try:
        return Decimal(value)
    except InvalidOperation:
        raise ValueError("JSON number is outside the supported range") from None


def _load(path: Path) -> object:
    return json.loads(
        path.read_text(encoding="utf-8"),
        object_pairs_hook=_unique_object,
        parse_constant=_reject_nonfinite,
        parse_float=_parse_decimal,
    )


def _index_names(rows: list[dict], path: str, label: str) -> dict[str, dict]:
    index = {}
    for i, row in enumerate(rows):
        if row["name"] in index:
            raise ValueError(f"{path}[{i}].name: duplicate {label} name")
        index[row["name"]] = row
    return index


def _check_field(obj: dict, field: str, required: bool, path: str) -> None:
    if required and field not in obj:
        raise ValueError(f"{path}.{field}: required for this kind")
    if not required and field in obj:
        raise ValueError(f"{path}.{field}: not allowed for this kind")


def _resolve_param(name: str, params: dict[str, dict], path: str) -> dict:
    if name not in params:
        raise ValueError(f"{path}: unknown parameter")
    return params[name]


def _validate_parameter(param: dict, params: dict[str, dict], path: str) -> None:
    count = param["count"]
    _check_field(count, "value", count["kind"] == "fixed", f"{path}.count")
    _check_field(count, "param", count["kind"] in {"param", "bounded_by_param"}, f"{path}.count")
    if "param" in count:
        _resolve_param(count["param"], params, f"{path}.count.param")

    partial = param["partial_write"]
    if param["access"] == "read" and partial["kind"] != "none":
        raise ValueError(f"{path}.partial_write: read-only parameter cannot have partial writes")
    out_path = f"{path}.partial_write.out_param"
    _check_field(partial, "out_param", partial["kind"] == "prefix_by_out_param", f"{path}.partial_write")
    if "out_param" in partial:
        out_param = _resolve_param(partial["out_param"], params, out_path)
        if out_param is param:
            raise ValueError(f"{out_path}: must not reference the same buffer")
        if out_param["access"] == "read":
            raise ValueError(f"{out_path}: must not reference a read-only parameter")
        out_count = out_param["count"]
        if out_count["kind"] == "fixed" and out_count.get("value") == 0:
            raise ValueError(f"{out_path}: must not reference a zero-sized parameter")


def _validate_overlap_pairs(pairs: list[dict], params: dict[str, dict], path: str) -> None:
    seen = set()
    for i, pair in enumerate(pairs):
        pair_path = f"{path}[{i}]"
        left = _resolve_param(pair["left"], params, f"{pair_path}.left")
        right = _resolve_param(pair["right"], params, f"{pair_path}.right")
        if left is right:
            raise ValueError(f"{pair_path}: overlap pair must reference two different parameters")
        # Overlap is symmetric, so reversing a pair cannot add a new declaration.
        names = frozenset((pair["left"], pair["right"]))
        if names in seen:
            raise ValueError(f"{pair_path}: duplicate overlap pair")
        seen.add(names)
        if pair["relation"] in {"may_alias", "same_object"} and "disjoint" in (left["overlap"], right["overlap"]):
            raise ValueError(f"{pair_path}.relation: contradicts a disjoint parameter")


def validate_footprint(footprint: object) -> dict[str, dict]:
    """Index a shape-checked document after checking names and references."""
    error = next(FootprintValidator(_load(SCHEMA_PATH)).iter_errors(footprint), None)
    if error is not None:
        raise ValueError(f"{error.json_path}: invalid footprint ({error.validator})")

    functions = footprint["functions"]
    index = _index_names(functions, "$.functions", "function")
    for i, function in enumerate(functions):
        path = f"$.functions[{i}]"
        params = _index_names(function["parameters"], f"{path}.parameters", "parameter")
        for j, param in enumerate(function["parameters"]):
            _validate_parameter(param, params, f"{path}.parameters[{j}]")

        borrow = function["return_borrow"]
        _check_field(borrow, "source_param", borrow["kind"] == "borrows_param", f"{path}.return_borrow")
        if "source_param" in borrow:
            _resolve_param(borrow["source_param"], params, f"{path}.return_borrow.source_param")

        _validate_overlap_pairs(function.get("overlap_pairs", []), params, f"{path}.overlap_pairs")
    return index


def effective_param_footprint(fn_decl: dict | None, param_name: str) -> dict:
    """Summarize a validated declaration; None means the extern is unannotated."""
    params = fn_decl["parameters"] if fn_decl is not None else []
    param = next((param for param in params if param["name"] == param_name), None)
    access = param["access"] if param is not None else "unknown"
    conservative = access == "unknown"
    # Retaining a reference does not rule out reading or writing through it.
    return {
        "access": access,
        "conservative": conservative,
        "is_noop": False,
        "may_read": access != "write",
        "may_write": access != "read",
        "may_retain": access in {"retain", "unknown"},
        "may_alias": conservative or param["overlap"] != "disjoint",
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("footprint", type=Path)
    args = parser.parse_args()
    try:
        validate_footprint(_load(args.footprint))
    except (OSError, UnicodeError, json.JSONDecodeError, RecursionError):
        print("Extern memory footprint validation failed: unreadable or malformed JSON", file=sys.stderr)
        return 1
    except ValueError as exc:
        print(f"Extern memory footprint validation failed: {exc}", file=sys.stderr)
        return 1
    print("Extern memory footprint validation passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
