from __future__ import annotations

import json
import subprocess
import sys
from copy import deepcopy
from pathlib import Path

import pytest
from jsonschema import Draft202012Validator

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

from validate_extern_memory_footprint import SCHEMA_PATH, effective_param_footprint, validate_footprint

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = ROOT / "tests" / "fixtures" / "extern-memory-footprint.json"
SCRIPT = ROOT / "scripts" / "validate_extern_memory_footprint.py"


@pytest.fixture
def footprint():
    return json.loads(SAMPLE.read_text(encoding="utf-8"))


@pytest.mark.parametrize(
    ("name", "path", "expected"),
    [
        ("copy_disjoint", ("overlap_pairs", 0, "relation"), "disjoint"),
        ("move_bytes", ("overlap_pairs", 0, "relation"), "may_alias"),
        ("read_into", ("parameters", 0, "partial_write", "kind"), "prefix_by_return"),
        ("fill_with_count", ("parameters", 0, "partial_write", "out_param"), "written"),
        ("register_callback_ctx", ("parameters", 0, "access"), "retain"),
        ("slice_view", ("return_borrow", "source_param"), "source"),
        ("unknown_extern", ("return_borrow", "kind"), "unknown"),
    ],
)
def test_representative_declarations(footprint, name, path, expected):
    Draft202012Validator.check_schema(json.loads(SCHEMA_PATH.read_text(encoding="utf-8")))
    value = validate_footprint(footprint)[name]
    for key in path:
        value = value[key]
    assert value == expected


@pytest.mark.parametrize(
    ("name", "param"),
    [
        (None, "buffer"),
        ("register_callback_ctx", "callback"),
        ("unknown_extern", "opaque"),
    ],
)
def test_unannotated_and_unknown_are_conservative(footprint, name, param):
    fn = validate_footprint(footprint).get(name)
    assert effective_param_footprint(fn, param) == {
        "access": "unknown",
        "conservative": True,
        "is_noop": False,
        "may_read": True,
        "may_write": True,
        "may_retain": True,
        "may_alias": True,
    }


@pytest.mark.parametrize(
    ("access", "read", "write", "retain"),
    [
        ("read", True, False, False),
        ("write", False, True, False),
        ("update", True, True, False),
        ("retain", True, True, True),
    ],
)
def test_explicit_access_modes(footprint, access, read, write, retain):
    footprint["functions"][0]["parameters"][0]["access"] = access
    fn = validate_footprint(footprint)["copy_disjoint"]
    assert effective_param_footprint(fn, "dst") == {
        "access": access,
        "conservative": False,
        "is_noop": False,
        "may_read": read,
        "may_write": write,
        "may_retain": retain,
        "may_alias": False,
    }


def test_explicit_unknown_overrides_disjoint_in_summary(footprint):
    footprint["functions"][0]["parameters"][0]["access"] = "unknown"
    fn = validate_footprint(footprint)["copy_disjoint"]
    assert effective_param_footprint(fn, "dst")["may_alias"] is True


def test_empty_declaration_arrays(footprint):
    fn = footprint["functions"][6]
    fn["parameters"] = []
    fn["overlap_pairs"] = []
    assert effective_param_footprint(validate_footprint(footprint)["unknown_extern"], "opaque")["is_noop"] is False
    footprint["functions"] = []
    assert validate_footprint(footprint) == {}


def test_alternative_valid_forms(footprint):
    copy, move, _, fill, _, view, _ = footprint["functions"]
    copy["parameters"][1]["count"] = {"kind": "null_terminated"}
    copy["return_borrow"] = {"kind": "owned"}
    move["overlap_pairs"][0]["relation"] = "same_object"
    move["parameters"][0]["partial_write"] = {"kind": "arbitrary"}
    fill["parameters"][0]["count"]["value"] = 0
    fill["parameters"][1]["access"] = "update"
    view["return_borrow"] = {"kind": "static"}
    validate_footprint(footprint)


@pytest.mark.parametrize(
    ("path", "keys"),
    [
        ((), ("schema_version", "unannotated_policy", "functions")),
        (("functions", 0), ("name", "parameters", "return_borrow")),
        (("functions", 0, "parameters", 0), ("name", "access", "count", "nullability", "overlap", "partial_write")),
        (("functions", 0, "parameters", 0, "count"), ("kind",)),
        (("functions", 0, "parameters", 0, "partial_write"), ("kind",)),
        (("functions", 0, "return_borrow"), ("kind",)),
        (("functions", 0, "overlap_pairs", 0), ("left", "right", "relation")),
    ],
)
def test_missing_required_fields(footprint, path, keys):
    for key in keys:
        invalid = deepcopy(footprint)
        obj = invalid
        for part in path:
            obj = obj[part]
        del obj[key]
        with pytest.raises(ValueError, match=r"invalid footprint \(required\)"):
            validate_footprint(invalid)


@pytest.mark.parametrize(
    ("field", "value", "rule"),
    [
        ("name", " \t", "pattern"),
        ("access", "noop", "enum"),
        ("count", {"kind": "fixed", "value": -1}, "minimum"),
        ("count", {"kind": "fixed", "value": 1.5}, "type"),
        ("count", {"kind": "fixed", "value": True}, "type"),
        ("count", {"kind": "unknown", "unit": "words"}, "enum"),
        ("count", {"kind": "range"}, "enum"),
        ("nullability", "maybe", "enum"),
        ("overlap", "none", "enum"),
        ("partial_write", {"kind": "total"}, "enum"),
        ("unexpected", "value", "additionalProperties"),
    ],
)
def test_invalid_parameter_shape(footprint, field, value, rule):
    footprint["functions"][0]["parameters"][0][field] = value
    with pytest.raises(ValueError, match=rf"invalid footprint \({rule}\)"):
        validate_footprint(footprint)


@pytest.mark.parametrize(
    ("field", "value"),
    [("schema_version", "mumei.extern-memory-footprint/v0"), ("unannotated_policy", "noop")],
)
def test_required_constants(footprint, field, value):
    footprint[field] = value
    with pytest.raises(ValueError, match=rf"\$\.{field}: invalid footprint \(const\)"):
        validate_footprint(footprint)


@pytest.mark.parametrize("scope", ["function", "parameter"])
def test_duplicate_names_with_different_contents(footprint, scope):
    if scope == "function":
        footprint["functions"][1]["name"] = footprint["functions"][0]["name"]
    else:
        params = footprint["functions"][0]["parameters"]
        params[1]["name"] = params[0]["name"]
    with pytest.raises(ValueError, match=f"duplicate {scope} name"):
        validate_footprint(footprint)


@pytest.mark.parametrize(
    ("count", "message"),
    [
        ({"kind": "fixed"}, "value: required"),
        ({"kind": "param", "value": 0}, "value: not allowed"),
        ({"kind": "unknown", "value": 0}, "value: not allowed"),
        ({"kind": "param"}, "param: required"),
        ({"kind": "bounded_by_param"}, "param: required"),
        ({"kind": "fixed", "value": 0, "param": "length"}, "param: not allowed"),
        ({"kind": "null_terminated", "param": "length"}, "param: not allowed"),
        ({"kind": "param", "param": "Length"}, "param: unknown parameter"),
        ({"kind": "bounded_by_param", "param": "capacity"}, "param: unknown parameter"),
    ],
)
def test_count_combinations(footprint, count, message):
    footprint["functions"][0]["parameters"][0]["count"] = count
    with pytest.raises(ValueError, match=rf"\.count\.{message}"):
        validate_footprint(footprint)


@pytest.mark.parametrize("kind", ["prefix_by_return", "prefix_by_out_param", "arbitrary", "unknown"])
def test_read_only_cannot_have_partial_writes(footprint, kind):
    partial = {"kind": kind}
    if kind == "prefix_by_out_param":
        partial["out_param"] = "dst"
    footprint["functions"][0]["parameters"][1]["partial_write"] = partial
    with pytest.raises(ValueError, match="read-only parameter cannot have partial writes"):
        validate_footprint(footprint)


@pytest.mark.parametrize(
    ("partial", "out_access", "message"),
    [
        ({"kind": "prefix_by_out_param"}, "write", "required"),
        ({"kind": "prefix_by_return", "out_param": "written"}, "write", "not allowed"),
        ({"kind": "prefix_by_out_param", "out_param": "capacity"}, "write", "unknown parameter"),
        ({"kind": "prefix_by_out_param", "out_param": "buffer"}, "write", "same buffer"),
        ({"kind": "prefix_by_out_param", "out_param": "written"}, "read", "read-only parameter"),
    ],
)
def test_out_param_combinations(footprint, partial, out_access, message):
    buffer, written = footprint["functions"][3]["parameters"]
    buffer["partial_write"] = partial
    written["access"] = out_access
    with pytest.raises(ValueError, match=rf"\.partial_write\.out_param: .*{message}"):
        validate_footprint(footprint)


def test_out_param_cannot_have_zero_fixed_count(footprint):
    footprint["functions"][3]["parameters"][1]["count"]["value"] = 0
    with pytest.raises(ValueError, match=r"\.partial_write\.out_param: .*zero-sized parameter"):
        validate_footprint(footprint)


@pytest.mark.parametrize(
    ("borrow", "message"),
    [
        ({"kind": "borrows_param"}, "required"),
        ({"kind": "borrows_param", "source_param": "src"}, "unknown parameter"),
        ({"kind": "owned", "source_param": "source"}, "not allowed"),
        ({"kind": "none", "source_param": "source"}, "not allowed"),
        ({"kind": "unknown", "source_param": "source"}, "not allowed"),
    ],
)
def test_return_borrow_combinations(footprint, borrow, message):
    footprint["functions"][5]["return_borrow"] = borrow
    with pytest.raises(ValueError, match=rf"\.return_borrow\.source_param: {message}"):
        validate_footprint(footprint)


@pytest.mark.parametrize(
    ("left", "right", "relation", "message"),
    [
        ("other", "src", "disjoint", "left: unknown parameter"),
        ("dst", "other", "disjoint", "right: unknown parameter"),
        ("dst", "dst", "disjoint", "two different parameters"),
        ("dst", "src", "may_alias", "contradicts a disjoint parameter"),
        ("length", "src", "same_object", "contradicts a disjoint parameter"),
    ],
)
def test_overlap_pair_combinations(footprint, left, right, relation, message):
    footprint["functions"][0]["overlap_pairs"] = [{"left": left, "right": right, "relation": relation}]
    with pytest.raises(ValueError, match=message):
        validate_footprint(footprint)


@pytest.mark.parametrize(("left", "right"), [("dst", "src"), ("src", "dst")])
def test_duplicate_unordered_overlap_pair(footprint, left, right):
    footprint["functions"][1]["overlap_pairs"].append({"left": left, "right": right, "relation": "unknown"})
    with pytest.raises(ValueError, match="duplicate overlap pair"):
        validate_footprint(footprint)


@pytest.mark.parametrize(
    ("number", "exit_code", "message"),
    [
        ("0.99999999999999999", 1, "invalid footprint (type)"),
        ("-1e-9999", 1, "invalid footprint (type)"),
        ("-1e9999", 1, "invalid footprint (minimum)"),
        ("1.00000000000000000", 0, "validation passed"),
        ("1e9999", 0, "validation passed"),
    ],
)
def test_cli_preserves_exact_counts(footprint, tmp_path, number, exit_code, message):
    footprint["functions"][3]["parameters"][0]["count"]["value"] = "exact_count"
    path = tmp_path / "footprint.json"
    path.write_text(json.dumps(footprint).replace('"exact_count"', number), encoding="utf-8")
    result = subprocess.run([sys.executable, str(SCRIPT), str(path)], capture_output=True, text=True, check=False)
    assert result.returncode == exit_code
    assert message in (result.stderr if exit_code else result.stdout)


@pytest.mark.parametrize(
    ("raw", "message"),
    [
        ('{"functions": [], "functions": []}', "duplicate JSON object key"),
        ('{"functions": [{"name": "a", "name": "b"}]}', "duplicate JSON object key"),
        ('{"value": NaN}', "non-finite JSON constant"),
        ('{"value": Infinity}', "non-finite JSON constant"),
        ('{"value": -Infinity}', "non-finite JSON constant"),
        ("{", "unreadable or malformed JSON"),
        (None, "unreadable or malformed JSON"),
        ("[]", "invalid footprint"),
        (
            '{"schema_version": "mumei.extern-memory-footprint/v1", "unannotated_policy": "conservative", '
            '"functions": [{"name": "view", "parameters": [], "return_borrow": {"kind": "borrows_param"}}]}',
            "source_param: required",
        ),
    ],
)
def test_cli_rejects_invalid_documents(tmp_path, raw, message):
    path = tmp_path / "footprint.json"
    if raw is not None:
        path.write_text(raw, encoding="utf-8")
    result = subprocess.run([sys.executable, str(SCRIPT), str(path)], capture_output=True, text=True, check=False)
    assert result.returncode == 1
    assert result.stdout == ""
    assert message in result.stderr


def test_cli_accepts_sample(tmp_path):
    result = subprocess.run(
        [sys.executable, str(SCRIPT), str(SAMPLE)], cwd=tmp_path, capture_output=True, text=True, check=False
    )
    assert result.returncode == 0
    assert result.stderr == ""
    assert "validation passed" in result.stdout
