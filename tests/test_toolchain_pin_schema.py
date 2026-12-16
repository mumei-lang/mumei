import json
from pathlib import Path

import jsonschema
import pytest


SCHEMA = json.loads(
    (Path(__file__).resolve().parents[1] / "schema/toolchain-pin.schema.json")
    .read_text(encoding="utf-8")
)
HEADER = {"schema": "mumei.toolchain-pin/v1"}
PINS = {
    "mumei_version": "0.7.5",
    "z3_version": "4.14.1",
    "verifier_policy_version": 73,
    "core_git_commit": "a" * 40,
    "core_build_profile": "release",
    "core_target_triple": "x86_64-unknown-linux-gnu",
    "std_tree_digest": "b" * 64,
}


def test_toolchain_pin_schema_accepts_all_fields():
    jsonschema.Draft202012Validator.check_schema(SCHEMA)
    jsonschema.validate(HEADER | PINS, SCHEMA)


@pytest.mark.parametrize("field", PINS)
def test_toolchain_pin_schema_accepts_each_field_as_sole_pin(field):
    jsonschema.validate(HEADER | {field: PINS[field]}, SCHEMA)


@pytest.mark.parametrize(
    "field", ["mumei_version", "z3_version", "core_build_profile", "core_target_triple"]
)
def test_toolchain_pin_schema_rejects_ascii_and_unicode_whitespace_only(field):
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(HEADER | {field: " \t\n\u0085\u202f"}, SCHEMA)


@pytest.mark.parametrize(
    "document",
    [
        {},
        HEADER,
        PINS,
        [HEADER["schema"], *PINS.values()],
        {"schema": {HEADER["schema"]: None}, "verifier_policy_version": 70},
        HEADER | PINS | {"schema": "mumei.toolchain-pin/v2"},
        HEADER | PINS | {"unknown": "FAKE_PRIVATE_DATA"},
        HEADER | {"mumei_version": None},
        HEADER | {"z3_version": ""},
        HEADER | {"verifier_policy_version": -1},
        HEADER | {"verifier_policy_version": 2**32},
        HEADER | {"verifier_policy_version": "73"},
        HEADER | {"core_git_commit": "a" * 40 + "\n"},
        HEADER | {"std_tree_digest": "B" * 64},
    ],
)
def test_toolchain_pin_schema_rejects_invalid_document(document):
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(document, SCHEMA)
