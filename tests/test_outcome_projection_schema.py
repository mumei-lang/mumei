"""Representation gates for the three-layer evidence outcome projection.

These fixtures test projection vocabulary and mapping discipline only. They do
not establish implementation correctness, implementation defects, approval,
production acceptance, producer authenticity, or deductive proof.
"""
from __future__ import annotations

import json
import re
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
PROJECTION_SCHEMA = json.loads(
    (ROOT / "schema/evidence-outcome-projection.schema.json").read_text(encoding="utf-8")
)
MAPPING_SCHEMA = json.loads(
    (ROOT / "schema/evidence-outcome-mapping.schema.json").read_text(encoding="utf-8")
)
FIXTURE_DIR = ROOT / "tests/fixtures/outcome-projection"
MAPPING = json.loads((FIXTURE_DIR / "mumei_mapping.json").read_text(encoding="utf-8"))
FIXTURES = {
    path.stem: json.loads(path.read_text(encoding="utf-8"))
    for path in sorted(FIXTURE_DIR.glob("*.json"))
    if path.name != "mumei_mapping.json"
}
PROJECTION_VALIDATOR = jsonschema.Draft202012Validator(PROJECTION_SCHEMA)
MAPPING_VALIDATOR = jsonschema.Draft202012Validator(MAPPING_SCHEMA)
EXPECTED_FIXTURES = {
    "artifact_missing_before_rows",
    "audit_environment_out_of_scope",
    "audit_extraction_environment_failure",
    "audit_llm_hypothesis_composite",
    "audit_spec_quality_out_of_scope",
    "audit_spec_refinement_candidate_reserved",
    "audit_unsupported_extraction_out_of_scope",
    "audit_verified_defect_evidence",
    "malformed_bytes_consumer_validation",
    "migration_ready_for_human_review",
    "self_certification_strings_not_promoted",
    "unknown_detail_fail_closed",
    "unsupported_producer_version_fail_closed",
    "verify_atom_trusted",
    "verify_atom_unknown",
    "verify_atom_verified",
    "verify_cert_changed",
    "verify_cert_proven",
    "verify_cert_trusted",
    "verify_cert_unproven",
    "verify_report_failed_ambiguous",
    "verify_report_postcondition_refuted",
    "verify_report_success",
    "verify_summary_passed_lane",
    "verify_summary_unverifiable_lane",
    "verify_input_error_lane",
    "verify_internal_error_lane",
}
PROJECTION_V1 = "mumei.evidence-outcome-projection/v1"
PROJECTION_V1_1 = "mumei.evidence-outcome-projection/v1.1"
MAPPING_V1 = "mumei.evidence-outcome-mapping/v1"
MAPPING_V1_1 = "mumei.evidence-outcome-mapping/v1.1"
TAXONOMY_V1 = "mumei.evidence-outcome-taxonomy/v1"
TAXONOMY_V1_1 = "mumei.evidence-outcome-taxonomy/v1.1"
CORE_MAP_V1 = "mumei.core-outcome-map/v1"
CORE_MAP_V1_1 = "mumei.core-outcome-map/v1.1"
V1_1_COMMANDS = {"audit"}
V1_1_STATE_KINDS = {"audit_evidence_tier", "migration_execution_state"}
V1_1_DETAIL_FIELDS = {"evidence_tier", "verification_basis"}
V1_1_MECHANISMS = {"llm_influenced_extraction"}
V1_PRODUCER_ARTIFACTS = {
    "mumei.verify-report/v1",
    "mumei.proof-cert/v1.0",
    "mumei.proof-cert/v1.1",
}
V1_1_PRODUCER_ARTIFACTS = {
    "mumei.audit-findings/v1",
    "mumei.migration-execution/v1",
}

AUDIT_COMPOSITE_BASES = {"z3"}
AUDIT_TIER_BASIS_MATRIX = {
    "verified_defect_evidence": {"native-replay", "deterministic-static-analysis", "z3", "body-port"},
    "llm_hypothesis": {"native-replay", "deterministic-static-analysis", "z3", "body-port"},
    "spec_quality": {"spec-health", "z3-spec-health", "cross-validation", "trusted-atom"},
    "unsupported_extraction": {"mumei-encoding", "finite-static-observation"},
    "environment": {"operational", "deterministic-extraction-check"},
    "spec_refinement_candidate": {"refinement-counterexample", "refinement-vacuity"},
}


ROW_PROJECTION_KEYS = {
    "row_role",
    "claim_kind",
    "claim_outcome",
    "evidence_scope",
    "production_mechanisms",
    "production_causes",
    "not_established_reasons",
}


def fixture(name: str = "verify_atom_verified") -> dict:
    return deepcopy(FIXTURES[name])


def validate_projection_contract(record: dict) -> None:
    PROJECTION_VALIDATOR.validate(record)
    validate_projection_version_compatibility(record)
    artifact_list = record["artifact_lane_facts"]["artifacts"]
    artifact_ids = [artifact["artifact_id"] for artifact in artifact_list]
    assert len(artifact_ids) == len(set(artifact_ids))
    lane_ids = [lane["lane_id"] for lane in record["artifact_lane_facts"]["lanes"]]
    assert len(lane_ids) == len(set(lane_ids))
    row_ids = [row["row_id"] for row in record["row_facts"]]
    assert len(row_ids) == len(set(row_ids))
    proposition_ids = [
        row["pinned_proposition"]["proposition_id"] for row in record["row_facts"]
    ]
    assert len(proposition_ids) == len(set(proposition_ids))
    artifacts = {artifact["artifact_id"]: artifact for artifact in artifact_list}
    for lane in record["artifact_lane_facts"]["lanes"]:
        detail = lane.get("producer_detail")
        if detail is not None:
            assert detail["state_kind"] != "audit_evidence_tier"
            if detail["state_kind"] != "audit_evidence_tier":
                assert not V1_1_DETAIL_FIELDS.intersection(detail)
    for row in record["row_facts"]:
        detail = row["producer_detail"]
        assert detail["state_kind"] != "migration_execution_state"
        if detail["state_kind"] != "audit_evidence_tier":
            assert not V1_1_DETAIL_FIELDS.intersection(detail)
        artifact = artifacts.get(row["source_artifact_id"])
        assert artifact is not None
        assert artifact["state"] == "present"
        if detail["state_kind"] == "audit_evidence_tier":
            tier = detail["local_outcome"].split("/verification_basis=", 1)[0]
            assert detail.get("evidence_tier") == tier
            basis = detail.get("verification_basis")
            assert basis in AUDIT_TIER_BASIS_MATRIX.get(tier, set())
            if "/verification_basis=" in detail["local_outcome"]:
                assert detail["local_outcome"] == f"{tier}/verification_basis={basis}"
            if basis in AUDIT_COMPOSITE_BASES:
                assert detail["local_outcome"] == f"{tier}/verification_basis={basis}"


def projection_uses_v1_1_extensions(record: dict) -> bool:
    details = [row["producer_detail"] for row in record["row_facts"]]
    details += [
        lane["producer_detail"]
        for lane in record["artifact_lane_facts"]["lanes"]
        if "producer_detail" in lane
    ]
    if any(
        detail["command"] in V1_1_COMMANDS
        or detail["state_kind"] in V1_1_STATE_KINDS
        or V1_1_DETAIL_FIELDS.intersection(detail)
        for detail in details
    ):
        return True
    if any(
        V1_1_MECHANISMS.intersection(row["production_mechanisms"])
        for row in record["row_facts"]
    ):
        return True
    artifact_versions = {record["provenance"]["producer_artifact_schema_version"]}
    artifact_versions.update(
        artifact["schema_version"]
        for artifact in record["artifact_lane_facts"]["artifacts"]
    )
    return bool(V1_1_PRODUCER_ARTIFACTS.intersection(artifact_versions))


def mapping_uses_v1_1_extensions(mapping: dict) -> bool:
    if V1_1_PRODUCER_ARTIFACTS.intersection(
        mapping["supported_producer_artifact_schema_versions"]
    ):
        return True
    for state in mapping["states"]:
        if (
            state["command"] in V1_1_COMMANDS
            or state["state_kind"] in V1_1_STATE_KINDS
            or "producer_tool_name" in state
        ):
            return True
        projection = state.get("projection", {})
        if V1_1_MECHANISMS.intersection(projection.get("production_mechanisms", [])):
            return True
    return False


def validate_projection_version_compatibility(record: dict) -> None:
    version = record["schema_version"]
    taxonomy = record["provenance"]["shared_taxonomy_version"]
    revision = record["provenance"]["mapping_revision"]
    if version == PROJECTION_V1:
        assert taxonomy == TAXONOMY_V1
        assert revision == CORE_MAP_V1
    else:
        assert version == PROJECTION_V1_1
        assert taxonomy == TAXONOMY_V1_1
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1}
        if revision == CORE_MAP_V1:
            assert not projection_uses_v1_1_extensions(record)

    details = [row["producer_detail"] for row in record["row_facts"]]
    details += [
        lane["producer_detail"]
        for lane in record["artifact_lane_facts"]["lanes"]
        if "producer_detail" in lane
    ]
    if version == PROJECTION_V1:
        for detail in details:
            assert detail["command"] not in V1_1_COMMANDS
            assert detail["state_kind"] not in V1_1_STATE_KINDS
            assert not V1_1_DETAIL_FIELDS.intersection(detail)
        for row in record["row_facts"]:
            assert not V1_1_MECHANISMS.intersection(row["production_mechanisms"])


def validate_v1_only_consumer_versions(record_or_mapping: dict) -> None:
    if "provenance" in record_or_mapping:
        assert record_or_mapping["schema_version"] == PROJECTION_V1
        assert record_or_mapping["provenance"]["shared_taxonomy_version"] == TAXONOMY_V1
    else:
        assert record_or_mapping["schema_version"] == MAPPING_V1
        assert record_or_mapping["shared_taxonomy_version"] == TAXONOMY_V1


def validate_mapping_version_compatibility(mapping: dict) -> None:
    version = mapping["schema_version"]
    taxonomy = mapping["shared_taxonomy_version"]
    revision = mapping["mapping_revision"]
    if version == MAPPING_V1:
        assert taxonomy == TAXONOMY_V1
        assert revision == CORE_MAP_V1
    else:
        assert version == MAPPING_V1_1
        assert taxonomy == TAXONOMY_V1_1
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1}
        if revision == CORE_MAP_V1:
            assert not mapping_uses_v1_1_extensions(mapping)

    if version == MAPPING_V1:
        assert set(mapping["supported_producer_artifact_schema_versions"]) <= V1_PRODUCER_ARTIFACTS
        for state in mapping["states"]:
            assert state["command"] not in V1_1_COMMANDS
            assert state["state_kind"] not in V1_1_STATE_KINDS
            assert "producer_tool_name" not in state
            projection = state.get("projection", {})
            assert not V1_1_MECHANISMS.intersection(projection.get("production_mechanisms", []))


def change(record: dict, path: str, value: object) -> dict:
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[part]
    target[parts[-1]] = value
    return record


def mapping_key(detail: dict) -> tuple[str, str, str]:
    return (detail["command"], detail["state_kind"], detail["local_outcome"])


MAPPING_BY_KEY = {
    (state["command"], state["state_kind"], state["local_state"]): state
    for state in MAPPING["states"]
}


def mapping_accepts_row(record: dict, row: dict) -> bool:
    entry = MAPPING_BY_KEY.get(mapping_key(row["producer_detail"]))
    if entry is None or entry["row_presence"] != "row_fact":
        return False
    artifacts = {
        artifact["artifact_id"]: artifact
        for artifact in record["artifact_lane_facts"]["artifacts"]
    }
    artifact = artifacts.get(row["source_artifact_id"])
    return (
        artifact is not None
        and artifact["schema_version"] in entry["producer_artifact_schema_versions"]
    )


def test_schemas_are_valid_and_all_projection_fixtures_conform() -> None:
    PROJECTION_VALIDATOR.check_schema(PROJECTION_SCHEMA)
    MAPPING_VALIDATOR.check_schema(MAPPING_SCHEMA)
    MAPPING_VALIDATOR.validate(MAPPING)
    validate_mapping_version_compatibility(MAPPING)
    assert MAPPING["schema_version"] == MAPPING_V1_1
    assert MAPPING["shared_taxonomy_version"] == TAXONOMY_V1_1
    assert set(FIXTURES) == EXPECTED_FIXTURES
    for record in FIXTURES.values():
        validate_projection_contract(record)


def test_shared_taxonomy_is_synchronized_between_projection_and_mapping_schemas() -> None:
    row_schema = PROJECTION_SCHEMA["properties"]["row_facts"]["items"]["properties"]
    mapping_row = MAPPING_SCHEMA["properties"]["states"]["items"]["properties"]["projection"]["properties"]
    for field in [
        "row_role",
        "claim_kind",
        "claim_outcome",
        "evidence_scope",
        "production_mechanisms",
        "production_causes",
        "not_established_reasons",
    ]:
        assert row_schema[field] == mapping_row[field], field

    lane_schema = PROJECTION_SCHEMA["properties"]["artifact_lane_facts"]["properties"]["lanes"]["items"]["properties"]
    mapping_lane = MAPPING_SCHEMA["properties"]["states"]["items"]["properties"]["lane_projection"]["properties"]
    for field in ["execution_state", "failure_classes"]:
        assert lane_schema[field] == mapping_lane[field], field


def test_audit_fixtures_pin_the_upstream_audit_semantics_version_exactly() -> None:
    for name in EXPECTED_FIXTURES:
        if not name.startswith("audit_"):
            continue
        assert FIXTURES[name]["provenance"]["producer_semantics_version"] == (
            "mumei.audit-tier-validation/v1"
        )


def test_v1_projection_and_registry_shapes_remain_valid_legacy_subsets() -> None:
    projection = fixture("verify_atom_verified")
    projection["schema_version"] = PROJECTION_V1
    projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1
    projection["provenance"]["mapping_revision"] = CORE_MAP_V1
    validate_projection_contract(projection)

    registry = deepcopy(MAPPING)
    registry["schema_version"] = MAPPING_V1
    registry["shared_taxonomy_version"] = TAXONOMY_V1
    registry["mapping_revision"] = CORE_MAP_V1
    registry["states"] = [
        state for state in registry["states"] if state["command"] != "audit"
    ]
    registry["supported_producer_artifact_schema_versions"] = sorted(V1_PRODUCER_ARTIFACTS)
    MAPPING_VALIDATOR.validate(registry)
    validate_mapping_version_compatibility(registry)


def test_v1_versioned_extensions_fail_closed_instead_of_nearest_enum_interpretation() -> None:
    with pytest.raises(AssertionError):
        validate_v1_only_consumer_versions(fixture("audit_llm_hypothesis_composite"))
    with pytest.raises(AssertionError):
        validate_v1_only_consumer_versions(MAPPING)

    projection = fixture("verify_atom_verified")
    projection["schema_version"] = PROJECTION_V1
    projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1
    projection["provenance"]["mapping_revision"] = CORE_MAP_V1
    detail = projection["row_facts"][0]["producer_detail"]
    detail["command"] = "audit"
    detail["state_kind"] = "audit_evidence_tier"
    detail["evidence_tier"] = "llm_hypothesis"
    detail["verification_basis"] = "z3"
    assert PROJECTION_VALIDATOR.is_valid(projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(projection)

    mechanism_projection = fixture("verify_atom_unknown")
    mechanism_projection["schema_version"] = PROJECTION_V1
    mechanism_projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1
    mechanism_projection["provenance"]["mapping_revision"] = CORE_MAP_V1
    mechanism_projection["row_facts"][0]["production_mechanisms"] = [
        "llm_influenced_extraction"
    ]
    assert PROJECTION_VALIDATOR.is_valid(mechanism_projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(mechanism_projection)

    registry = deepcopy(MAPPING)
    registry["schema_version"] = MAPPING_V1
    registry["shared_taxonomy_version"] = TAXONOMY_V1
    registry["mapping_revision"] = CORE_MAP_V1
    MAPPING_VALIDATOR.validate(registry)
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(registry)


def test_audit_and_migration_state_layer_ownership_is_fail_closed() -> None:
    migration_row = fixture("verify_atom_verified")
    migration_row["row_facts"][0]["producer_detail"] = deepcopy(
        FIXTURES["migration_ready_for_human_review"]["artifact_lane_facts"]["lanes"][0][
            "producer_detail"
        ]
    )
    assert PROJECTION_VALIDATOR.is_valid(migration_row)
    with pytest.raises(AssertionError):
        validate_projection_contract(migration_row)

    audit_lane = fixture("audit_llm_hypothesis_composite")
    audit_lane["artifact_lane_facts"]["lanes"][0]["producer_detail"] = deepcopy(
        audit_lane["row_facts"][0]["producer_detail"]
    )
    assert PROJECTION_VALIDATOR.is_valid(audit_lane)
    with pytest.raises(AssertionError):
        validate_projection_contract(audit_lane)

    verify_row_with_audit_fields = fixture("verify_atom_verified")
    verify_row_with_audit_fields["row_facts"][0]["producer_detail"].update(
        {"evidence_tier": "llm_hypothesis", "verification_basis": "z3"}
    )
    assert PROJECTION_VALIDATOR.is_valid(verify_row_with_audit_fields)
    with pytest.raises(AssertionError):
        validate_projection_contract(verify_row_with_audit_fields)

    verify_lane_with_audit_fields = fixture("verify_summary_passed_lane")
    verify_lane_with_audit_fields["artifact_lane_facts"]["lanes"][0]["producer_detail"].update(
        {"evidence_tier": "llm_hypothesis"}
    )
    assert PROJECTION_VALIDATOR.is_valid(verify_lane_with_audit_fields)
    with pytest.raises(AssertionError):
        validate_projection_contract(verify_lane_with_audit_fields)


def test_v1_1_extensions_cannot_use_the_v1_mapping_revision() -> None:
    for name in ["audit_llm_hypothesis_composite", "migration_ready_for_human_review"]:
        projection = fixture(name)
        projection["provenance"]["mapping_revision"] = CORE_MAP_V1
        assert PROJECTION_VALIDATOR.is_valid(projection)
        with pytest.raises(AssertionError):
            validate_projection_contract(projection)

    registry = deepcopy(MAPPING)
    registry["mapping_revision"] = CORE_MAP_V1
    MAPPING_VALIDATOR.validate(registry)
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(registry)


def test_v1_1_schema_may_pin_v1_revision_for_legacy_compatible_subsets() -> None:
    projection = fixture("verify_atom_verified")
    assert projection["schema_version"] == PROJECTION_V1_1
    assert projection["provenance"]["shared_taxonomy_version"] == TAXONOMY_V1_1
    projection["provenance"]["mapping_revision"] = CORE_MAP_V1
    validate_projection_contract(projection)

    registry = deepcopy(MAPPING)
    registry["mapping_revision"] = CORE_MAP_V1
    registry["states"] = [
        state for state in registry["states"] if state["command"] != "audit"
    ]
    registry["supported_producer_artifact_schema_versions"] = sorted(V1_PRODUCER_ARTIFACTS)
    MAPPING_VALIDATOR.validate(registry)
    validate_mapping_version_compatibility(registry)


def test_v1_1_projection_requires_the_v1_1_shared_taxonomy() -> None:
    projection = fixture("audit_llm_hypothesis_composite")
    assert projection["schema_version"] == PROJECTION_V1_1
    assert projection["provenance"]["shared_taxonomy_version"] == TAXONOMY_V1_1
    projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1
    assert PROJECTION_VALIDATOR.is_valid(projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(projection)


def test_mapping_covers_the_representative_states_exactly() -> None:
    keys = set(MAPPING_BY_KEY)
    assert len(keys) == len(MAPPING["states"]) == 40
    assert {
        ("verify", "exit_code", f"exit_{code}") for code in range(6)
    } <= keys
    assert {
        ("verify", "json_status", state)
        for state in ["passed", "failed", "inconclusive", "unverifiable", "input_error", "internal_error"]
    } <= keys
    assert {
        ("verify", "report_result", state)
        for state in [
            "status=success/outcome_class=passed",
            "status=failed/outcome_class=refuted/failure_type=postcondition_violated",
            "status=failed",
        ]
    } <= keys
    assert {
        ("verify", "atom_status", state)
        for state in [
            "verified",
            "failed",
            "skipped",
            "trusted",
            "escalation_candidate",
            "unknown",
            "unverifiable",
        ]
    } <= keys
    assert {
        ("verify-cert", "certificate_status", state)
        for state in [
            "proven",
            "trusted",
            "changed",
            "dependency_changed",
            "dependency_unchecked",
            "stale_translator",
            "unproven",
            "axiom_rejected",
            "missing",
        ]
    } <= keys
    assert {
        ("audit", "audit_evidence_tier", state)
        for state in [
            "verified_defect_evidence",
            "llm_hypothesis",
            "spec_quality",
            "unsupported_extraction",
            "environment",
            "spec_refinement_candidate",
        ]
    } <= keys
    assert ("audit", "migration_execution_state", "ready_for_human_review") in keys
    assert all(command in {"verify", "verify-cert", "audit"} for command, _, _ in keys)
    supported = set(MAPPING["supported_producer_artifact_schema_versions"])
    for state in MAPPING["states"]:
        if state["row_presence"] == "row_fact":
            assert set(state["producer_artifact_schema_versions"]) <= supported
        elif "producer_artifact_schema_versions" in state:
            assert set(state["producer_artifact_schema_versions"]) <= supported


def test_mapped_fixture_rows_and_lanes_follow_the_registered_projection() -> None:
    for name, record in FIXTURES.items():
        rows_mapped = record["consumer_evaluation"]["mapping_state"] == "mapped"
        if rows_mapped:
            assert record["provenance"]["mapping_revision"] == MAPPING["mapping_revision"]
            assert (
                record["provenance"]["producer_artifact_schema_version"]
                in MAPPING["supported_producer_artifact_schema_versions"]
            ), name
        for row in record["row_facts"]:
            if not rows_mapped:
                continue
            detail = row["producer_detail"]
            entry = MAPPING_BY_KEY.get(mapping_key(detail))
            assert entry is not None, (name, detail)
            assert entry["row_presence"] == "row_fact"
            if "producer_tool_name" in entry:
                assert record["provenance"]["producer_tool"]["name"] == entry["producer_tool_name"]
            assert mapping_accepts_row(record, row), (name, detail)
            for key in ROW_PROJECTION_KEYS:
                assert row[key] == entry["projection"][key], (name, key)
        for lane in record["artifact_lane_facts"]["lanes"]:
            detail = lane.get("producer_detail")
            if detail is None or detail["state_kind"] not in {"exit_code", "json_status", "audit_evidence_tier", "migration_execution_state"}:
                continue
            entry = MAPPING_BY_KEY.get(mapping_key(detail))
            assert entry is not None, (name, detail)
            assert entry["row_presence"] == "no_row_fact"
            if "producer_tool_name" in entry:
                assert record["provenance"]["producer_tool"]["name"] == entry["producer_tool_name"]
            if "producer_artifact_schema_versions" in entry:
                assert record["provenance"]["producer_artifact_schema_version"] in entry["producer_artifact_schema_versions"]
            for key in ["execution_state", "failure_classes"]:
                assert lane[key] == entry["lane_projection"][key], (name, key)


def test_row_facts_reference_declared_source_artifacts() -> None:
    for name, record in FIXTURES.items():
        artifact_ids = {
            artifact["artifact_id"] for artifact in record["artifact_lane_facts"]["artifacts"]
        }
        for row in record["row_facts"]:
            assert row["source_artifact_id"] in artifact_ids, name

    record = fixture()
    record["row_facts"][0]["source_artifact_id"] = "missing-artifact-id"
    # The JSON Schema cannot express this cross-reference; the consumer-side
    # consistency oracle must reject it even though schema validation passes.
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)


def test_contradictory_audit_tier_basis_fails_closed_in_consumer_consistency_oracle() -> None:
    record = fixture("audit_verified_defect_evidence")
    row = record["row_facts"][0]
    assert row["producer_detail"]["verification_basis"] == "z3"
    assert "solver-backed" in row["producer_detail"]["detail"]
    assert "native-replay" not in row["producer_detail"]["detail"]
    assert row["claim_outcome"] == "negative"
    assert row["evidence_scope"] == "finite_witness"
    assert "solver_model_witness" in row["production_mechanisms"]
    row["producer_detail"]["verification_basis"] = "native-replay"
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)
    row["producer_detail"]["verification_basis"] = "z3"

    row["producer_detail"]["local_outcome"] = "verified_defect_evidence"
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)
    row["producer_detail"]["local_outcome"] = "verified_defect_evidence/verification_basis=z3"

    row["producer_detail"]["evidence_tier"] = "spec_quality"
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)
    row["producer_detail"]["evidence_tier"] = "verified_defect_evidence"

    row["producer_detail"]["verification_basis"] = "operational"
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)

    row["producer_detail"].pop("verification_basis")
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)


def test_unknown_audit_detail_and_unsupported_audit_artifact_version_fail_closed() -> None:
    record = fixture("audit_llm_hypothesis_composite")
    row = record["row_facts"][0]
    row["producer_detail"]["local_outcome"] = "future_audit_tier"
    assert PROJECTION_VALIDATOR.is_valid(record)
    assert not mapping_accepts_row(record, row)

    record = fixture("audit_verified_defect_evidence")
    record["provenance"]["producer_artifact_schema_version"] = "mumei.audit-findings/v99"
    record["artifact_lane_facts"]["artifacts"][0]["schema_version"] = "mumei.audit-findings/v99"
    assert PROJECTION_VALIDATOR.is_valid(record)
    assert not mapping_accepts_row(record, record["row_facts"][0])


def test_actual_verify_report_success_shape_is_mapped_and_success_is_not_json_status() -> None:
    row = FIXTURES["verify_report_success"]["row_facts"][0]
    detail = row["producer_detail"]
    assert detail["status"] == "success"
    assert detail["outcome_class"] == "passed"
    entry = MAPPING_BY_KEY[mapping_key(detail)]
    assert entry["projection"]["claim_outcome"] == "positive"
    assert ("verify", "json_status", "success") not in MAPPING_BY_KEY
    assert ("verify", "json_status", "passed") in MAPPING_BY_KEY
    assert ("verify", "json_status", "unverifiable") in MAPPING_BY_KEY


def test_exit_code_lane_detail_does_not_mix_report_or_aggregate_status_vocabularies() -> None:
    for name, record in FIXTURES.items():
        for lane in record["artifact_lane_facts"]["lanes"]:
            detail = lane.get("producer_detail") or {}
            if detail.get("state_kind") == "exit_code":
                assert "status" not in detail, (name, detail)
                assert "outcome_class" not in detail, (name, detail)
                assert "failure_type" not in detail, (name, detail)

    passed = FIXTURES["verify_summary_passed_lane"]["artifact_lane_facts"]["lanes"][0]
    assert passed["producer_detail"]["state_kind"] == "json_status"
    assert passed["producer_detail"]["status"] == "passed"
    unverifiable = FIXTURES["verify_summary_unverifiable_lane"]["artifact_lane_facts"]["lanes"][0]
    assert unverifiable["producer_detail"]["status"] == "unverifiable"


def test_audit_llm_hypothesis_is_composite_but_not_verified_defect_evidence() -> None:
    entry = MAPPING_BY_KEY[("audit", "audit_evidence_tier", "llm_hypothesis/verification_basis=z3")]
    projection = entry["projection"]
    assert projection["claim_outcome"] not in {"positive", "negative"}
    assert "llm_influenced_extraction" in projection["production_mechanisms"]
    assert "solver_model_witness" in projection["production_mechanisms"]
    assert len(projection["production_mechanisms"]) > 1

    row = FIXTURES["audit_llm_hypothesis_composite"]["row_facts"][0]
    assert row["claim_outcome"] == "unsupported"
    assert row["production_mechanisms"] == projection["production_mechanisms"]
    assert "policy accepted" in row["producer_detail"]["detail"]
    evaluation = FIXTURES["audit_llm_hypothesis_composite"]["consumer_evaluation"]
    assert evaluation["independence_evaluation"] == "unavailable"
    assert evaluation["freshness_evaluation"] == "not_evaluated"
    assert evaluation["policy_disposition"] == "not_evaluated"
    assert evaluation["trust_admission"] == "not_evaluated"


def test_audit_failures_are_lane_facts_and_migration_ready_is_packaging_not_positive() -> None:
    extraction = MAPPING_BY_KEY[("audit", "audit_evidence_tier", "unsupported_extraction")]
    environment = MAPPING_BY_KEY[("audit", "audit_evidence_tier", "environment")]
    assert extraction["row_presence"] == "row_fact"
    assert extraction["projection"]["claim_outcome"] == "out_of_scope"
    assert extraction["projection"]["production_causes"] == ["extraction_failure"]
    assert "evidence_insufficient" in extraction["projection"]["not_established_reasons"]
    assert environment["row_presence"] == "row_fact"
    assert environment["projection"]["claim_outcome"] == "out_of_scope"
    assert environment["projection"]["production_causes"] == ["operational_failure"]

    extraction_row = FIXTURES["audit_unsupported_extraction_out_of_scope"]["row_facts"][0]
    assert extraction_row["claim_outcome"] == "out_of_scope"
    environment_row = FIXTURES["audit_environment_out_of_scope"]["row_facts"][0]
    assert environment_row["claim_outcome"] == "out_of_scope"
    failure_fixture = FIXTURES["audit_extraction_environment_failure"]
    assert failure_fixture["row_facts"] == []
    assert failure_fixture["artifact_lane_facts"]["artifacts"][0]["state"] == "generation_failed"
    assert all(lane["producer_detail"]["state_kind"] == "lane_state" for lane in failure_fixture["artifact_lane_facts"]["lanes"])

    ready = MAPPING_BY_KEY[("audit", "migration_execution_state", "ready_for_human_review")]
    assert ready["row_presence"] == "no_row_fact"
    assert "positive evidence" in ready["notes"]
    assert ready["lane_projection"]["execution_state"] == "completed"
    assert ready["lane_projection"]["failure_classes"] == ["manual_routing"]
    migration = FIXTURES["migration_ready_for_human_review"]
    assert migration["row_facts"] == []
    lane = migration["artifact_lane_facts"]["lanes"][0]
    assert lane["execution_state"] == "completed"
    assert lane["failure_classes"] == ["manual_routing"]
    assert lane["row_claim_outcome_effect"] == "none"
    evaluation = migration["consumer_evaluation"]
    assert evaluation["mapping_state"] == "not_evaluated"
    assert evaluation["binding_evaluation"] == "not_evaluated"
    assert evaluation["policy_disposition"] == "not_evaluated"
    assert evaluation["trust_admission"] == "not_evaluated"
    assert migration["artifact_lane_facts"]["artifacts"][0]["schema_version"] == "mumei.migration-execution/v1"


def test_actual_postcondition_refutation_shape_is_the_negative_representative() -> None:
    row = FIXTURES["verify_report_postcondition_refuted"]["row_facts"][0]
    detail = row["producer_detail"]
    assert detail["status"] == "failed"
    assert detail["outcome_class"] == "refuted"
    assert detail["failure_type"] == "postcondition_violated"
    assert row["claim_outcome"] == "negative"
    assert row["evidence_scope"] == "finite_witness"
    assert row["source_artifact_id"] == "verify-report"


def test_report_and_certificate_artifact_identities_are_not_interchangeable() -> None:
    cert_entry = MAPPING_BY_KEY[("verify", "atom_status", "verified")]
    report_entry = MAPPING_BY_KEY[("verify", "report_result", "status=success/outcome_class=passed")]
    assert "mumei.proof-cert/v1.1" in cert_entry["producer_artifact_schema_versions"]
    assert "mumei.verify-report/v1" not in cert_entry["producer_artifact_schema_versions"]
    assert report_entry["producer_artifact_schema_versions"] == ["mumei.verify-report/v1"]

    mixed = fixture("verify_atom_verified")
    mixed["provenance"]["producer_artifact_schema_version"] = "mumei.verify-report/v1"
    mixed["artifact_lane_facts"]["artifacts"][0]["artifact_id"] = "verify-report"
    mixed["artifact_lane_facts"]["artifacts"][0]["schema_version"] = "mumei.verify-report/v1"
    mixed["row_facts"][0]["source_artifact_id"] = "verify-report"
    artifact_schema = mixed["artifact_lane_facts"]["artifacts"][0]["schema_version"]
    assert artifact_schema not in cert_entry["producer_artifact_schema_versions"]
    assert not mapping_accepts_row(mixed, mixed["row_facts"][0])


def test_producer_detail_hygiene_is_documented_and_fixtures_carry_no_secret_assignments() -> None:
    text = " ".join((ROOT / "docs/EVIDENCE_OUTCOME_PROJECTION.md").read_text(encoding="utf-8").split())
    for phrase in [
        "minimum non-secret outcome detail",
        "redacted/presence markers",
        "secret value itself is needed",
        "must fail closed",
    ]:
        assert phrase in text

    secret_assignment = re.compile(r"(?:KEY|TOKEN|SECRET|PASSWORD)\s*=")
    for record in FIXTURES.values():
        details = [row["producer_detail"] for row in record["row_facts"]]
        details += [
            lane["producer_detail"]
            for lane in record["artifact_lane_facts"]["lanes"]
            if "producer_detail" in lane
        ]
        for detail in details:
            for value in detail.values():
                if isinstance(value, str):
                    assert not secret_assignment.search(value)


def test_positive_and_negative_are_proposition_relative_not_implementation_verdicts() -> None:
    positive = fixture("verify_atom_verified")["row_facts"][0]
    negative = fixture("verify_report_postcondition_refuted")["row_facts"][0]
    assert positive["claim_outcome"] == "positive"
    assert positive["outcome_meaning"] == "proposition_relative_support_refutation"
    assert positive["evidence_scope"] == "universal_within_declared_model"
    assert negative["claim_outcome"] == "negative"
    assert negative["evidence_scope"] == "finite_witness"
    for forbidden in [
        "implementation_correctness",
        "implementation_defect_verdict",
        "approval",
        "production_acceptance",
    ]:
        record = fixture("verify_report_postcondition_refuted")
        record["row_facts"][0][forbidden] = True
        assert not PROJECTION_VALIDATOR.is_valid(record), forbidden


def test_positive_and_negative_are_relative_to_a_pinned_proposition() -> None:
    for record in FIXTURES.values():
        for row in record["row_facts"]:
            proposition = row["pinned_proposition"]
            assert proposition["proposition_id"]
            assert proposition["statement"]

    record = fixture()
    del record["row_facts"][0]["pinned_proposition"]
    assert not PROJECTION_VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    "mechanisms",
    [
        ["finite_replay"],
        ["hash_equality"],
        ["external_tool_exit_code"],
        ["certificate_recheck", "hash_equality"],
    ],
)
def test_universal_positive_needs_checker_or_proof_mechanism(mechanisms: list[str]) -> None:
    record = fixture()
    record["row_facts"][0]["production_mechanisms"] = mechanisms
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_finite_positive_observation_is_allowed_only_with_finite_scope() -> None:
    record = fixture()
    record["row_facts"][0]["evidence_scope"] = "finite_observation"
    record["row_facts"][0]["production_mechanisms"] = ["finite_replay", "runtime_observation"]
    PROJECTION_VALIDATOR.validate(record)


def test_generic_verify_failed_status_is_not_automatic_negative_evidence() -> None:
    projection = MAPPING_BY_KEY[("verify", "atom_status", "failed")]["projection"]
    assert projection["claim_outcome"] == "unsupported"
    assert projection["claim_outcome"] != "negative"
    assert "unsupported_producer_detail" in projection["not_established_reasons"]

    negative = MAPPING_BY_KEY[("verify", "report_result", "status=failed/outcome_class=refuted/failure_type=postcondition_violated")]["projection"]
    assert negative["claim_outcome"] == "negative"
    assert negative["evidence_scope"] == "finite_witness"


def test_verify_cert_unproven_is_not_automatic_refutation() -> None:
    entry = MAPPING_BY_KEY[("verify-cert", "certificate_status", "unproven")]
    projection = entry["projection"]
    assert projection["claim_outcome"] == "not_established"
    assert projection["claim_outcome"] != "negative"
    assert "evidence_insufficient" in projection["not_established_reasons"]


def test_positive_or_negative_requires_content_evidence_not_metadata_or_declaration() -> None:
    for outcome, fixture_name in [
        ("positive", "verify_atom_verified"),
        ("negative", "verify_report_postcondition_refuted"),
    ]:
        for mechanism in [
            "producer_declaration",
            "certificate_recheck",
            "hash_equality",
            "external_tool_exit_code",
        ]:
            record = fixture(fixture_name)
            row = record["row_facts"][0]
            assert row["claim_outcome"] == outcome
            row["production_mechanisms"] = [mechanism]
            assert not PROJECTION_VALIDATOR.is_valid(record), (outcome, mechanism)


def test_positive_or_negative_causes_cannot_be_not_applicable() -> None:
    for fixture_name in ["verify_atom_verified", "verify_report_postcondition_refuted"]:
        record = fixture(fixture_name)
        record["row_facts"][0]["production_causes"] = ["not_applicable"]
        assert not PROJECTION_VALIDATOR.is_valid(record)


def test_missing_absent_or_failed_artifacts_cannot_carry_content_digest() -> None:
    for fixture_name in [
        "artifact_missing_before_rows",
        "audit_extraction_environment_failure",
        "verify_input_error_lane",
        "verify_internal_error_lane",
    ]:
        record = fixture(fixture_name)
        record["artifact_lane_facts"]["artifacts"][0]["sha256"] = "0" * 64
        assert not PROJECTION_VALIDATOR.is_valid(record), fixture_name


def test_manual_review_package_alone_is_not_positive_or_negative_content_evidence() -> None:
    for outcome, fixture_name in [
        ("positive", "verify_atom_verified"),
        ("negative", "verify_report_postcondition_refuted"),
    ]:
        record = fixture(fixture_name)
        row = record["row_facts"][0]
        assert row["claim_outcome"] == outcome
        row["evidence_scope"] = "finite_observation" if outcome == "positive" else "finite_witness"
        row["production_mechanisms"] = ["manual_review_package"]
        assert not PROJECTION_VALIDATOR.is_valid(record), outcome


def test_finite_replay_hash_or_exit_code_alone_is_not_universal_positive_evidence() -> None:
    for mechanism in ["finite_replay", "hash_equality", "external_tool_exit_code"]:
        record = fixture("verify_atom_verified")
        row = record["row_facts"][0]
        row["production_mechanisms"] = [mechanism]
        assert not PROJECTION_VALIDATOR.is_valid(record)


def test_trust_declarations_are_not_positive_correctness_evidence() -> None:
    for name in ["verify_atom_trusted", "verify_cert_trusted"]:
        row = FIXTURES[name]["row_facts"][0]
        assert row["claim_kind"] == "trust_declaration"
        assert row["claim_outcome"] == "trust_declared"
        assert row["claim_outcome"] != "positive"
        assert row["evidence_scope"] in {"none", "not_checked"}
        assert "solver_deduction" not in row["production_mechanisms"]
        assert "trust_boundary" in row["not_established_reasons"]
        assert FIXTURES[name]["consumer_evaluation"]["trust_admission"] == "not_evaluated"


def test_trust_declaration_cannot_be_promoted_to_positive_or_solver_evidence() -> None:
    record = fixture("verify_atom_trusted")
    record["row_facts"][0]["claim_outcome"] = "positive"
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("verify_atom_trusted")
    record["row_facts"][0]["production_mechanisms"].append("solver_deduction")
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("verify_atom_trusted")
    record["row_facts"][0]["production_mechanisms"].append("checker_adjudication")
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_unsupported_is_not_correctness_or_defect_absence_evidence() -> None:
    row = FIXTURES["unknown_detail_fail_closed"]["row_facts"][0]
    assert row["claim_outcome"] == "unsupported"
    assert row["claim_outcome"] not in {"positive", "negative"}
    assert "unsupported_producer_detail" in row["not_established_reasons"]


def test_producer_self_certification_strings_do_not_become_consumer_evaluation() -> None:
    record = FIXTURES["self_certification_strings_not_promoted"]
    detail = record["row_facts"][0]["producer_detail"]["detail"]
    for word in ["independent", "fresh", "policy accepted", "trust admitted"]:
        assert word in detail
    evaluation = record["consumer_evaluation"]
    assert evaluation["independence_evaluation"] == "unavailable"
    assert evaluation["freshness_evaluation"] == "not_evaluated"
    assert evaluation["policy_disposition"] == "not_evaluated"
    assert evaluation["trust_admission"] == "not_evaluated"
    assert evaluation["validation_outcome"] == "accepted"
    assert evaluation["policy_disposition"] != "accepted"


@pytest.mark.parametrize(
    ("field", "evaluated", "basis_field"),
    [
        ("validation_outcome", "accepted", "validation"),
        ("binding_evaluation", "matched", "binding"),
        ("freshness_evaluation", "current", "freshness"),
        ("independence_evaluation", "independent", "independence"),
        ("policy_disposition", "accepted", "policy"),
        ("trust_admission", "admitted", "trust"),
    ],
)
def test_producer_declaration_cannot_basis_consumer_evaluation(
    field: str, evaluated: str, basis_field: str
) -> None:
    record = fixture("self_certification_strings_not_promoted")
    record["consumer_evaluation"][field] = evaluated
    record["consumer_evaluation"]["evaluation_basis"][basis_field] = "producer_declaration"
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_fail_closed_mapping_cannot_be_validation_policy_or_trust_acceptance() -> None:
    for path, value in [
        ("consumer_evaluation.validation_outcome", "accepted"),
        ("consumer_evaluation.policy_disposition", "accepted"),
        ("consumer_evaluation.trust_admission", "admitted"),
    ]:
        record = change(fixture("unknown_detail_fail_closed"), path, value)
        assert not PROJECTION_VALIDATOR.is_valid(record), path


def test_unknown_producer_detail_is_registered_as_fail_closed_not_positive() -> None:
    record = FIXTURES["unknown_detail_fail_closed"]
    detail = record["row_facts"][0]["producer_detail"]
    assert mapping_key(detail) not in MAPPING_BY_KEY
    assert record["consumer_evaluation"]["mapping_state"] == "fail_closed_unknown_producer_detail"
    assert record["consumer_evaluation"]["validation_outcome"] == "fail_closed"
    assert record["row_facts"][0]["claim_outcome"] == "unsupported"
    assert "unsupported_producer_detail" in record["row_facts"][0]["not_established_reasons"]


def test_unsupported_producer_artifact_version_is_fail_closed() -> None:
    record = FIXTURES["unsupported_producer_version_fail_closed"]
    version = record["provenance"]["producer_artifact_schema_version"]
    assert version not in MAPPING["supported_producer_artifact_schema_versions"]
    assert record["consumer_evaluation"]["mapping_state"] == "fail_closed_unsupported_version"
    assert record["consumer_evaluation"]["validation_outcome"] == "fail_closed"


@pytest.mark.parametrize("field", PROJECTION_SCHEMA["required"])
def test_required_projection_layers_and_provenance_cannot_disappear(field: str) -> None:
    record = fixture()
    del record[field]
    assert not PROJECTION_VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("schema_version", "mumei.evidence-outcome-projection/v2"),
        ("provenance.shared_taxonomy_version", "mumei.evidence-outcome-taxonomy/v2"),
        ("provenance.producer_artifact_schema_version", ""),
        ("provenance.producer_tool.version", ""),
        ("provenance.producer_semantics_version", ""),
        ("provenance.mapping_revision", ""),
        ("provenance.consumer_policy_revision", ""),
        ("row_facts", {}),
        ("artifact_lane_facts", []),
        ("artifact_lane_facts.lanes", []),
        ("consumer_evaluation", []),
        ("boundary", "implementation correctness is established"),
    ],
)
def test_malformed_or_unsupported_projection_shapes_fail_closed(path: str, value: object) -> None:
    assert not PROJECTION_VALIDATOR.is_valid(change(fixture(), path, value))


def test_unknown_projection_fields_fail_closed() -> None:
    for field in ["implementation_correct", "approved", "producer_is_independent"]:
        record = fixture()
        record[field] = True
        assert not PROJECTION_VALIDATOR.is_valid(record)
    record = fixture()
    record["consumer_evaluation"]["policy_accepted_by_producer"] = True
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("unknown_detail_fail_closed")
    record["row_facts"][0]["producer_detail"]["state_kind"] = "unknown"
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_inactive_consumer_evaluations_cannot_have_evaluated_bases() -> None:
    for field, basis_field in [
        ("validation_outcome", "validation"),
        ("binding_evaluation", "binding"),
        ("freshness_evaluation", "freshness"),
        ("independence_evaluation", "independence"),
        ("policy_disposition", "policy"),
        ("trust_admission", "trust"),
    ]:
        record = fixture("self_certification_strings_not_promoted")
        evaluation = record["consumer_evaluation"]
        if field in {"binding_evaluation", "freshness_evaluation", "independence_evaluation"}:
            evaluation[field] = "unavailable"
            evaluation["evaluation_basis"][basis_field] = "not_evaluated"
        else:
            evaluation[field] = "not_evaluated"
            evaluation["evaluation_basis"][basis_field] = "consumer_schema_validation" if basis_field == "validation" else {
                "binding": "consumer_recomputed_binding",
                "freshness": "consumer_recomputed_freshness",
                "independence": "consumer_independent_check",
                "policy": "consumer_policy_engine",
                "trust": "consumer_trust_policy",
            }[basis_field]
        assert not PROJECTION_VALIDATOR.is_valid(record), field


def test_lane_only_projections_do_not_claim_row_mapping_evaluation() -> None:
    for name in [
        "artifact_missing_before_rows",
        "audit_extraction_environment_failure",
        "malformed_bytes_consumer_validation",
        "migration_ready_for_human_review",
        "verify_input_error_lane",
        "verify_internal_error_lane",
    ]:
        assert FIXTURES[name]["consumer_evaluation"]["mapping_state"] == "not_evaluated"

    record = fixture("verify_input_error_lane")
    record["consumer_evaluation"]["mapping_state"] = "mapped"
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_duplicate_identity_values_fail_closed_in_consumer_consistency_oracle() -> None:
    record = fixture("verify_atom_verified")
    duplicate_artifact = deepcopy(record["artifact_lane_facts"]["artifacts"][0])
    duplicate_artifact["sha256"] = "f" * 64
    record["artifact_lane_facts"]["artifacts"].append(duplicate_artifact)
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)

    record = fixture("verify_atom_verified")
    record["row_facts"].append(deepcopy(record["row_facts"][0]))
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)

    record = fixture("verify_atom_verified")
    duplicate_lane = deepcopy(record["artifact_lane_facts"]["lanes"][0])
    duplicate_lane["lane_id"] = record["artifact_lane_facts"]["lanes"][0]["lane_id"]
    record["artifact_lane_facts"]["lanes"].append(duplicate_lane)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)

    record = fixture("verify_atom_verified")
    duplicate_row = deepcopy(record["row_facts"][0])
    duplicate_row["row_id"] = "different-row-id"
    record["row_facts"].append(duplicate_row)
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)


def test_rows_cannot_be_sourced_from_missing_malformed_or_failed_artifacts() -> None:
    for fixture_name in [
        "artifact_missing_before_rows",
    "audit_environment_out_of_scope",
    "audit_extraction_environment_failure",
    "audit_llm_hypothesis_composite",
    "audit_spec_quality_out_of_scope",
    "audit_spec_refinement_candidate_reserved",
    "audit_unsupported_extraction_out_of_scope",
    "audit_verified_defect_evidence",
        "malformed_bytes_consumer_validation",
    "migration_ready_for_human_review",
        "verify_internal_error_lane",
    ]:
        record = fixture(fixture_name)
        row = fixture("verify_atom_verified")["row_facts"][0]
        row["source_artifact_id"] = "verify-report"
        record["row_facts"] = [row]
        with pytest.raises(AssertionError):
            validate_projection_contract(record)


def test_missing_artifact_and_lane_failure_do_not_become_row_negative_evidence() -> None:
    for name, artifact_state, lane_state in [
        ("artifact_missing_before_rows", "missing_before_row_generation", "blocked"),
        ("verify_input_error_lane", "absent_not_expected", "input_error"),
        ("verify_internal_error_lane", "generation_failed", "operational_failure"),
    ]:
        record = FIXTURES[name]
        assert record["row_facts"] == []
        assert record["artifact_lane_facts"]["artifacts"][0]["state"] == artifact_state
        lane = record["artifact_lane_facts"]["lanes"][0]
        assert lane["execution_state"] == lane_state
        assert lane["row_claim_outcome_effect"] == "none"
        assert all(row.get("claim_outcome") != "negative" for row in record["row_facts"])


def test_malformed_artifact_bytes_are_consumer_validation_not_row_negative_evidence() -> None:
    record = FIXTURES["malformed_bytes_consumer_validation"]
    assert record["row_facts"] == []
    assert record["artifact_lane_facts"]["artifacts"][0]["state"] == "malformed_bytes"
    assert record["consumer_evaluation"]["validation_outcome"] == "rejected_malformed"
    assert record["consumer_evaluation"]["evaluation_basis"]["validation"] == "consumer_artifact_validation"


def test_expected_artifact_generation_failure_is_fail_closed_not_validation_acceptance() -> None:
    record = FIXTURES["verify_internal_error_lane"]
    assert record["consumer_evaluation"]["validation_outcome"] == "fail_closed"
    assert (
        record["consumer_evaluation"]["evaluation_basis"]["validation"]
        == "consumer_artifact_validation"
    )


def test_lane_failure_cannot_be_projected_as_fully_produced_rows() -> None:
    record = fixture("verify_internal_error_lane")
    record["artifact_lane_facts"]["lanes"][0]["row_claim_outcome_effect"] = "row_facts_produced"
    assert not PROJECTION_VALIDATOR.is_valid(record)


@pytest.mark.parametrize("fixture_name", ["verify_atom_verified", "malformed_bytes_consumer_validation"])
def test_present_or_malformed_artifact_requires_digest(fixture_name: str) -> None:
    record = fixture(fixture_name)
    del record["artifact_lane_facts"]["artifacts"][0]["sha256"]
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_positive_rows_cannot_carry_not_established_reasons_or_none_mechanism() -> None:
    record = fixture()
    record["row_facts"][0]["not_established_reasons"] = ["not_checked"]
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture()
    record["row_facts"][0]["production_mechanisms"] = ["none"]
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture()
    record["row_facts"][0]["production_mechanisms"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture()
    record["row_facts"][0]["production_causes"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_unproven_and_ambiguous_failed_fixtures_remain_not_established() -> None:
    for name in ["verify_report_failed_ambiguous", "verify_cert_unproven"]:
        row = FIXTURES[name]["row_facts"][0]
        assert row["claim_outcome"] in {"not_established", "unsupported"}
        assert row["claim_outcome"] not in {"positive", "negative"}
        assert FIXTURES[name]["consumer_evaluation"]["validation_outcome"] == "accepted"


def test_not_established_rows_need_explicit_reasons() -> None:
    record = fixture("verify_atom_unknown")
    record["row_facts"][0]["not_established_reasons"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_certificate_positive_is_composite_but_hash_is_not_standalone_proof() -> None:
    row = FIXTURES["verify_cert_proven"]["row_facts"][0]
    assert {
        "checker_adjudication",
        "certificate_recheck",
        "hash_equality",
    } <= set(row["production_mechanisms"])
    assert "contract_satisfied" in row["production_causes"]
    assert "certificate_match" in row["production_causes"]
    assert len(row["production_mechanisms"]) > 1


def test_required_composite_arrays_cannot_be_empty() -> None:
    record = fixture("verify_atom_unknown")
    record["row_facts"][0]["production_mechanisms"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("verify_atom_unknown")
    record["row_facts"][0]["production_causes"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("verify_atom_unknown")
    record["artifact_lane_facts"]["lanes"][0]["failure_classes"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("verify_atom_unknown")
    record["consumer_evaluation"]["policy_effects"] = []
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_none_markers_are_not_composite_values() -> None:
    record = fixture("verify_atom_unknown")
    record["row_facts"][0]["production_mechanisms"] = ["none", "checker_adjudication"]
    assert not PROJECTION_VALIDATOR.is_valid(record)

    record = fixture("verify_atom_unknown")
    record["consumer_evaluation"]["policy_effects"] = ["none", "ci_report_only"]
    assert not PROJECTION_VALIDATOR.is_valid(record)


def test_solver_unknown_preserves_inconclusive_cause_without_promotion() -> None:
    row = FIXTURES["verify_atom_unknown"]["row_facts"][0]
    assert row["claim_outcome"] == "not_established"
    assert row["production_causes"] == ["solver_unknown"]
    assert "solver_inconclusive" in row["not_established_reasons"]
    assert row["evidence_scope"] == "partial"


def test_composite_causes_mechanisms_and_policy_effects_are_representable() -> None:
    record = fixture("verify_atom_unknown")
    row = record["row_facts"][0]
    row["production_causes"] = ["solver_unknown", "solver_timeout"]
    row["production_mechanisms"] = ["external_tool_exit_code", "finite_replay"]
    record["consumer_evaluation"]["policy_effects"] = ["ci_report_only", "human_review_required"]
    PROJECTION_VALIDATOR.validate(record)


@pytest.mark.parametrize(
    "state",
    ["skipped", "escalation_candidate", "unknown", "unverifiable"],
)
def test_unsupported_out_of_scope_or_not_checked_verify_states_are_not_correctness_or_defect_evidence(
    state: str,
) -> None:
    projection = MAPPING_BY_KEY[("verify", "atom_status", state)]["projection"]
    assert projection["claim_outcome"] not in {"positive", "negative"}
    assert projection["not_established_reasons"]


@pytest.mark.parametrize(
    "state",
    [
        "changed",
        "dependency_changed",
        "dependency_unchecked",
        "stale_translator",
        "unproven",
        "axiom_rejected",
        "missing",
    ],
)
def test_non_proven_verify_cert_states_are_not_positive_or_negative(state: str) -> None:
    projection = MAPPING_BY_KEY[("verify-cert", "certificate_status", state)]["projection"]
    assert projection["claim_outcome"] == "not_established"


def test_exit_and_aggregate_result_states_are_lane_facts_not_claim_rows() -> None:
    for command, kind, states in [
        ("verify", "exit_code", [f"exit_{code}" for code in range(6)]),
        (
            "verify",
            "json_status",
            ["passed", "failed", "inconclusive", "unverifiable", "input_error", "internal_error"],
        ),
    ]:
        for state in states:
            entry = MAPPING_BY_KEY[(command, kind, state)]
            assert entry["row_presence"] == "no_row_fact"
            assert "projection" not in entry
            assert "row_claim_outcome_effect" not in entry["lane_projection"]


def test_validation_acceptance_is_not_policy_or_trust_acceptance_in_fixtures() -> None:
    for record in FIXTURES.values():
        evaluation = record["consumer_evaluation"]
        if evaluation["validation_outcome"] == "accepted":
            assert evaluation["policy_disposition"] != "accepted"
            assert evaluation["trust_admission"] != "admitted"


def test_docs_state_versioning_fail_closed_and_repo_boundaries() -> None:
    text = " ".join((ROOT / "docs/EVIDENCE_OUTCOME_PROJECTION.md").read_text(encoding="utf-8").split())
    for phrase in [
        "Additive-compatible",
        "Breaking changes",
        "Old consumers must fail closed",
        "unsupported projection schema",
        "unknown producer-local detail",
        "not evidence of implementation correctness",
        "not evidence of defect absence",
        "finite replay, hash equality, or an external tool exit code",
        "does not implement their broader mappings",
        "#1819/#1827",
        "#1826 follow-up work",
    ]:
        assert phrase in text
