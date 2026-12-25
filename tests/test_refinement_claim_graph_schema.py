"""Shape and boundary checks for the read-only refinement claim graph."""
from __future__ import annotations

from copy import deepcopy
import json
from pathlib import Path

import jsonschema
import referencing.jsonschema
from referencing import Registry, Resource

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = json.loads(
    (ROOT / "schema/refinement-claim-graph.schema.json").read_text(encoding="utf-8")
)
EDGE_SCHEMA = json.loads(
    (ROOT / "schema/transformation-edge.schema.json").read_text(encoding="utf-8")
)
FIXTURE = json.loads(
    (ROOT / "tests/fixtures/refinement-claim-graph/scalar_report.json").read_text(
        encoding="utf-8"
    )
)
EDGE_RESOURCE = Resource.from_contents(
    EDGE_SCHEMA, default_specification=referencing.jsonschema.DRAFT202012
)
REGISTRY = Registry().with_resource(EDGE_SCHEMA["$id"], EDGE_RESOURCE)
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA, registry=REGISTRY)


def report() -> dict:
    return deepcopy(FIXTURE)


def test_schema_and_scalar_report_fixture_conform() -> None:
    fixture = report()
    VALIDATOR.check_schema(SCHEMA)
    VALIDATOR.validate(fixture)


def test_schema_accepts_v1_core_semantics_without_definedness_obligations() -> None:
    fixture = report()
    semantics = fixture["atoms"][0]["core_semantics"]
    semantics["version"] = "mumei.core-source-semantics/v1"
    semantics.pop("definedness_obligations")
    VALIDATOR.validate(fixture)


def test_schema_accepts_v2_definedness_obligations() -> None:
    fixture = report()
    fixture["atoms"][0]["core_semantics"]["definedness_obligations"] = [
        "divisor_nonzero",
        "i64_arithmetic_no_overflow",
        "signed_division_no_overflow",
    ]
    VALIDATOR.validate(fixture)


def test_schema_rejects_unknown_definedness_obligation() -> None:
    fixture = report()
    fixture["atoms"][0]["core_semantics"]["definedness_obligations"] = [
        "unknown_obligation"
    ]
    assert not VALIDATOR.is_valid(fixture)


def test_schema_rejects_unknown_status_relation_and_extra_fields() -> None:
    fixture = report()
    fixture["atoms"][0]["edges"][0]["status"] = "verified"
    assert not VALIDATOR.is_valid(fixture)

    fixture = report()
    fixture["atoms"][0]["edges"][0]["relation_kind"] = "compiler_correct"
    assert not VALIDATOR.is_valid(fixture)

    fixture = report()
    fixture["atoms"][0]["semantic_equivalence"] = True
    assert not VALIDATOR.is_valid(fixture)


def test_schema_requires_fixed_edge_order_and_count() -> None:
    fixture = report()
    fixture["atoms"][0]["edges"].reverse()
    assert not VALIDATOR.is_valid(fixture)

    fixture = report()
    fixture["atoms"][0]["edges"].pop()
    assert not VALIDATOR.is_valid(fixture)


def test_required_report_fields_cannot_disappear() -> None:
    fixture = report()
    for field in SCHEMA["required"]:
        invalid = deepcopy(fixture)
        del invalid[field]
        assert not VALIDATOR.is_valid(invalid)
