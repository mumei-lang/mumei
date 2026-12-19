"""Representation gates for the transformation-edge projection vocabulary.

These fixtures test vocabulary shape only; they establish no transformation
truth, machine-code correctness, producer authenticity or proof acceptance.
"""
from __future__ import annotations

import json
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = json.loads(
    (ROOT / "schema/transformation-edge.schema.json").read_text(encoding="utf-8")
)
FIXTURE_DIR = ROOT / "tests/fixtures/transformation-edge"
FIXTURES = {
    path.stem: json.loads(path.read_text(encoding="utf-8"))
    for path in sorted(FIXTURE_DIR.glob("*.json"))
}
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA)
BOUNDARY = SCHEMA["properties"]["boundary"]["const"]


def edge(name: str = "object_acceptance_edge") -> dict:
    return deepcopy(FIXTURES[name])


def change(record: dict, path: str, value: object) -> dict:
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[part]
    target[parts[-1]] = value
    return record


def test_schema_is_valid_and_all_projected_surface_fixtures_conform() -> None:
    VALIDATOR.check_schema(SCHEMA)
    assert set(FIXTURES) == {
        "object_acceptance_edge",
        "semantic_contract_edge",
        "chain_coverage_unsupported_edge",
        "source_hir_correspondence_edge",
    }
    for fixture in FIXTURES.values():
        VALIDATOR.validate(fixture)


def test_projected_surfaces_cover_at_least_two_required_evidence_surfaces() -> None:
    surfaces = {fixture["projection"]["surface"] for fixture in FIXTURES.values()}
    assert {
        "native_object_acceptance",
        "semantic_contract_sidecar",
        "chain_coverage_matrix",
    } <= surfaces


def test_chain_outside_profile_is_unsupported_not_checked() -> None:
    fixture = edge("chain_coverage_unsupported_edge")
    assert fixture["status"] == "unsupported"
    assert fixture["projection"]["legacy"]["status"] == "not_applicable"
    assert any("outside_profile" in item for item in fixture["excluded_behavior"])


@pytest.mark.parametrize("field", SCHEMA["required"])
def test_required_information_cannot_disappear(field: str) -> None:
    record = edge()
    del record[field]
    assert not VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("schema_version", "mumei.transformation-edge/v2"),
        ("relation_kind", "equivalent_enough"),
        ("status", "verified"),
        ("status", "validated"),
        ("from.sha256", "A" * 64),
        ("to.sha256", "a" * 63),
        ("bounded_profile", ""),
        ("input_domain", ""),
        ("evidence", {"kind": "llvm_tv", "sha256": "A" * 64, "entry": "main"}),
        ("evidence", {"kind": "", "sha256": "a" * 64, "entry": "main"}),
        ("evidence", {"kind": "llvm_tv", "sha256": "a" * 64}),
        ("excluded_behavior", ["same", "same"]),
        ("assumptions", [""]),
        ("backend.toolchain", ""),
        ("backend.compiler_version", ""),
        ("consumer_recheck.procedure", ""),
        ("consumer_recheck.reason", ""),
        ("projection.surface", "native_bundle"),
        ("projection.surface_schema_version", ""),
        ("projection.legacy.relation", ""),
        ("boundary", "all machine code was verified"),
    ],
)
def test_invalid_fields_are_rejected(path: str, value: object) -> None:
    assert not VALIDATOR.is_valid(change(edge(), path, value))


def test_unknown_top_level_or_nested_fields_fail_closed() -> None:
    for path in ["all_machine_code_verified", "verification_verdict", "producer_is_trusted"]:
        record = edge()
        record[path] = True
        assert not VALIDATOR.is_valid(record)
    record = edge()
    record["projection"]["legacy"]["verdict"] = "verified"
    assert not VALIDATOR.is_valid(record)


def test_evidence_reference_can_be_present_without_changing_edge_status() -> None:
    record = edge()
    record["evidence"] = {"kind": "llvm_tv", "sha256": "a" * 64, "entry": "main"}
    VALIDATOR.validate(record)
    assert record["status"] == "checked"


def test_unsupported_and_inconsistent_statuses_need_explicit_causes() -> None:
    record = edge("chain_coverage_unsupported_edge")
    record["excluded_behavior"] = []
    record["projection"]["legacy"] = {"reason": "ordinary absence of evidence"}
    assert not VALIDATOR.is_valid(record)

    record = edge()
    record["status"] = "inconsistent"
    record["projection"]["legacy"] = {"reason": "ordinary absence of evidence"}
    assert not VALIDATOR.is_valid(record)
    record["projection"]["legacy"]["reason"] = "inconsistent descriptor outcomes"
    VALIDATOR.validate(record)


def test_consumer_recheck_procedure_must_match_availability() -> None:
    record = edge()
    record["consumer_recheck"]["state"] = "unavailable"
    assert not VALIDATOR.is_valid(record)
    record = edge()
    record["consumer_recheck"]["procedure"] = None
    assert not VALIDATOR.is_valid(record)


def test_legacy_vocabulary_must_not_be_empty() -> None:
    record = edge()
    record["projection"]["legacy"] = {}
    assert not VALIDATOR.is_valid(record)


def test_boundary_text_is_schema_pinned_and_limits_machine_code_claims() -> None:
    for fixture in FIXTURES.values():
        assert fixture["boundary"] == BOUNDARY
        assert "validating all machine code" in fixture["boundary"]
        assert "establishing semantic equivalence" in fixture["boundary"]
        assert fixture["status"] != "verified"
