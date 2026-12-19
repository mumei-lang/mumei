"""Representation gates for bounded source→HIR correspondence evidence.

These tests validate evidence shape and honesty boundaries only; they do not
establish semantic equivalence or solver correctness.
"""
from __future__ import annotations

import json
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest
import referencing.jsonschema
from referencing import Registry, Resource

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = json.loads(
    (ROOT / "schema/source-hir-correspondence.schema.json").read_text(encoding="utf-8")
)
EDGE_SCHEMA = json.loads(
    (ROOT / "schema/transformation-edge.schema.json").read_text(encoding="utf-8")
)
FIXTURE = json.loads(
    (ROOT / "tests/fixtures/source-hir-correspondence/pure_scalar_report.json").read_text(
        encoding="utf-8"
    )
)
EDGE_RESOURCE = Resource.from_contents(
    EDGE_SCHEMA, default_specification=referencing.jsonschema.DRAFT202012
)
REGISTRY = Registry().with_resource(EDGE_SCHEMA["$id"], EDGE_RESOURCE)
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA, registry=REGISTRY)
EDGE_VALIDATOR = jsonschema.Draft202012Validator(EDGE_SCHEMA)


def report() -> dict:
    return deepcopy(FIXTURE)


def test_schema_is_valid_and_pure_scalar_fixture_conforms() -> None:
    VALIDATOR.check_schema(SCHEMA)
    VALIDATOR.validate(FIXTURE)
    EDGE_VALIDATOR.validate(FIXTURE["atoms"][0]["transformation_edge"])


def test_fixture_is_checked_inside_bounded_profile_without_overclaiming() -> None:
    atom = FIXTURE["atoms"][0]
    assert FIXTURE["schema_version"] == "mumei.source-hir-correspondence/v1"
    assert FIXTURE["profile"]["name"] == "mumei.source-hir-pure-scalar/v1"
    assert atom["status"] == "checked"
    assert atom["transformation_edge"]["status"] == "checked"
    assert atom["transformation_edge"]["projection"]["surface"] == "source_hir_correspondence"
    assert "not semantic equivalence" in FIXTURE["boundary"]
    assert atom["identity"]["canonical_contract_hash_scope"].endswith("not_semantic_equivalence")
    assert atom["identity"]["hir_fingerprint_scope"].endswith("not_semantic_equivalence")


@pytest.mark.parametrize("field", SCHEMA["required"])
def test_required_report_information_cannot_disappear(field: str) -> None:
    record = report()
    del record[field]
    assert not VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("schema_version", "mumei.source-hir-correspondence/v2"),
        ("profile.name", "mumei.universal-ir/v1"),
        ("profile.input_domain", "all Mumei fragments"),
        ("profile.excluded_behavior", []),
        ("atoms.0.status", "verified"),
        ("atoms.0.admission.status", "assumed"),
        ("atoms.0.identity.canonical_contract_hash", "A" * 64),
        ("atoms.0.identity.hir_fingerprint", "a" * 63),
        ("atoms.0.identity.hir_fingerprint_scope", "semantic_equivalence_hash"),
        ("atoms.0.checks.0.status", "verified"),
        ("atoms.0.checks.0.name", "solver_verdict"),
        ("atoms.0.transformation_edge.relation_kind", "equivalence"),
        ("atoms.0.transformation_edge.bounded_profile", "mumei.universal-ir/v1"),
        ("atoms.0.transformation_edge.input_domain", "all Mumei fragments"),
        ("atoms.0.transformation_edge.from.node", "hir"),
        ("atoms.0.transformation_edge.from.sha256", None),
        ("atoms.0.transformation_edge.to.node", "source_atom"),
        ("atoms.0.transformation_edge.to.sha256", None),
        ("atoms.0.transformation_edge.backend.toolchain", "external-verifier"),
        ("atoms.0.transformation_edge.consumer_recheck.state", "unavailable"),
        ("atoms.0.transformation_edge.projection.surface", "semantic_contract_sidecar"),
        (
            "atoms.0.transformation_edge.projection.surface_schema_version",
            "mumei.semantic-contract/v1",
        ),
    ],
)
def test_invalid_fields_are_rejected(path: str, value: object) -> None:
    record = report()
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[int(part)] if part.isdigit() else target[part]
    target[parts[-1]] = value
    assert not VALIDATOR.is_valid(record)


def test_unknown_overclaim_fields_fail_closed() -> None:
    for field in ["semantic_equivalence", "solver_verdict", "proof_acceptance"]:
        record = report()
        record[field] = True
        assert not VALIDATOR.is_valid(record)
    record = report()
    record["atoms"][0]["semantic_equivalence"] = True
    assert not VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("outer_status", "edge_status"),
    [
        ("checked", "unchecked"),
        ("unchecked", "checked"),
        ("unsupported", "checked"),
        ("inconsistent", "checked"),
    ],
)
def test_atom_and_edge_statuses_cannot_disagree(outer_status: str, edge_status: str) -> None:
    record = report()
    record["atoms"][0]["status"] = outer_status
    record["atoms"][0]["transformation_edge"]["status"] = edge_status
    assert not VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("admission_status", "outer_status"),
    [
        ("outside_profile", "checked"),
        ("in_profile", "unsupported"),
    ],
)
def test_admission_and_result_statuses_cannot_disagree(
    admission_status: str, outer_status: str
) -> None:
    record = report()
    record["atoms"][0]["admission"]["status"] = admission_status
    record["atoms"][0]["status"] = outer_status
    assert not VALIDATOR.is_valid(record)


def test_in_profile_atom_cannot_be_checked_with_missing_comparisons() -> None:
    record = report()
    record["atoms"][0]["checks"].pop()
    assert not VALIDATOR.is_valid(record)


def test_hash_identity_fields_are_bound_but_not_verdicts() -> None:
    atom = FIXTURE["atoms"][0]
    edge = atom["transformation_edge"]
    assert edge["from"]["sha256"] == atom["identity"]["atom_content_hash"]
    assert edge["to"]["sha256"] == atom["identity"]["hir_fingerprint"]
    assert edge["from"]["identity"] is None
    assert edge["consumer_recheck"]["state"] == "available"
    procedure = edge["consumer_recheck"]["procedure"]
    assert "inspect-source-hir" in procedure
    for compared in [
        "atom content hash",
        "canonical contract hash",
        "HIR fingerprint",
        "transformation-edge status",
    ]:
        assert compared in procedure


def test_docs_pin_hash_non_equivalence_and_fail_closed_statuses() -> None:
    docs = (ROOT / "docs/SOURCE_HIR_CORRESPONDENCE.md").read_text(encoding="utf-8")
    assert "not a semantic-equivalence hash" in docs
    assert "equal hashes do not prove behavioral equivalence" in docs
    assert "`unchecked` is distinct from `unsupported`" in docs
    assert "mumei inspect-source-hir input.mm --format json" in docs
    flattened_docs = " ".join(docs.split())
    assert "correlated compiler bugs are outside its assurance" in flattened_docs
    assert "does not prove alpha-equivalence" in flattened_docs
    assert "does not implement" in docs
