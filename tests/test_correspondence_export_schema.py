"""Representation gates only: correspondence exports establish no semantic validation."""
from __future__ import annotations

import hashlib
import json
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests/fixtures/correspondence-export"
MANIFEST_SCHEMA = json.loads(
    (ROOT / "schema/semantic-correspondence-manifest.schema.json").read_text(encoding="utf-8")
)
CONTRACT_SCHEMA = json.loads(
    (ROOT / "schema/external-correspondence-contract.schema.json").read_text(encoding="utf-8")
)
MANIFEST = json.loads((FIXTURES / "correspondence-manifest.json").read_text(encoding="utf-8"))
CONTRACT = json.loads((FIXTURES / "semantic-contract.json").read_text(encoding="utf-8"))
MANIFEST_VALIDATOR = jsonschema.Draft202012Validator(MANIFEST_SCHEMA)
CONTRACT_VALIDATOR = jsonschema.Draft202012Validator(CONTRACT_SCHEMA)


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def test_schemas_are_valid() -> None:
    MANIFEST_VALIDATOR.check_schema(MANIFEST_SCHEMA)
    CONTRACT_VALIDATOR.check_schema(CONTRACT_SCHEMA)


def test_fixture_records_conform_to_closed_shapes() -> None:
    MANIFEST_VALIDATOR.validate(MANIFEST)
    CONTRACT_VALIDATOR.validate(CONTRACT)


def p2_records() -> tuple[dict, dict]:
    manifest = deepcopy(MANIFEST)
    manifest["source_profile"] = "mumei.pure-i64-arithmetic-bitvector/v1"
    contract = deepcopy(CONTRACT)
    contract["profile"] = "mumei.pure-i64-arithmetic-bitvector/v1"
    contract["specification"]["requires"] = "y != 0"
    contract["numeric_semantics"]["arithmetic"] = "wrapping_bitvector_64"
    contract["numeric_semantics"]["division"] = (
        "signed_truncating_bitvector_64_definedness_obligation"
    )
    contract["transformation"]["relation"] = (
        "requires_and_negated_definedness_and_postcondition_after_result_substitution"
    )
    contract["digest_algorithms"]["specification_identity"] = (
        "mumei.pure-i64-arithmetic-specification-identity-json-sha256/v1"
    )
    contract["assumptions"].append("requires_clause_is_a_trusted_caller_precondition")
    return manifest, contract


def test_p2_manifest_and_contract_conform_without_changing_v1_fixture() -> None:
    manifest, contract = p2_records()
    MANIFEST_VALIDATOR.validate(manifest)
    CONTRACT_VALIDATOR.validate(contract)
    MANIFEST_VALIDATOR.validate(MANIFEST)
    CONTRACT_VALIDATOR.validate(CONTRACT)


def test_fixture_manifest_binds_exact_member_bytes() -> None:
    assert MANIFEST["source"]["sha256"] == digest(FIXTURES / "source.mm")
    assert MANIFEST["semantic_contract"]["sha256"] == digest(
        FIXTURES / "semantic-contract.json"
    )
    assert MANIFEST["solver_input"]["sha256"] == digest(FIXTURES / "solver-input.smt2")
    assert CONTRACT["source_sha256"] == digest(FIXTURES / "source.mm")
    assert CONTRACT["transformation"]["output_identity"] == digest(
        FIXTURES / "solver-input.smt2"
    )
    assert CONTRACT["obligation_id"] == MANIFEST["obligation_id"]


@pytest.mark.parametrize(
    ("schema_validator", "record", "field"),
    [
        (MANIFEST_VALIDATOR, MANIFEST, "validation"),
        (MANIFEST_VALIDATOR, MANIFEST, "verdict"),
        (MANIFEST_VALIDATOR, MANIFEST, "path"),
        (CONTRACT_VALIDATOR, CONTRACT, "validation"),
        (CONTRACT_VALIDATOR, CONTRACT, "proof"),
        (CONTRACT_VALIDATOR, CONTRACT, "target_triple"),
    ],
)
def test_unknown_or_authority_fields_are_rejected(
    schema_validator: jsonschema.Draft202012Validator, record: dict, field: str
) -> None:
    changed = deepcopy(record)
    changed[field] = "unexpected"
    assert not schema_validator.is_valid(changed)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("schema_version", "mumei.semantic-correspondence-manifest/v2"),
        ("source.sha256", "A" * 64),
        ("source.sha256", "a" * 63),
        ("source.size_bytes", 0),
        ("source.size_bytes", 65537),
        ("semantic_contract.size_bytes", 1048577),
        ("solver_logic", "ALL"),
        ("canonicalization", "solver-specific-text/v1"),
        ("exporter.configuration_fingerprint", ""),
    ],
)
def test_manifest_security_relevant_fields_are_strict(path: str, value: object) -> None:
    record = deepcopy(MANIFEST)
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[part]
    target[parts[-1]] = value
    assert not MANIFEST_VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("specification.return_type", "u64"),
        ("specification.requires", "x == x"),
        ("numeric_semantics.arithmetic", "wrapping"),
        ("transformation.validation", "validated"),
        ("transformation.output_identity", "A" * 64),
    ],
)
def test_contract_cannot_claim_wider_or_validated_semantics(path: str, value: object) -> None:
    record = deepcopy(CONTRACT)
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[part]
    target[parts[-1]] = value
    assert not CONTRACT_VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("numeric_semantics.arithmetic", "not_in_profile"),
        ("numeric_semantics.division", "not_in_profile"),
        ("transformation.relation", "literal_true_requires_and_negated_postcondition_after_result_substitution"),
        (
            "digest_algorithms.specification_identity",
            "mumei.pure-i64-specification-identity-json-sha256/v1",
        ),
    ],
)
def test_p2_contract_requires_p2_semantic_vocabulary(path: str, value: str) -> None:
    _, record = p2_records()
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[part]
    target[parts[-1]] = value
    assert not CONTRACT_VALIDATOR.is_valid(record)


def test_v1_profile_still_requires_the_v1_contract_shape() -> None:
    _, record = p2_records()
    record["profile"] = "mumei.pure-i64-comparison-bitvector/v1"
    assert not CONTRACT_VALIDATOR.is_valid(record)


def test_documented_identity_digests_are_independently_recomputable() -> None:
    identity = {
        "profile": "mumei.pure-i64-comparison/v1",
        "params": [
            {"name": binder["name"], "type": binder["type"]}
            for binder in CONTRACT["specification"]["binders"]
        ],
        "return_type": CONTRACT["specification"]["return_type"],
        "requires": CONTRACT["specification"]["requires"],
        "ensures": CONTRACT["specification"]["ensures"],
    }
    canonical = json.dumps(
        identity, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")
    assert hashlib.sha256(canonical).hexdigest() == CONTRACT["specification_sha256"]
    canonical_body = "{ if x < 0 { 0 } else { x } }"
    assert (
        hashlib.sha256(canonical_body.encode("utf-8")).hexdigest()
        == CONTRACT["implementation_sha256"]
    )


def test_solver_input_fixture_stays_in_canonical_envelope() -> None:
    lines = (FIXTURES / "solver-input.smt2").read_text(encoding="utf-8").splitlines()
    assert lines[0] == "(set-logic QF_BV)"
    assert lines[-1] == "(check-sat)"
    assert sum(line.startswith("(assert ") for line in lines) == 1
    forbidden = ["push", "pop", "check-sat-assuming", "define-fun", "set-option", "get-", "exit"]
    assert not any(token in line for line in lines for token in forbidden)
