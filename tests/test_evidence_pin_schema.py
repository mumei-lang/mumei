"""Tests for the semantic/checking-mode evidence pin JSON Schema."""
from __future__ import annotations

import json
from pathlib import Path

import jsonschema
import pytest

SCHEMA_PATH = Path(__file__).resolve().parents[1] / "schema" / "evidence-pin.schema.json"


def _schema() -> dict:
    return json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))


def _valid_pin() -> dict:
    return {
        "schema": "mumei.evidence-pin/v1",
        "defaults": {
            "semantic_model": {
                "integer_encoding": "*",
                "f64_model": "ieee754",
            },
            "additional_checks": {
                "fixed_width_overflow_check": "required",
            },
            "assurance_checks": {
                "vacuity_check": "unconstrained",
            },
        },
        "atoms": {
            "inc_u8": {
                "semantic_model": {
                    "integer_encoding": "int",
                }
            }
        },
    }


def test_schema_is_valid_json_schema() -> None:
    jsonschema.Draft202012Validator.check_schema(_schema())


def test_issue_shape_pin_is_accepted() -> None:
    jsonschema.validate(_valid_pin(), _schema())


@pytest.mark.parametrize(
    ("path", "value"),
    [
        (("defaults", "semantic_model", "integer_encoding"), "stronger"),
        (("defaults", "semantic_model", "f64_model"), "default"),
        (("defaults", "additional_checks", "fixed_width_overflow_check"), True),
        (("defaults", "assurance_checks", "vacuity_check"), "yes"),
    ],
)
def test_invalid_dimension_values_are_rejected(path: tuple[str, ...], value: object) -> None:
    pin = _valid_pin()
    target = pin
    for key in path[:-1]:
        target = target[key]
    target[path[-1]] = value
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(pin, _schema())


def test_execution_envelope_is_not_part_of_v1_pin_schema() -> None:
    pin = _valid_pin()
    pin["defaults"]["execution_envelope"] = {"solver_timeout_ms": 1000}
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(pin, _schema())


def test_unknown_pin_fields_are_rejected() -> None:
    pin = _valid_pin()
    pin["unsupported_extension"] = True
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(pin, _schema())


def test_defaults_are_required_even_when_atom_overrides_exist() -> None:
    pin = _valid_pin()
    del pin["defaults"]
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(pin, _schema())


@pytest.mark.parametrize(
    ("path",),
    [
        (("defaults",),),
        (("defaults", "semantic_model"),),
        (("defaults", "semantic_model", "integer_encoding"),),
        (("defaults", "additional_checks", "fixed_width_overflow_check"),),
    ],
)
def test_null_is_not_an_implicitly_unconstrained_pin_value(path: tuple[str, ...]) -> None:
    pin = _valid_pin()
    if len(path) == 1:
        pin[path[0]] = None
    else:
        target = pin
        for key in path[:-1]:
            target = target[key]
        target[path[-1]] = None
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(pin, _schema())
