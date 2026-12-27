"""The candidate diagnostic is a closed report that cannot express a promotion."""
from __future__ import annotations

import hashlib
import json
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests/fixtures"
SCHEMA = json.loads(
    (ROOT / "schema/external-proof-candidate-diagnostic.schema.json").read_text(encoding="utf-8")
)
DIAGNOSTIC = json.loads(
    (FIXTURES / "external_proof_candidate_diagnostic.json").read_text(encoding="utf-8")
)
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA)


def edited(path: str, value: object) -> dict:
    record = deepcopy(DIAGNOSTIC)
    target = record
    *parents, last = path.split(".")
    for part in parents:
        target = target[part]
    target[last] = value
    return record


def test_schema_and_fixture_are_valid() -> None:
    VALIDATOR.check_schema(SCHEMA)
    VALIDATOR.validate(DIAGNOSTIC)
    assert DIAGNOSTIC["outcome"] == "identity_matched"


def test_fixture_digests_name_the_candidate_bytes() -> None:
    bundle = FIXTURES / "correspondence-export"
    for key, member in {
        "manifest_sha256": "correspondence-manifest.json",
        "source_sha256": "source.mm",
        "semantic_contract_sha256": "semantic-contract.json",
        "solver_input_sha256": "solver-input.smt2",
    }.items():
        digest = hashlib.sha256((bundle / member).read_bytes()).hexdigest()
        assert DIAGNOSTIC["candidate"][key] == digest


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("schema_version", "mumei.external-proof-candidate-diagnostic/v2"),
        ("outcome", "accepted"),
        ("outcome", "verified"),
        ("outcome", "not_matched"),
        ("outcome", "current_source_unsupported"),
        ("promotion", "eligible"),
        ("coverage.current_obligation", None),
        ("coverage.current_obligation.closure", "established"),
        ("coverage.obligations_not_covered", []),
        ("promotion_requirements_not_established", []),
        ("checks.solver_input_bytes", "mismatched"),
        ("checks.solver_input_bytes", "not_evaluated"),
        ("candidate.source_sha256", "A" * 64),
        *(
            (f"authority_effect.{key}", "changed")
            for key in DIAGNOSTIC["authority_effect"]
        ),
    ],
)
def test_promotion_or_inconsistent_outcome_is_not_representable(path: str, value: object) -> None:
    assert not VALIDATOR.is_valid(edited(path, value))


@pytest.mark.parametrize(
    "path",
    [
        "z3_check_result",
        "acceptance_path",
        "all_verified",
        "candidate.path",
        "checks.proof_artifact",
        "coverage.closed_obligations",
        "coverage.current_obligation.permit",
        "authority_effect.grade",
    ],
)
def test_unknown_fields_are_rejected(path: str) -> None:
    assert not VALIDATOR.is_valid(edited(path, "matched"))


def test_other_outcomes_have_consistent_shapes() -> None:
    record = edited("outcome", "not_matched")
    record["checks"]["implementation_identity"] = "mismatched"
    VALIDATOR.validate(record)

    record = edited("outcome", "current_source_unsupported")
    record["coverage"]["current_obligation"] = None
    record["checks"]["source_bytes"] = "not_evaluated"
    VALIDATOR.validate(record)
