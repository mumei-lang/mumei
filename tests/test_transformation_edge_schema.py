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
        "chain_coverage_available_edge",
        "source_hir_correspondence_edge",
        "finite_execution_edge",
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


@pytest.mark.parametrize("outcome", ["trap", "kill", "exhaustion", "panic", "abort", "no_response"])
def test_failure_mapping_lists_every_outcome_without_mapping_any_to_success(outcome: str) -> None:
    record = edge("finite_execution_edge")
    disposition = record["failure_mapping"]["outcomes"][outcome]
    disposition["classification"] = "success"
    assert not VALIDATOR.is_valid(record)
    del record["failure_mapping"]["outcomes"][outcome]
    assert not VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("failure_mapping", None),
        ("relation_kind", "equivalence"),
        ("bounded_profile", None),
        ("input_domain", None),
        ("bounded_profile", " "),
        ("input_domain", " "),
        ("failure_mapping.success_witness", None),
        ("failure_mapping.success_witness.sha256", "A" * 64),
        ("failure_mapping.environment_premise_ids", ["duplicate", "duplicate"]),
        ("failure_mapping.environment_premise_ids", [" "]),
        ("failure_mapping.outcomes.trap.reason", "\t"),
        ("failure_mapping.event_occurrences", [{"event": "request"}]),
    ],
)
def test_finite_execution_mapping_rejects_incomplete_or_overclaimed_records(path, value) -> None:
    assert not VALIDATOR.is_valid(change(edge("finite_execution_edge"), path, value))


def test_event_occurrence_without_a_success_witness_can_only_remain_unchecked() -> None:
    record = change(edge("finite_execution_edge"), "failure_mapping.success_witness", None)
    assert not VALIDATOR.is_valid(record)
    record["status"] = "unchecked"
    VALIDATOR.validate(record)
    del record["failure_mapping"]
    assert not VALIDATOR.is_valid(record)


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


def test_chain_available_recheck_linkage_is_schema_versioned_and_bounded() -> None:
    fixture = edge("chain_coverage_available_edge")
    VALIDATOR.validate(fixture)
    recheck = fixture["consumer_recheck"]
    linkage = recheck["linkage"]
    assert recheck["state"] == "available"
    assert linkage["schema_version"] == "mumei.chain-cell-recheck-linkage/v1"
    assert linkage["procedure_kind"] == "native_consumer_evidence_replay"
    assert linkage["pinned_evidence"] == fixture["evidence"]
    assert recheck["procedure"] == (
        "mumei.chain-cell-recheck-linkage/v1: verify sha256(<pinned evidence artifact>) "
        f"equals {linkage['pinned_evidence']['sha256']}; run `{linkage['command']}`; "
        f"{linkage['comparison']}"
    )
    assert "matrix-wide" not in recheck["procedure"]
    assert "not proof" in recheck["procedure"]


def test_chain_available_recheck_requires_linkage_and_unavailable_cannot_carry_one() -> None:
    record = edge("chain_coverage_available_edge")
    del record["consumer_recheck"]["linkage"]
    assert not VALIDATOR.is_valid(record)

    record = edge("chain_coverage_available_edge")
    record["consumer_recheck"]["linkage"] = None
    assert not VALIDATOR.is_valid(record)

    record = edge("chain_coverage_available_edge")
    record["consumer_recheck"]["state"] = "unavailable"
    record["consumer_recheck"]["procedure"] = None
    assert not VALIDATOR.is_valid(record)

    record = edge("chain_coverage_unsupported_edge")
    record["consumer_recheck"]["linkage"] = None
    VALIDATOR.validate(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("consumer_recheck.linkage.schema_version", "mumei.chain-cell-recheck-linkage/v2"),
        ("consumer_recheck.linkage.matrix_row_key", ""),
        ("consumer_recheck.linkage.matrix_cell", "source"),
        ("consumer_recheck.linkage.matrix_cell", "hir_mir"),
        ("consumer_recheck.linkage.pinned_evidence.sha256", "A" * 64),
        ("consumer_recheck.linkage.native_bundle_build_id", "0" * 63),
        ("consumer_recheck.linkage.source_closure_sha256", "Z" * 64),
        ("consumer_recheck.linkage.procedure_kind", "deductive_proof_replay"),
        ("consumer_recheck.linkage.command", ""),
        ("consumer_recheck.linkage.comparison", ""),
        ("consumer_recheck.linkage.comparison", "line\nbreak"),
    ],
)
def test_invalid_recheck_linkage_fields_are_rejected(path: str, value: object) -> None:
    assert not VALIDATOR.is_valid(change(edge("chain_coverage_available_edge"), path, value))


def test_recheck_linkage_command_must_match_closed_procedure_kind() -> None:
    record = edge("chain_coverage_available_edge")
    record["consumer_recheck"]["linkage"]["command"] = (
        "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> "
        "--expected-build-id <trusted-native-bundle-build-id> --json"
    )
    assert not VALIDATOR.is_valid(record)

    record = edge("chain_coverage_available_edge")
    linkage = record["consumer_recheck"]["linkage"]
    linkage["procedure_kind"] = "machine_tv_fresh_replay"
    linkage["command"] = (
        "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> "
        "--expected-build-id <trusted-native-bundle-build-id> --json"
    )
    assert not VALIDATOR.is_valid(record)

    record = edge("chain_coverage_available_edge")
    record["consumer_recheck"]["linkage"]["command"] += " --enable-bounded-aggregates"
    VALIDATOR.validate(record)


def test_recheck_linkage_accepts_each_closed_command_with_its_bound_cell() -> None:
    cases = [
        (
            "llvm_tv",
            "llvm_tv",
            "native_consumer_evidence_replay",
            "mumei native-bundle recheck-evidence <bundle-dir> <source.mm> <pinned-llvm-evidence.json> --expected-build-id <trusted-native-bundle-build-id>",
        ),
        (
            "llvm_tv",
            "llvm_tv",
            "native_consumer_evidence_replay",
            "mumei native-bundle recheck-evidence <bundle-dir> <source.mm> <pinned-llvm-evidence.json> --expected-build-id <trusted-native-bundle-build-id> --enable-bounded-aggregates",
        ),
        (
            "machine_lift",
            "machine_tv",
            "machine_tv_fresh_replay",
            "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> --expected-build-id <trusted-native-bundle-build-id> --json",
        ),
        (
            "independent_semantics",
            "independent_semantics",
            "independent_semantics_fresh_replay",
            "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> --expected-build-id <trusted-native-bundle-build-id> --json --independent-semantics advisory",
        ),
        (
            "independent_semantics",
            "independent_semantics",
            "independent_semantics_fresh_replay",
            "mumei native-bundle recheck-machine-tv <bundle-dir> <source.mm> --expected-build-id <trusted-native-bundle-build-id> --json --independent-semantics required",
        ),
        (
            "native_acceptance",
            "object_acceptance",
            "object_acceptance_replay",
            "mumei native-bundle recheck-object-acceptance <bundle-dir> <source.mm> <pinned-object-acceptance.json> --expected-build-id <trusted-native-bundle-build-id> --json",
        ),
    ]
    for matrix_cell, evidence_kind, procedure_kind, command in cases:
        record = edge("chain_coverage_available_edge")
        linkage = record["consumer_recheck"]["linkage"]
        linkage["matrix_cell"] = matrix_cell
        linkage["pinned_evidence"]["kind"] = evidence_kind
        linkage["procedure_kind"] = procedure_kind
        linkage["command"] = command
        VALIDATOR.validate(record)


def test_recheck_linkage_preserves_optional_source_input_digest_pins() -> None:
    record = edge("chain_coverage_available_edge")
    linkage = record["consumer_recheck"]["linkage"]
    linkage["source_inputs"] = {"helpers.mm": "c" * 64}
    VALIDATOR.validate(record)

    linkage["source_inputs"] = {"helpers.mm": "not-a-digest"}
    assert not VALIDATOR.is_valid(record)
    linkage["source_inputs"] = {"": "c" * 64}
    assert not VALIDATOR.is_valid(record)
    linkage["source_inputs"] = {f"helpers-{index}.mm": "c" * 64 for index in range(65)}
    assert not VALIDATOR.is_valid(record)


def test_recheck_linkage_is_not_allowed_on_non_chain_or_unknown_shape() -> None:
    record = edge()
    record["consumer_recheck"]["linkage"] = edge("chain_coverage_available_edge")[
        "consumer_recheck"
    ]["linkage"]
    assert not VALIDATOR.is_valid(record)

    record = edge("chain_coverage_available_edge")
    record["consumer_recheck"]["linkage"]["unexpected_claim"] = "all machine code verified"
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
