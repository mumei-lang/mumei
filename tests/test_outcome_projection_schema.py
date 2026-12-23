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
    "lean_ci_mode_fallback_operational_lane",
    "lean_known_witness_fallback_not_live",
    "lean_known_witness_fallback_operational_lane",
    "lean_known_witness_fallback_row_and_lane",
    "lean_lake_missing_environment_lane",
    "lean_manual_lemma_required_manual_routing_lane",
    "lean_manual_lemma_required_not_established",
    "lean_no_unknown_atoms_empty_lane",
    "lean_partial_translation_not_established",
    "lean_proof_unresolved_not_established",
    "lean_stale_translator_not_established",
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
    "demo_matrix_established_independent",
    "demo_matrix_established_finite",
    "demo_matrix_producer_declared",
    "demo_matrix_historical_reconstruction",
    "demo_matrix_assumed",
    "demo_matrix_not_established",
    "demo_matrix_unsupported",
    "demo_matrix_v1_native_chain_coverage",
}
PROJECTION_V1 = "mumei.evidence-outcome-projection/v1"
PROJECTION_V1_1 = "mumei.evidence-outcome-projection/v1.1"
PROJECTION_V1_2 = "mumei.evidence-outcome-projection/v1.2"
PROJECTION_V1_3 = "mumei.evidence-outcome-projection/v1.3"
MAPPING_V1 = "mumei.evidence-outcome-mapping/v1"
MAPPING_V1_1 = "mumei.evidence-outcome-mapping/v1.1"
MAPPING_V1_2 = "mumei.evidence-outcome-mapping/v1.2"
MAPPING_V1_3 = "mumei.evidence-outcome-mapping/v1.3"
TAXONOMY_V1 = "mumei.evidence-outcome-taxonomy/v1"
TAXONOMY_V1_1 = "mumei.evidence-outcome-taxonomy/v1.1"
TAXONOMY_V1_2 = "mumei.evidence-outcome-taxonomy/v1.2"
TAXONOMY_V1_3 = "mumei.evidence-outcome-taxonomy/v1.3"
CORE_MAP_V1 = "mumei.core-outcome-map/v1"
CORE_MAP_V1_1 = "mumei.core-outcome-map/v1.1"
CORE_MAP_V1_2 = "mumei.core-outcome-map/v1.2"
CORE_MAP_V1_3 = "mumei.core-outcome-map/v1.3"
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
V1_2_COMMANDS = {"lean-bridge"}
V1_2_STATE_KINDS = {"lean_theorem_state", "lean_bridge_state"}
V1_2_MECHANISMS = {"known_witness_fallback"}
V1_2_CAUSES = {"known_witness_fallback", "manual_work_required", "translation_incomplete"}
V1_2_DETAIL_FIELDS = {
    "translator_version",
    "bridge_lemma_hash",
    "manual_lemma_reason",
    "proof_strategy",
    "known_witness_used",
    "axiom_audit",
    "theorem_name",
    "lean_module",
    "lean_theorem_name",
    "proof_path",
    "z3_check_result",
}
V1_2_PRODUCER_ARTIFACTS = {
    "mumei.lean-cert/1.0-lean",
    "mumei-lean-bridge-harness/v1",
}
V1_3_COMMANDS = {"demo-evidence-matrix"}
V1_3_STATE_KINDS = {"demo_matrix_cell_state", "demo_native_chain_coverage_state"}
V1_3_CLAIM_KINDS = {"evidence_quality_fact"}
V1_3_MECHANISMS = {"independent_consumer_recheck", "finite_observation"}
V1_3_CAUSES = {
    "independent_evidence_present",
    "finite_evidence_present",
    "producer_declared_evidence_present",
    "historical_reconstruction",
    "assumed_correspondence",
    "evidence_of_absence",
}
V1_3_CELL_DETAIL_FIELDS = {
    "matrix_lane",
    "matrix_dimension",
    "contemporaneity",
    "independence",
    "edge_class",
}
V1_3_NATIVE_DETAIL_FIELDS = {
    "native_chain_coverage_schema_version",
    "native_chain_coverage_sha256",
    "native_bundle_build_id",
}
V1_3_DETAIL_FIELDS = V1_3_CELL_DETAIL_FIELDS | V1_3_NATIVE_DETAIL_FIELDS
V1_3_PRODUCER_ARTIFACTS = {
    "mumei-demo.evidence-completeness-matrix/v0",
    "mumei-demo.evidence-completeness-matrix/v1",
    "mumei.chain-coverage/v1",
}
DEMO_MATRIX_CELL_STATUSES = {
    "established_independent",
    "established_finite",
    "producer_declared",
    "historical_reconstruction",
    "assumed",
    "not_established",
    "unsupported",
}
LEAN_TRANSLATOR_VERSION_CURRENT = "mumei-lean-translator-ir-v2"
LEAN_BRIDGE_LEMMA_HASH_CURRENT = (
    "849a80d4e0bbf5ffaa418b0bb2252d8adaee550d84f707ebacb251883de56136"
)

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
            assert detail["state_kind"] not in {"audit_evidence_tier", "lean_theorem_state"}
            if detail["state_kind"] != "audit_evidence_tier":
                assert not V1_1_DETAIL_FIELDS.intersection(detail)
            if V1_2_DETAIL_FIELDS.intersection(detail):
                assert detail["command"] == "lean-bridge"
                assert detail["state_kind"] in V1_2_STATE_KINDS
            assert detail["state_kind"] != "demo_matrix_cell_state"
            assert not V1_3_CELL_DETAIL_FIELDS.intersection(detail)
            if V1_3_DETAIL_FIELDS.intersection(detail):
                assert detail["command"] == "demo-evidence-matrix"
                assert detail["state_kind"] in V1_3_STATE_KINDS
            if V1_3_NATIVE_DETAIL_FIELDS.intersection(detail):
                assert detail["state_kind"] == "demo_native_chain_coverage_state"
    for row in record["row_facts"]:
        detail = row["producer_detail"]
        assert detail["state_kind"] not in {"migration_execution_state", "lean_bridge_state"}
        if detail["state_kind"] != "audit_evidence_tier":
            assert not V1_1_DETAIL_FIELDS.intersection(detail)
        if V1_2_DETAIL_FIELDS.intersection(detail):
            assert detail["command"] == "lean-bridge"
            assert detail["state_kind"] in V1_2_STATE_KINDS
        assert detail["state_kind"] != "demo_native_chain_coverage_state"
        assert not V1_3_NATIVE_DETAIL_FIELDS.intersection(detail)
        if V1_3_DETAIL_FIELDS.intersection(detail):
            assert detail["command"] == "demo-evidence-matrix"
            assert detail["state_kind"] in V1_3_STATE_KINDS
        if V1_3_CELL_DETAIL_FIELDS.intersection(detail):
            assert detail["state_kind"] == "demo_matrix_cell_state"
        if row["claim_kind"] in V1_3_CLAIM_KINDS:
            assert detail["command"] == "demo-evidence-matrix"
            assert detail["state_kind"] == "demo_matrix_cell_state"
        if (
            V1_3_MECHANISMS.intersection(row["production_mechanisms"])
            or V1_3_CAUSES.intersection(row["production_causes"])
        ):
            assert detail["command"] == "demo-evidence-matrix"
            assert detail["state_kind"] == "demo_matrix_cell_state"
        if (
            "known_witness_fallback" in row["production_mechanisms"]
            or "known_witness_fallback" in row["production_causes"]
        ):
            assert detail["command"] == "lean-bridge"
            assert detail["state_kind"] == "lean_theorem_state"
        if detail["state_kind"] == "lean_theorem_state":
            assert detail.get("translator_version")
            assert detail.get("bridge_lemma_hash")
            if detail["local_outcome"] == "known_witness_fallback":
                assert detail.get("status") == "lean_verified"
                assert detail.get("known_witness_used") is True
                strategy = detail.get("proof_strategy")
                assert isinstance(strategy, dict)
                assert strategy.get("strategy") == "known_witness_module"
                assert strategy.get("module") == detail.get("lean_module")
                assert strategy.get("theorem") == detail.get("lean_theorem_name")
                assert detail.get("theorem_name") == detail.get("lean_theorem_name")
                assert detail.get("translator_version") == LEAN_TRANSLATOR_VERSION_CURRENT
                assert detail.get("bridge_lemma_hash") == LEAN_BRIDGE_LEMMA_HASH_CURRENT
                assert detail.get("axiom_audit") == "passed"
                assert detail.get("z3_check_result") == "lean_verified"
                theorem_identity = f"{detail.get('lean_module')}.{detail.get('lean_theorem_name')}"
                assert theorem_identity in row["pinned_proposition"]["statement"]
                assert detail.get("proof_path")
            elif detail["local_outcome"] == "stale_translator":
                assert detail.get("translator_version")
                assert detail.get("bridge_lemma_hash")
                assert (
                    detail.get("translator_version") != LEAN_TRANSLATOR_VERSION_CURRENT
                    or detail.get("bridge_lemma_hash") != LEAN_BRIDGE_LEMMA_HASH_CURRENT
                )
            elif detail["local_outcome"] == "lean_proof_unresolved":
                assert detail.get("z3_check_result")
                assert detail.get("z3_check_result") != "lean_verified"
                if "axiom_audit" in detail:
                    assert detail.get("axiom_audit") != "passed"
            elif detail["local_outcome"] == "manual_lemma_required":
                assert detail.get("manual_lemma_reason")
        if detail["state_kind"] == "demo_matrix_cell_state":
            assert detail.get("matrix_lane")
            assert detail.get("matrix_dimension")
            assert detail.get("status") == detail["local_outcome"]
            assert detail["local_outcome"] in DEMO_MATRIX_CELL_STATUSES
            assert detail.get("contemporaneity")
            assert detail.get("independence")
            assert detail.get("detail")
            if detail["local_outcome"] == "established_independent":
                assert detail["independence"] == "independent"
            if detail["local_outcome"] == "established_finite":
                assert detail["independence"] in {"independent", "producer_declared"}
            if detail["local_outcome"] == "historical_reconstruction":
                assert detail["contemporaneity"] == "historical_reconstruction"
                assert detail["independence"] == "producer_declared"
            if detail["local_outcome"] == "producer_declared":
                assert detail["independence"] == "producer_declared"
            if detail["local_outcome"] == "not_established":
                assert detail["contemporaneity"] == "not_applicable"
                assert detail["independence"] == "not_applicable"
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

    native_lanes = [
        lane["producer_detail"]
        for lane in record["artifact_lane_facts"]["lanes"]
        if lane.get("producer_detail", {}).get("state_kind") == "demo_native_chain_coverage_state"
    ]
    matrix_versions = {
        artifacts[row["source_artifact_id"]]["schema_version"]
        for row in record["row_facts"]
        if row["producer_detail"].get("state_kind") == "demo_matrix_cell_state"
    }
    for detail in native_lanes:
        assert detail["command"] == "demo-evidence-matrix"
        assert detail["local_outcome"] == "embedded_cross_checked"
        assert detail.get("native_chain_coverage_schema_version") == "mumei.chain-coverage/v1"
        assert detail.get("native_chain_coverage_sha256")
        assert detail.get("native_bundle_build_id")
        coverage_artifacts = [
            artifact
            for artifact in artifact_list
            if artifact["schema_version"] == "mumei.chain-coverage/v1"
        ]
        assert coverage_artifacts
        assert any(
            artifact["sha256"] == detail["native_chain_coverage_sha256"]
            for artifact in coverage_artifacts
        )
    if native_lanes:
        assert matrix_versions == {"mumei-demo.evidence-completeness-matrix/v1"}
    if "mumei-demo.evidence-completeness-matrix/v1" in matrix_versions:
        assert native_lanes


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
            or V1_1_PRODUCER_ARTIFACTS.intersection(
                state.get("producer_artifact_schema_versions", [])
            )
        ):
            return True
        projection = state.get("projection", {})
        if V1_1_MECHANISMS.intersection(projection.get("production_mechanisms", [])):
            return True
    return False


def projection_uses_v1_2_extensions(record: dict) -> bool:
    details = [row["producer_detail"] for row in record["row_facts"]]
    details += [
        lane["producer_detail"]
        for lane in record["artifact_lane_facts"]["lanes"]
        if "producer_detail" in lane
    ]
    if any(
        detail["command"] in V1_2_COMMANDS
        or detail["state_kind"] in V1_2_STATE_KINDS
        or V1_2_DETAIL_FIELDS.intersection(detail)
        for detail in details
    ):
        return True
    if any(
        V1_2_MECHANISMS.intersection(row["production_mechanisms"])
        or V1_2_CAUSES.intersection(row["production_causes"])
        for row in record["row_facts"]
    ):
        return True
    artifact_versions = {record["provenance"]["producer_artifact_schema_version"]}
    artifact_versions.update(
        artifact["schema_version"]
        for artifact in record["artifact_lane_facts"]["artifacts"]
    )
    return bool(V1_2_PRODUCER_ARTIFACTS.intersection(artifact_versions))


def mapping_uses_v1_2_extensions(mapping: dict) -> bool:
    if V1_2_PRODUCER_ARTIFACTS.intersection(
        mapping["supported_producer_artifact_schema_versions"]
    ):
        return True
    for state in mapping["states"]:
        if (
            state["command"] in V1_2_COMMANDS
            or state["state_kind"] in V1_2_STATE_KINDS
            or V1_2_PRODUCER_ARTIFACTS.intersection(
                state.get("producer_artifact_schema_versions", [])
            )
        ):
            return True
        projection = state.get("projection", {})
        if V1_2_MECHANISMS.intersection(projection.get("production_mechanisms", [])):
            return True
        if V1_2_CAUSES.intersection(projection.get("production_causes", [])):
            return True
    return False


def projection_uses_v1_3_extensions(record: dict) -> bool:
    details = [row["producer_detail"] for row in record["row_facts"]]
    details += [
        lane["producer_detail"]
        for lane in record["artifact_lane_facts"]["lanes"]
        if "producer_detail" in lane
    ]
    if any(
        detail["command"] in V1_3_COMMANDS
        or detail["state_kind"] in V1_3_STATE_KINDS
        or V1_3_DETAIL_FIELDS.intersection(detail)
        for detail in details
    ):
        return True
    if any(
        row["claim_kind"] in V1_3_CLAIM_KINDS
        or V1_3_MECHANISMS.intersection(row["production_mechanisms"])
        or V1_3_CAUSES.intersection(row["production_causes"])
        for row in record["row_facts"]
    ):
        return True
    artifact_versions = {record["provenance"]["producer_artifact_schema_version"]}
    artifact_versions.update(
        artifact["schema_version"]
        for artifact in record["artifact_lane_facts"]["artifacts"]
    )
    return bool(V1_3_PRODUCER_ARTIFACTS.intersection(artifact_versions))


def mapping_uses_v1_3_extensions(mapping: dict) -> bool:
    if V1_3_PRODUCER_ARTIFACTS.intersection(
        mapping["supported_producer_artifact_schema_versions"]
    ):
        return True
    for state in mapping["states"]:
        if (
            state["command"] in V1_3_COMMANDS
            or state["state_kind"] in V1_3_STATE_KINDS
            or V1_3_PRODUCER_ARTIFACTS.intersection(
                state.get("producer_artifact_schema_versions", [])
            )
        ):
            return True
        projection = state.get("projection", {})
        if projection.get("claim_kind") in V1_3_CLAIM_KINDS:
            return True
        if V1_3_MECHANISMS.intersection(projection.get("production_mechanisms", [])):
            return True
        if V1_3_CAUSES.intersection(projection.get("production_causes", [])):
            return True
    return False


def validate_projection_version_compatibility(record: dict) -> None:
    version = record["schema_version"]
    taxonomy = record["provenance"]["shared_taxonomy_version"]
    revision = record["provenance"]["mapping_revision"]
    if version == PROJECTION_V1:
        assert taxonomy == TAXONOMY_V1
        assert revision == CORE_MAP_V1
        assert not projection_uses_v1_1_extensions(record)
        assert not projection_uses_v1_2_extensions(record)
        assert not projection_uses_v1_3_extensions(record)
    elif version == PROJECTION_V1_1:
        assert taxonomy == TAXONOMY_V1_1
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1}
        assert not projection_uses_v1_2_extensions(record)
        assert not projection_uses_v1_3_extensions(record)
        if revision == CORE_MAP_V1:
            assert not projection_uses_v1_1_extensions(record)
    elif version == PROJECTION_V1_2:
        assert taxonomy == TAXONOMY_V1_2
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1, CORE_MAP_V1_2}
        assert not projection_uses_v1_3_extensions(record)
        if revision == CORE_MAP_V1:
            assert not projection_uses_v1_1_extensions(record)
            assert not projection_uses_v1_2_extensions(record)
        elif revision == CORE_MAP_V1_1:
            assert not projection_uses_v1_2_extensions(record)
    else:
        assert version == PROJECTION_V1_3
        assert taxonomy == TAXONOMY_V1_3
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1, CORE_MAP_V1_2, CORE_MAP_V1_3}
        if revision == CORE_MAP_V1:
            assert not projection_uses_v1_1_extensions(record)
            assert not projection_uses_v1_2_extensions(record)
            assert not projection_uses_v1_3_extensions(record)
        elif revision == CORE_MAP_V1_1:
            assert not projection_uses_v1_2_extensions(record)
            assert not projection_uses_v1_3_extensions(record)
        elif revision == CORE_MAP_V1_2:
            assert not projection_uses_v1_3_extensions(record)


def validate_v1_only_consumer_versions(record_or_mapping: dict) -> None:
    if "provenance" in record_or_mapping:
        assert record_or_mapping["schema_version"] == PROJECTION_V1
        assert record_or_mapping["provenance"]["shared_taxonomy_version"] == TAXONOMY_V1
    else:
        assert record_or_mapping["schema_version"] == MAPPING_V1
        assert record_or_mapping["shared_taxonomy_version"] == TAXONOMY_V1


def validate_v1_1_only_consumer_versions(record_or_mapping: dict) -> None:
    if "provenance" in record_or_mapping:
        assert record_or_mapping["schema_version"] == PROJECTION_V1_1
        assert record_or_mapping["provenance"]["shared_taxonomy_version"] == TAXONOMY_V1_1
    else:
        assert record_or_mapping["schema_version"] == MAPPING_V1_1
        assert record_or_mapping["shared_taxonomy_version"] == TAXONOMY_V1_1


def validate_v1_2_only_consumer_versions(record_or_mapping: dict) -> None:
    if "provenance" in record_or_mapping:
        assert record_or_mapping["schema_version"] == PROJECTION_V1_2
        assert record_or_mapping["provenance"]["shared_taxonomy_version"] == TAXONOMY_V1_2
    else:
        assert record_or_mapping["schema_version"] == MAPPING_V1_2
        assert record_or_mapping["shared_taxonomy_version"] == TAXONOMY_V1_2


def validate_mapping_version_compatibility(mapping: dict) -> None:
    version = mapping["schema_version"]
    taxonomy = mapping["shared_taxonomy_version"]
    revision = mapping["mapping_revision"]
    if version == MAPPING_V1:
        assert taxonomy == TAXONOMY_V1
        assert revision == CORE_MAP_V1
        assert not mapping_uses_v1_1_extensions(mapping)
        assert not mapping_uses_v1_2_extensions(mapping)
        assert not mapping_uses_v1_3_extensions(mapping)
    elif version == MAPPING_V1_1:
        assert taxonomy == TAXONOMY_V1_1
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1}
        assert not mapping_uses_v1_2_extensions(mapping)
        assert not mapping_uses_v1_3_extensions(mapping)
        if revision == CORE_MAP_V1:
            assert not mapping_uses_v1_1_extensions(mapping)
    elif version == MAPPING_V1_2:
        assert taxonomy == TAXONOMY_V1_2
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1, CORE_MAP_V1_2}
        assert not mapping_uses_v1_3_extensions(mapping)
        if revision == CORE_MAP_V1:
            assert not mapping_uses_v1_1_extensions(mapping)
            assert not mapping_uses_v1_2_extensions(mapping)
        elif revision == CORE_MAP_V1_1:
            assert not mapping_uses_v1_2_extensions(mapping)
    else:
        assert version == MAPPING_V1_3
        assert taxonomy == TAXONOMY_V1_3
        assert revision in {CORE_MAP_V1, CORE_MAP_V1_1, CORE_MAP_V1_2, CORE_MAP_V1_3}
        if revision == CORE_MAP_V1:
            assert not mapping_uses_v1_1_extensions(mapping)
            assert not mapping_uses_v1_2_extensions(mapping)
            assert not mapping_uses_v1_3_extensions(mapping)
        elif revision == CORE_MAP_V1_1:
            assert not mapping_uses_v1_2_extensions(mapping)
            assert not mapping_uses_v1_3_extensions(mapping)
        elif revision == CORE_MAP_V1_2:
            assert not mapping_uses_v1_3_extensions(mapping)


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
    assert MAPPING["schema_version"] == MAPPING_V1_3
    assert MAPPING["shared_taxonomy_version"] == TAXONOMY_V1_3
    assert set(FIXTURES) == EXPECTED_FIXTURES
    for record in FIXTURES.values():
        validate_projection_contract(record)


def test_producer_detail_schema_is_synchronized_between_rows_and_lanes() -> None:
    row_detail = PROJECTION_SCHEMA["properties"]["row_facts"]["items"]["properties"]["producer_detail"]
    lane_detail = PROJECTION_SCHEMA["properties"]["artifact_lane_facts"]["properties"]["lanes"]["items"]["properties"]["producer_detail"]
    assert row_detail == lane_detail


def test_optional_lean_detail_preserves_empty_producer_strings() -> None:
    record = fixture("lean_proof_unresolved_not_established")
    detail = record["row_facts"][0]["producer_detail"]
    detail["proof_path"] = ""
    detail["proof_strategy"] = {"strategy": "default", "hints": ""}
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
        state for state in registry["states"] if state["command"] in {"verify", "verify-cert"}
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
    projection["schema_version"] = PROJECTION_V1_1
    projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1_1
    projection["provenance"]["mapping_revision"] = CORE_MAP_V1
    validate_projection_contract(projection)

    registry = deepcopy(MAPPING)
    registry["mapping_revision"] = CORE_MAP_V1
    registry["states"] = [
        state for state in registry["states"] if state["command"] in {"verify", "verify-cert"}
    ]
    registry["supported_producer_artifact_schema_versions"] = sorted(V1_PRODUCER_ARTIFACTS)
    MAPPING_VALIDATOR.validate(registry)
    validate_mapping_version_compatibility(registry)


def test_v1_1_projection_requires_the_v1_1_shared_taxonomy() -> None:
    projection = fixture("audit_llm_hypothesis_composite")
    projection["schema_version"] = PROJECTION_V1_1
    projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1
    assert PROJECTION_VALIDATOR.is_valid(projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(projection)


def test_v1_2_projection_and_registry_require_the_v1_2_shared_taxonomy() -> None:
    projection = fixture("lean_proof_unresolved_not_established")
    projection["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1_1
    assert PROJECTION_VALIDATOR.is_valid(projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(projection)

    registry = deepcopy(MAPPING)
    registry["shared_taxonomy_version"] = TAXONOMY_V1_1
    MAPPING_VALIDATOR.validate(registry)
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(registry)


def test_mapping_covers_the_representative_states_exactly() -> None:
    keys = set(MAPPING_BY_KEY)
    assert len(keys) == len(MAPPING["states"]) == 58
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
    assert all(command in {"verify", "verify-cert", "audit", "lean-bridge", "demo-evidence-matrix"} for command, _, _ in keys)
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
            if detail is None or detail["state_kind"] not in {"exit_code", "json_status", "audit_evidence_tier", "migration_execution_state", "lean_bridge_state", "demo_native_chain_coverage_state"}:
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
        "lean_ci_mode_fallback_operational_lane",
        "lean_known_witness_fallback_operational_lane",
        "lean_lake_missing_environment_lane",
        "lean_manual_lemma_required_manual_routing_lane",
        "lean_no_unknown_atoms_empty_lane",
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
        "malformed_bytes_consumer_validation",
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



@pytest.mark.parametrize(
    "name,state,mechanisms,causes,reasons,scope",
    [
        (
            "lean_partial_translation_not_established",
            "partial_translation",
            ["none"],
            ["translation_incomplete"],
            {"evidence_insufficient"},
            "none",
        ),
        (
            "lean_manual_lemma_required_not_established",
            "manual_lemma_required",
            ["none"],
            ["manual_work_required"],
            {"evidence_insufficient"},
            "none",
        ),
        (
            "lean_stale_translator_not_established",
            "stale_translator",
            ["none"],
            ["stale_translator"],
            {"stale_evidence"},
            "none",
        ),
        (
            "lean_proof_unresolved_not_established",
            "lean_proof_unresolved",
            ["none"],
            ["evidence_insufficient"],
            {"evidence_insufficient"},
            "none",
        ),
    ],
)
def test_lean_theorem_rows_are_unproven_proposition_facts_not_defects_or_success(
    name: str,
    state: str,
    mechanisms: list[str],
    causes: list[str],
    reasons: set[str],
    scope: str,
) -> None:
    record = FIXTURES[name]
    row = record["row_facts"][0]
    assert row["row_role"] == "claim"
    assert row["claim_kind"] == "correctness_proposition"
    assert row["claim_outcome"] == "not_established"
    assert row["claim_outcome"] not in {"positive", "negative"}
    assert row["evidence_scope"] == scope
    assert row["production_mechanisms"] == mechanisms
    assert row["production_causes"] == causes
    assert set(row["not_established_reasons"]) == reasons
    assert row["producer_detail"]["command"] == "lean-bridge"
    assert row["producer_detail"]["state_kind"] == "lean_theorem_state"
    assert row["producer_detail"]["local_outcome"] == state
    evaluation = record["consumer_evaluation"]
    assert evaluation["independence_evaluation"] == "unavailable"
    assert evaluation["policy_disposition"] == "not_evaluated"
    assert evaluation["trust_admission"] == "not_evaluated"


@pytest.mark.parametrize(
    "name,state,execution,failures",
    [
        (
            "lean_manual_lemma_required_manual_routing_lane",
            "manual_lemma_required",
            "partial",
            ["manual_routing"],
        ),
        (
            "lean_known_witness_fallback_operational_lane",
            "known_witness_fallback",
            "completed",
            ["operational_fallback"],
        ),
        (
            "lean_lake_missing_environment_lane",
            "lake_missing",
            "operational_failure",
            ["environment", "operational_failure"],
        ),
        (
            "lean_ci_mode_fallback_operational_lane",
            "ci_mode_fallback",
            "partial",
            ["operational_fallback"],
        ),
        (
            "lean_no_unknown_atoms_empty_lane",
            "no_unknown_atoms",
            "completed",
            ["none"],
        ),
    ],
)
def test_lean_bridge_states_are_lane_facts_not_claim_rows(
    name: str,
    state: str,
    execution: str,
    failures: list[str],
) -> None:
    record = FIXTURES[name]
    assert record["row_facts"] == []
    lane = record["artifact_lane_facts"]["lanes"][0]
    assert lane["execution_state"] == execution
    assert lane["row_claim_outcome_effect"] == "none"
    assert lane["failure_classes"] == failures
    detail = lane["producer_detail"]
    assert detail["command"] == "lean-bridge"
    assert detail["state_kind"] == "lean_bridge_state"
    assert detail["local_outcome"] == state
    assert record["consumer_evaluation"]["mapping_state"] == "not_evaluated"


def test_lean_row_and_lane_state_layer_ownership_fails_closed() -> None:
    bridge_detail = deepcopy(
        FIXTURES["lean_lake_missing_environment_lane"]["artifact_lane_facts"]["lanes"][0][
            "producer_detail"
        ]
    )
    row_projection = fixture("lean_partial_translation_not_established")
    row_projection["row_facts"][0]["producer_detail"] = bridge_detail
    assert PROJECTION_VALIDATOR.is_valid(row_projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(row_projection)

    theorem_detail = deepcopy(
        FIXTURES["lean_manual_lemma_required_not_established"]["row_facts"][0][
            "producer_detail"
        ]
    )
    lane_projection = fixture("lean_manual_lemma_required_manual_routing_lane")
    lane_projection["artifact_lane_facts"]["lanes"][0]["producer_detail"] = theorem_detail
    assert PROJECTION_VALIDATOR.is_valid(lane_projection)
    with pytest.raises(AssertionError):
        validate_projection_contract(lane_projection)


def test_lean_unproven_rows_cannot_be_promoted_by_producer_completion_claims() -> None:
    for fixture_name in [
        "lean_partial_translation_not_established",
        "lean_manual_lemma_required_not_established",
    ]:
        record = fixture(fixture_name)
        row = record["row_facts"][0]
        row["producer_detail"]["detail"] += "; producer claims proof completed"
        row["claim_outcome"] = "positive"
        row["evidence_scope"] = "universal_within_declared_model"
        row["production_mechanisms"] = ["checker_adjudication"]
        row["production_causes"] = ["contract_satisfied"]
        row["not_established_reasons"] = []
        assert PROJECTION_VALIDATOR.is_valid(record)
        entry = MAPPING_BY_KEY[mapping_key(row["producer_detail"])]
        assert any(row[key] != entry["projection"][key] for key in ROW_PROJECTION_KEYS)


def test_lean_stale_translator_is_not_projected_as_defect_or_theorem_falsity() -> None:
    row = FIXTURES["lean_stale_translator_not_established"]["row_facts"][0]
    assert row["production_causes"] == ["stale_translator"]
    assert row["not_established_reasons"] == ["stale_evidence"]
    assert row["claim_outcome"] != "negative"

    mutated = fixture("lean_stale_translator_not_established")
    mutated_row = mutated["row_facts"][0]
    mutated_row["claim_outcome"] = "negative"
    mutated_row["evidence_scope"] = "finite_witness"
    mutated_row["production_mechanisms"] = ["checker_adjudication"]
    mutated_row["production_causes"] = ["solver_sat_counterexample"]
    mutated_row["not_established_reasons"] = []
    assert PROJECTION_VALIDATOR.is_valid(mutated)
    entry = MAPPING_BY_KEY[mapping_key(mutated_row["producer_detail"])]
    assert any(mutated_row[key] != entry["projection"][key] for key in ROW_PROJECTION_KEYS)


def test_lean_lake_missing_and_empty_scan_cannot_become_row_or_universal_correctness() -> None:
    lake = MAPPING_BY_KEY[("lean-bridge", "lean_bridge_state", "lake_missing")]
    empty = MAPPING_BY_KEY[("lean-bridge", "lean_bridge_state", "no_unknown_atoms")]
    assert lake["row_presence"] == "no_row_fact"
    assert empty["row_presence"] == "no_row_fact"
    assert "projection" not in lake
    assert "projection" not in empty
    assert set(lake["lane_projection"]["failure_classes"]) == {
        "environment",
        "operational_failure",
    }
    assert empty["lane_projection"] == {"execution_state": "completed", "failure_classes": ["none"]}

    for name in ["lean_lake_missing_environment_lane", "lean_no_unknown_atoms_empty_lane"]:
        assert FIXTURES[name]["row_facts"] == []
        assert all(row.get("claim_outcome") not in {"positive", "negative"} for row in FIXTURES[name]["row_facts"])


def test_lean_known_witness_fallback_is_not_live_generated_path_success() -> None:
    row = FIXTURES["lean_known_witness_fallback_not_live"]["row_facts"][0]
    assert row["claim_outcome"] == "positive"
    assert row["evidence_scope"] == "universal_within_declared_model"
    assert row["production_mechanisms"] == [
        "external_proof_bridge",
        "known_witness_fallback",
    ]
    assert row["production_causes"] == [
        "contract_satisfied",
        "known_witness_fallback",
    ]
    assert "checker_adjudication" not in row["production_mechanisms"]
    assert "solver_deduction" not in row["production_mechanisms"]
    assert "lake build validated the committed witness" in row["producer_detail"]["detail"]
    assert row["producer_detail"]["status"] == "lean_verified"
    assert row["producer_detail"]["known_witness_used"] is True
    assert row["producer_detail"]["proof_strategy"] == {
        "strategy": "known_witness_module",
        "module": "MumeiLean.StdMathAbs",
        "theorem": "abs_saturating_correct",
    }

    lane = FIXTURES["lean_known_witness_fallback_operational_lane"]["artifact_lane_facts"]["lanes"][0]
    assert lane["failure_classes"] == ["operational_fallback"]
    assert lane["producer_detail"]["local_outcome"] == "known_witness_fallback"


def test_lean_sorry_external_proof_text_and_self_certification_do_not_promote_evidence() -> None:
    unresolved = FIXTURES["lean_proof_unresolved_not_established"]
    unresolved_row = unresolved["row_facts"][0]
    unresolved_detail = unresolved_row["producer_detail"]["detail"]
    assert "sorry" in unresolved_detail
    assert "sorryAx" in unresolved_detail
    assert "external proof text" in unresolved_detail
    assert unresolved_row["claim_outcome"] == "not_established"
    assert unresolved_row["production_mechanisms"] == ["none"]
    assert unresolved_row["production_causes"] == ["evidence_insufficient"]
    assert unresolved_row["producer_detail"]["axiom_audit"] == "rejected"

    promoted = fixture("lean_proof_unresolved_not_established")
    promoted_row = promoted["row_facts"][0]
    promoted_row["claim_outcome"] = "positive"
    promoted_row["evidence_scope"] = "universal_within_declared_model"
    promoted_row["production_mechanisms"] = ["checker_adjudication"]
    promoted_row["production_causes"] = ["contract_satisfied"]
    promoted_row["not_established_reasons"] = []
    assert PROJECTION_VALIDATOR.is_valid(promoted)
    entry = MAPPING_BY_KEY[mapping_key(promoted_row["producer_detail"])]
    assert any(promoted_row[key] != entry["projection"][key] for key in ROW_PROJECTION_KEYS)

    manual = FIXTURES["lean_manual_lemma_required_not_established"]
    manual_detail = manual["row_facts"][0]["producer_detail"]["detail"]
    for producer_claim in ["independent", "fresh", "policy accepted", "trust admitted"]:
        assert producer_claim in manual_detail
    evaluation = manual["consumer_evaluation"]
    assert evaluation["independence_evaluation"] == "unavailable"
    assert evaluation["freshness_evaluation"] == "not_evaluated"
    assert evaluation["policy_disposition"] == "not_evaluated"
    assert evaluation["trust_admission"] == "not_evaluated"


def test_lean_structured_detail_is_required_for_witness_stale_and_manual_states() -> None:
    for field in ["status", "known_witness_used", "proof_strategy"]:
        record = fixture("lean_known_witness_fallback_not_live")
        record["row_facts"][0]["producer_detail"].pop(field)
        assert PROJECTION_VALIDATOR.is_valid(record)
        with pytest.raises(AssertionError):
            validate_projection_contract(record)

    witness_text_only = fixture("lean_known_witness_fallback_not_live")
    witness_text_only["row_facts"][0]["producer_detail"]["status"] = "manual_lemma_required"
    assert PROJECTION_VALIDATOR.is_valid(witness_text_only)
    with pytest.raises(AssertionError):
        validate_projection_contract(witness_text_only)

    for field in ["translator_version", "bridge_lemma_hash"]:
        record = fixture("lean_stale_translator_not_established")
        record["row_facts"][0]["producer_detail"].pop(field)
        assert PROJECTION_VALIDATOR.is_valid(record)
        with pytest.raises(AssertionError):
            validate_projection_contract(record)

    current_stale = fixture("lean_stale_translator_not_established")
    current_stale["row_facts"][0]["producer_detail"]["translator_version"] = (
        LEAN_TRANSLATOR_VERSION_CURRENT
    )
    assert PROJECTION_VALIDATOR.is_valid(current_stale)
    with pytest.raises(AssertionError):
        validate_projection_contract(current_stale)

    manual = fixture("lean_manual_lemma_required_not_established")
    manual["row_facts"][0]["producer_detail"].pop("manual_lemma_reason")
    assert PROJECTION_VALIDATOR.is_valid(manual)
    with pytest.raises(AssertionError):
        validate_projection_contract(manual)


@pytest.mark.parametrize(
    "fixture_name",
    [
        "lean_partial_translation_not_established",
        "lean_manual_lemma_required_not_established",
        "lean_stale_translator_not_established",
        "lean_proof_unresolved_not_established",
        "lean_known_witness_fallback_not_live",
    ],
)
@pytest.mark.parametrize("field", ["translator_version", "bridge_lemma_hash"])
def test_lean_theorem_rows_require_translator_contract_metadata_surface(
    fixture_name: str, field: str
) -> None:
    record = fixture(fixture_name)
    record["row_facts"][0]["producer_detail"].pop(field)
    assert PROJECTION_VALIDATOR.is_valid(record)
    with pytest.raises(AssertionError):
        validate_projection_contract(record)


def test_lean_unresolved_detail_cannot_contradict_the_unresolved_state() -> None:
    for field, value in [
        ("axiom_audit", "passed"),
        ("z3_check_result", "lean_verified"),
    ]:
        record = fixture("lean_proof_unresolved_not_established")
        record["row_facts"][0]["producer_detail"][field] = value
        assert PROJECTION_VALIDATOR.is_valid(record)
        with pytest.raises(AssertionError):
            validate_projection_contract(record)

    missing_z3 = fixture("lean_proof_unresolved_not_established")
    missing_z3["row_facts"][0]["producer_detail"].pop("z3_check_result")
    assert PROJECTION_VALIDATOR.is_valid(missing_z3)
    with pytest.raises(AssertionError):
        validate_projection_contract(missing_z3)


def test_lean_witness_positive_requires_current_contract_audit_and_exact_binding() -> None:
    mutations = [
        ("known_witness_used", False),
        ("translator_version", "mumei-lean-translator-ir-v1"),
        ("bridge_lemma_hash", "0" * 64),
        ("axiom_audit", "rejected"),
        ("z3_check_result", "unknown"),
        ("theorem_name", "different_theorem"),
        ("lean_theorem_name", "different_theorem"),
        ("lean_module", "MumeiLean.Other"),
    ]
    for field, value in mutations:
        record = fixture("lean_known_witness_fallback_not_live")
        record["row_facts"][0]["producer_detail"][field] = value
        assert PROJECTION_VALIDATOR.is_valid(record), field
        with pytest.raises(AssertionError):
            validate_projection_contract(record)

    binding_mismatch = fixture("lean_known_witness_fallback_not_live")
    binding_mismatch["row_facts"][0]["pinned_proposition"]["statement"] = (
        "a different proposition without the committed witness theorem identity"
    )
    assert PROJECTION_VALIDATOR.is_valid(binding_mismatch)
    with pytest.raises(AssertionError):
        validate_projection_contract(binding_mismatch)

    stringified = fixture("lean_known_witness_fallback_not_live")
    stringified["row_facts"][0]["producer_detail"]["proof_strategy"] = "known_witness_module"
    assert not PROJECTION_VALIDATOR.is_valid(stringified)


def test_lean_witness_cannot_be_rewritten_as_generated_live_path_success() -> None:
    record = fixture("lean_known_witness_fallback_not_live")
    row = record["row_facts"][0]
    row["production_mechanisms"] = ["checker_adjudication", "external_proof_bridge"]
    row["production_causes"] = ["contract_satisfied"]
    assert PROJECTION_VALIDATOR.is_valid(record)
    entry = MAPPING_BY_KEY[mapping_key(row["producer_detail"])]
    assert row["production_mechanisms"] != entry["projection"]["production_mechanisms"]
    assert "known_witness_fallback" not in row["production_mechanisms"]


def test_lean_witness_row_and_lane_can_coexist_without_layer_flattening() -> None:
    record = FIXTURES["lean_known_witness_fallback_row_and_lane"]
    row = record["row_facts"][0]
    lane = record["artifact_lane_facts"]["lanes"][0]
    assert row["producer_detail"]["state_kind"] == "lean_theorem_state"
    assert lane["producer_detail"]["state_kind"] == "lean_bridge_state"
    artifacts = {
        artifact["artifact_id"]: artifact
        for artifact in record["artifact_lane_facts"]["artifacts"]
    }
    assert artifacts[row["source_artifact_id"]]["schema_version"] == "mumei.lean-cert/1.0-lean"
    assert artifacts["bridge-summary"]["schema_version"] == "mumei-lean-bridge-harness/v1"
    assert row["claim_outcome"] == "positive"
    assert lane["failure_classes"] == ["operational_fallback"]
    assert lane["row_claim_outcome_effect"] == "row_facts_produced"


def test_lean_witness_lane_preserves_fallback_and_non_live_generated_path_structurally() -> None:
    lane = FIXTURES["lean_known_witness_fallback_operational_lane"]["artifact_lane_facts"]["lanes"][0]
    detail = lane["producer_detail"]
    assert lane["failure_classes"] == ["operational_fallback"]
    assert detail["known_witness_used"] is True
    assert detail["proof_strategy"]["strategy"] == "known_witness_module"
    assert detail["proof_strategy"]["module"] == "MumeiLean.StdMathAbs"
    assert detail["proof_strategy"]["theorem"] == "abs_saturating_correct"
    assert "live generated path not promoted" in detail["detail"]
    assert lane["execution_state"] == "completed"


def test_known_witness_mechanism_and_cause_cannot_leak_into_non_lean_rows() -> None:
    for field in ["production_mechanisms", "production_causes"]:
        record = fixture("verify_atom_verified")
        row = record["row_facts"][0]
        row[field] = [*row[field], "known_witness_fallback"]
        assert PROJECTION_VALIDATOR.is_valid(record)
        with pytest.raises(AssertionError):
            validate_projection_contract(record)


def test_lean_structured_detail_cannot_leak_into_non_lean_layers() -> None:
    for fixture_name, location in [
        ("verify_atom_verified", "row"),
        ("verify_summary_passed_lane", "lane"),
    ]:
        record = fixture(fixture_name)
        detail = (
            record["row_facts"][0]["producer_detail"]
            if location == "row"
            else record["artifact_lane_facts"]["lanes"][0]["producer_detail"]
        )
        detail["known_witness_used"] = True
        assert PROJECTION_VALIDATOR.is_valid(record)
        with pytest.raises(AssertionError):
            validate_projection_contract(record)


def test_lean_v1_2_content_fails_closed_for_v1_and_v1_1_consumers_and_revisions() -> None:
    with pytest.raises(AssertionError):
        validate_v1_only_consumer_versions(fixture("lean_proof_unresolved_not_established"))
    with pytest.raises(AssertionError):
        validate_v1_1_only_consumer_versions(fixture("lean_proof_unresolved_not_established"))
    with pytest.raises(AssertionError):
        validate_v1_1_only_consumer_versions(MAPPING)

    structural_v1_1 = fixture("lean_proof_unresolved_not_established")
    structural_v1_1["schema_version"] = PROJECTION_V1_1
    structural_v1_1["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1_1
    structural_v1_1["provenance"]["mapping_revision"] = CORE_MAP_V1_1
    assert PROJECTION_VALIDATOR.is_valid(structural_v1_1)
    with pytest.raises(AssertionError):
        validate_projection_contract(structural_v1_1)

    structural_registry_v1_1 = deepcopy(MAPPING)
    structural_registry_v1_1["schema_version"] = MAPPING_V1_1
    structural_registry_v1_1["shared_taxonomy_version"] = TAXONOMY_V1_1
    structural_registry_v1_1["mapping_revision"] = CORE_MAP_V1_1
    MAPPING_VALIDATOR.validate(structural_registry_v1_1)
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(structural_registry_v1_1)

    artifact_only_drift = deepcopy(MAPPING)
    artifact_only_drift["schema_version"] = MAPPING_V1_1
    artifact_only_drift["shared_taxonomy_version"] = TAXONOMY_V1_1
    artifact_only_drift["mapping_revision"] = CORE_MAP_V1_1
    artifact_only_drift["states"] = [
        state for state in artifact_only_drift["states"] if state["command"] != "lean-bridge"
    ]
    artifact_only_drift["supported_producer_artifact_schema_versions"] = [
        artifact
        for artifact in artifact_only_drift["supported_producer_artifact_schema_versions"]
        if artifact not in V1_2_PRODUCER_ARTIFACTS
    ]
    artifact_only_drift["states"][0]["producer_artifact_schema_versions"] = [
        "mumei.lean-cert/1.0-lean"
    ]
    MAPPING_VALIDATOR.validate(artifact_only_drift)
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(artifact_only_drift)

    stale_revision = fixture("lean_manual_lemma_required_not_established")
    stale_revision["provenance"]["mapping_revision"] = CORE_MAP_V1_1
    with pytest.raises(AssertionError):
        validate_projection_contract(stale_revision)

    stale_registry = deepcopy(MAPPING)
    stale_registry["mapping_revision"] = CORE_MAP_V1_1
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(stale_registry)


def test_current_schema_may_pin_older_revisions_only_for_their_legacy_subsets() -> None:
    audit_projection = fixture("audit_llm_hypothesis_composite")
    assert audit_projection["schema_version"] == PROJECTION_V1_3
    audit_projection["provenance"]["mapping_revision"] = CORE_MAP_V1_1
    validate_projection_contract(audit_projection)

    verify_projection = fixture("verify_atom_verified")
    verify_projection["provenance"]["mapping_revision"] = CORE_MAP_V1
    validate_projection_contract(verify_projection)

    lean_projection = fixture("lean_proof_unresolved_not_established")
    lean_projection["provenance"]["mapping_revision"] = CORE_MAP_V1_2
    validate_projection_contract(lean_projection)

    v1_2_subset_registry = deepcopy(MAPPING)
    v1_2_subset_registry["mapping_revision"] = CORE_MAP_V1_2
    v1_2_subset_registry["states"] = [
        state for state in v1_2_subset_registry["states"] if state["command"] != "demo-evidence-matrix"
    ]
    v1_2_subset_registry["supported_producer_artifact_schema_versions"] = [
        artifact
        for artifact in v1_2_subset_registry["supported_producer_artifact_schema_versions"]
        if artifact not in V1_3_PRODUCER_ARTIFACTS
    ]
    MAPPING_VALIDATOR.validate(v1_2_subset_registry)
    validate_mapping_version_compatibility(v1_2_subset_registry)

    v1_1_subset_registry = deepcopy(MAPPING)
    v1_1_subset_registry["mapping_revision"] = CORE_MAP_V1_1
    v1_1_subset_registry["states"] = [
        state for state in v1_1_subset_registry["states"] if state["command"] not in {"lean-bridge", "demo-evidence-matrix"}
    ]
    v1_1_subset_registry["supported_producer_artifact_schema_versions"] = [
        artifact
        for artifact in v1_1_subset_registry["supported_producer_artifact_schema_versions"]
        if artifact not in V1_2_PRODUCER_ARTIFACTS | V1_3_PRODUCER_ARTIFACTS
    ]
    MAPPING_VALIDATOR.validate(v1_1_subset_registry)
    validate_mapping_version_compatibility(v1_1_subset_registry)

    v1_subset_registry = deepcopy(v1_1_subset_registry)
    v1_subset_registry["mapping_revision"] = CORE_MAP_V1
    v1_subset_registry["states"] = [
        state for state in v1_subset_registry["states"] if state["command"] in {"verify", "verify-cert"}
    ]
    v1_subset_registry["supported_producer_artifact_schema_versions"] = sorted(V1_PRODUCER_ARTIFACTS)
    MAPPING_VALIDATOR.validate(v1_subset_registry)
    validate_mapping_version_compatibility(v1_subset_registry)


def test_lean_mapping_revision_drift_and_artifact_identity_are_fail_closed() -> None:
    drifted = fixture("lean_proof_unresolved_not_established")
    row = drifted["row_facts"][0]
    row["production_mechanisms"] = ["producer_declaration"]
    row["production_causes"] = ["evidence_insufficient"]
    assert PROJECTION_VALIDATOR.is_valid(drifted)
    entry = MAPPING_BY_KEY[mapping_key(row["producer_detail"])]
    assert any(row[key] != entry["projection"][key] for key in ROW_PROJECTION_KEYS)

    wrong_artifact = fixture("lean_partial_translation_not_established")
    wrong_artifact["artifact_lane_facts"]["artifacts"][0]["schema_version"] = (
        "mumei-lean-bridge-harness/v1"
    )
    assert PROJECTION_VALIDATOR.is_valid(wrong_artifact)
    assert not mapping_accepts_row(wrong_artifact, wrong_artifact["row_facts"][0])

    unknown_detail = fixture("lean_no_unknown_atoms_empty_lane")
    unknown_detail["artifact_lane_facts"]["lanes"][0]["producer_detail"]["local_outcome"] = (
        "empty_scan"
    )
    assert PROJECTION_VALIDATOR.is_valid(unknown_detail)
    assert mapping_key(unknown_detail["artifact_lane_facts"]["lanes"][0]["producer_detail"]) not in MAPPING_BY_KEY



def test_demo_matrix_statuses_are_registered_as_report_only_evidence_quality_rows() -> None:
    expected = {
        ("demo-evidence-matrix", "demo_matrix_cell_state", status)
        for status in sorted(DEMO_MATRIX_CELL_STATUSES)
    }
    assert expected <= set(MAPPING_BY_KEY)
    for key in expected:
        entry = MAPPING_BY_KEY[key]
        assert entry["row_presence"] == "row_fact"
        assert entry["producer_tool_name"] == "mumei-demo"
        assert entry["producer_artifact_schema_versions"] == [
            "mumei-demo.evidence-completeness-matrix/v0",
            "mumei-demo.evidence-completeness-matrix/v1",
        ]
        projection = entry["projection"]
        assert projection["row_role"] == "claim"
        assert projection["claim_kind"] == "evidence_quality_fact"
        assert projection["evidence_scope"] != "universal_within_declared_model"
        assert "solver_deduction" not in projection["production_mechanisms"]
        assert "external_proof_bridge" not in projection["production_mechanisms"]
        assert "manual_review_package" not in projection["production_mechanisms"]

    native = MAPPING_BY_KEY[
        ("demo-evidence-matrix", "demo_native_chain_coverage_state", "embedded_cross_checked")
    ]
    assert native["row_presence"] == "no_row_fact"
    assert native["lane_projection"] == {"execution_state": "completed", "failure_classes": ["none"]}
    assert "mumei.chain-coverage/v1" in native["producer_artifact_schema_versions"]


def test_demo_matrix_fixtures_preserve_quality_detail_without_consumer_promotion() -> None:
    for name in EXPECTED_FIXTURES:
        if not name.startswith("demo_matrix"):
            continue
        record = FIXTURES[name]
        assert record["provenance"]["producer_tool"]["name"] == "mumei-demo"
        evaluation = record["consumer_evaluation"]
        assert evaluation["independence_evaluation"] == "unavailable"
        assert evaluation["freshness_evaluation"] == "not_evaluated"
        assert evaluation["policy_disposition"] == "not_evaluated"
        assert evaluation["trust_admission"] == "not_evaluated"
        assert evaluation["policy_effects"] == ["none"]
        for row in record["row_facts"]:
            detail = row["producer_detail"]
            assert detail["status"] == detail["local_outcome"]
            assert detail["matrix_lane"]
            assert detail["matrix_dimension"]
            assert detail["contemporaneity"]
            assert detail["independence"]
            assert detail["detail"]

    independent = FIXTURES["demo_matrix_established_independent"]["row_facts"][0]
    assert independent["claim_outcome"] == "positive"
    assert independent["evidence_scope"] == "bounded"
    assert independent["production_mechanisms"] == ["independent_consumer_recheck"]

    finite = FIXTURES["demo_matrix_established_finite"]["row_facts"][0]
    assert finite["claim_outcome"] == "positive"
    assert finite["evidence_scope"] == "finite_observation"
    assert finite["production_mechanisms"] == ["finite_observation"]

    declared = FIXTURES["demo_matrix_producer_declared"]["row_facts"][0]
    assert declared["claim_outcome"] == "positive"
    assert declared["evidence_scope"] == "bounded"
    assert declared["production_mechanisms"] == ["static_analysis", "producer_declaration"]
    assert declared["producer_detail"]["independence"] == "producer_declared"

    historical = FIXTURES["demo_matrix_historical_reconstruction"]["row_facts"][0]
    assert historical["claim_outcome"] == "positive"
    assert historical["producer_detail"]["contemporaneity"] == "historical_reconstruction"

    assumed = FIXTURES["demo_matrix_assumed"]["row_facts"][0]
    assert assumed["claim_outcome"] == "not_established"
    assert assumed["production_causes"] == ["assumed_correspondence"]

    missing = FIXTURES["demo_matrix_not_established"]["row_facts"][0]
    unsupported = FIXTURES["demo_matrix_unsupported"]["row_facts"][0]
    assert missing["claim_outcome"] == "not_established"
    assert unsupported["claim_outcome"] == "unsupported"
    assert missing["production_causes"] != unsupported["production_causes"]
    assert missing["not_established_reasons"] != unsupported["not_established_reasons"]




def test_demo_matrix_cell_fixtures_do_not_fabricate_edge_class_fields() -> None:
    for name in EXPECTED_FIXTURES:
        if not name.startswith("demo_matrix"):
            continue
        for row in FIXTURES[name]["row_facts"]:
            detail = row["producer_detail"]
            assert detail["status"] == detail["local_outcome"]
            assert detail["contemporaneity"]
            assert detail["independence"]
            assert detail["detail"]
            assert "edge_class" not in detail

def test_demo_matrix_fixtures_pin_the_matrix_layout_version_exactly() -> None:
    for name in EXPECTED_FIXTURES:
        if not name.startswith("demo_matrix"):
            continue
        record = FIXTURES[name]
        artifact_version = record["artifact_lane_facts"]["artifacts"][0]["schema_version"]
        assert record["provenance"]["producer_artifact_schema_version"] == artifact_version
        assert record["provenance"]["producer_semantics_version"] == artifact_version

def test_demo_matrix_promotion_and_status_confusion_regressions() -> None:
    finite = fixture("demo_matrix_established_finite")
    finite["row_facts"][0]["evidence_scope"] = "universal_within_declared_model"
    assert not PROJECTION_VALIDATOR.is_valid(finite)

    independent = fixture("demo_matrix_established_independent")
    independent["row_facts"][0]["claim_kind"] = "correctness_proposition"
    assert PROJECTION_VALIDATOR.is_valid(independent)
    independent_entry = MAPPING_BY_KEY[mapping_key(independent["row_facts"][0]["producer_detail"])]
    assert independent["row_facts"][0]["claim_kind"] != independent_entry["projection"]["claim_kind"]

    declared = fixture("demo_matrix_producer_declared")
    declared_row = declared["row_facts"][0]
    declared_row["production_mechanisms"] = ["independent_consumer_recheck"]
    assert PROJECTION_VALIDATOR.is_valid(declared)
    entry = MAPPING_BY_KEY[mapping_key(declared_row["producer_detail"])]
    assert declared_row["production_mechanisms"] != entry["projection"]["production_mechanisms"]

    historical = fixture("demo_matrix_historical_reconstruction")
    historical["row_facts"][0]["producer_detail"]["contemporaneity"] = "contemporaneous"
    assert PROJECTION_VALIDATOR.is_valid(historical)
    with pytest.raises(AssertionError):
        validate_projection_contract(historical)

    assumed = fixture("demo_matrix_assumed")
    assumed_row = assumed["row_facts"][0]
    assumed_row["claim_outcome"] = "positive"
    assumed_row["evidence_scope"] = "universal_within_declared_model"
    assumed_row["production_mechanisms"] = ["solver_deduction"]
    assumed_row["production_causes"] = ["contract_satisfied"]
    assumed_row["not_established_reasons"] = []
    assert PROJECTION_VALIDATOR.is_valid(assumed)
    entry = MAPPING_BY_KEY[mapping_key(assumed_row["producer_detail"])]
    assert any(assumed_row[key] != entry["projection"][key] for key in ROW_PROJECTION_KEYS)

    for source, target in [("demo_matrix_not_established", "unsupported"), ("demo_matrix_unsupported", "not_established")]:
        record = fixture(source)
        record["row_facts"][0]["producer_detail"]["local_outcome"] = target
        assert PROJECTION_VALIDATOR.is_valid(record)
        with pytest.raises(AssertionError):
            validate_projection_contract(record)

    false_independent = fixture("demo_matrix_established_independent")
    false_independent["row_facts"][0]["producer_detail"]["independence"] = "producer_declared"
    assert PROJECTION_VALIDATOR.is_valid(false_independent)
    with pytest.raises(AssertionError):
        validate_projection_contract(false_independent)

    false_not_established = fixture("demo_matrix_not_established")
    false_not_established["row_facts"][0]["producer_detail"]["contemporaneity"] = "contemporaneous"
    assert PROJECTION_VALIDATOR.is_valid(false_not_established)
    with pytest.raises(AssertionError):
        validate_projection_contract(false_not_established)

    false_historical = fixture("demo_matrix_historical_reconstruction")
    false_historical["row_facts"][0]["producer_detail"]["independence"] = "independent"
    assert PROJECTION_VALIDATOR.is_valid(false_historical)
    with pytest.raises(AssertionError):
        validate_projection_contract(false_historical)


def test_demo_matrix_v1_native_coverage_is_explicit_and_not_coerced() -> None:
    record = FIXTURES["demo_matrix_v1_native_chain_coverage"]
    row = record["row_facts"][0]
    artifacts = record["artifact_lane_facts"]["artifacts"]
    assert record["artifact_lane_facts"]["artifacts"][0]["schema_version"] == "mumei-demo.evidence-completeness-matrix/v1"
    assert {artifact["schema_version"] for artifact in artifacts} == {
        "mumei-demo.evidence-completeness-matrix/v1",
        "mumei.chain-coverage/v1",
    }
    lane_detail = record["artifact_lane_facts"]["lanes"][0]["producer_detail"]
    assert lane_detail["state_kind"] == "demo_native_chain_coverage_state"
    assert lane_detail["native_chain_coverage_schema_version"] == "mumei.chain-coverage/v1"
    assert lane_detail["native_chain_coverage_sha256"]
    assert lane_detail["native_bundle_build_id"]
    assert "no matrix cell upgraded" in lane_detail["detail"]

    missing_lane_fact = deepcopy(record)
    del missing_lane_fact["artifact_lane_facts"]["lanes"][0]["producer_detail"]
    assert PROJECTION_VALIDATOR.is_valid(missing_lane_fact)
    with pytest.raises(AssertionError):
        validate_projection_contract(missing_lane_fact)

    coerced = deepcopy(record)
    coerced["artifact_lane_facts"]["artifacts"][0]["schema_version"] = (
        "mumei-demo.evidence-completeness-matrix/v0"
    )
    assert PROJECTION_VALIDATOR.is_valid(coerced)
    with pytest.raises(AssertionError):
        validate_projection_contract(coerced)

    missing_embedded_artifact = deepcopy(record)
    missing_embedded_artifact["artifact_lane_facts"]["artifacts"] = [
        artifact
        for artifact in missing_embedded_artifact["artifact_lane_facts"]["artifacts"]
        if artifact["schema_version"] != "mumei.chain-coverage/v1"
    ]
    assert PROJECTION_VALIDATOR.is_valid(missing_embedded_artifact)
    with pytest.raises(AssertionError):
        validate_projection_contract(missing_embedded_artifact)

    digest_mismatch = deepcopy(record)
    for artifact in digest_mismatch["artifact_lane_facts"]["artifacts"]:
        if artifact["schema_version"] == "mumei.chain-coverage/v1":
            artifact["sha256"] = "e" * 64
    assert PROJECTION_VALIDATOR.is_valid(digest_mismatch)
    with pytest.raises(AssertionError):
        validate_projection_contract(digest_mismatch)

    v0_with_native = fixture("demo_matrix_producer_declared")
    v0_with_native["artifact_lane_facts"]["artifacts"].append(
        {
            "artifact_id": "embedded-chain-coverage",
            "expected": True,
            "state": "present",
            "sha256": "c" * 64,
            "schema_version": "mumei.chain-coverage/v1",
        }
    )
    v0_with_native["artifact_lane_facts"]["lanes"][0]["producer_detail"] = deepcopy(
        record["artifact_lane_facts"]["lanes"][0]["producer_detail"]
    )
    assert PROJECTION_VALIDATOR.is_valid(v0_with_native)
    with pytest.raises(AssertionError):
        validate_projection_contract(v0_with_native)


def test_demo_matrix_layer_mixing_unknown_detail_drift_and_self_certification_fail_closed() -> None:
    native_in_row = fixture("demo_matrix_established_independent")
    native_in_row["row_facts"][0]["producer_detail"] = deepcopy(
        FIXTURES["demo_matrix_v1_native_chain_coverage"]["artifact_lane_facts"]["lanes"][0][
            "producer_detail"
        ]
    )
    assert PROJECTION_VALIDATOR.is_valid(native_in_row)
    with pytest.raises(AssertionError):
        validate_projection_contract(native_in_row)

    cell_in_lane = fixture("demo_matrix_v1_native_chain_coverage")
    cell_in_lane["artifact_lane_facts"]["lanes"][0]["producer_detail"] = deepcopy(
        cell_in_lane["row_facts"][0]["producer_detail"]
    )
    assert PROJECTION_VALIDATOR.is_valid(cell_in_lane)
    with pytest.raises(AssertionError):
        validate_projection_contract(cell_in_lane)

    unknown = fixture("demo_matrix_established_independent")
    unknown["row_facts"][0]["producer_detail"]["local_outcome"] = "established_semantically"
    assert PROJECTION_VALIDATOR.is_valid(unknown)
    assert not mapping_accepts_row(unknown, unknown["row_facts"][0])

    unknown_dimension = fixture("demo_matrix_established_independent")
    unknown_dimension["row_facts"][0]["producer_detail"]["matrix_dimension"] = "future_dimension"
    assert not PROJECTION_VALIDATOR.is_valid(unknown_dimension)

    unknown_lane = fixture("demo_matrix_established_independent")
    unknown_lane["row_facts"][0]["producer_detail"]["matrix_lane"] = "future_lane"
    assert not PROJECTION_VALIDATOR.is_valid(unknown_lane)

    unsupported_version = fixture("demo_matrix_established_independent")
    unsupported_version["artifact_lane_facts"]["artifacts"][0]["schema_version"] = (
        "mumei-demo.evidence-completeness-matrix/v99"
    )
    assert PROJECTION_VALIDATOR.is_valid(unsupported_version)
    assert not mapping_accepts_row(unsupported_version, unsupported_version["row_facts"][0])

    drifted = fixture("demo_matrix_producer_declared")
    drifted["row_facts"][0]["production_mechanisms"] = ["independent_consumer_recheck"]
    assert PROJECTION_VALIDATOR.is_valid(drifted)
    entry = MAPPING_BY_KEY[mapping_key(drifted["row_facts"][0]["producer_detail"])]
    assert any(
        drifted["row_facts"][0][key] != entry["projection"][key]
        for key in ROW_PROJECTION_KEYS
    )

    self_certified = fixture("demo_matrix_producer_declared")
    detail = self_certified["row_facts"][0]["producer_detail"]
    detail["detail"] += "; producer declares independence, freshness, policy acceptance, and trust admission"
    validate_projection_contract(self_certified)
    evaluation = self_certified["consumer_evaluation"]
    assert evaluation["independence_evaluation"] == "unavailable"
    assert evaluation["freshness_evaluation"] == "not_evaluated"
    assert evaluation["policy_disposition"] == "not_evaluated"
    assert evaluation["trust_admission"] == "not_evaluated"


def test_demo_v1_3_content_fails_closed_for_older_consumers_and_revisions() -> None:
    for validator in [
        validate_v1_only_consumer_versions,
        validate_v1_1_only_consumer_versions,
        validate_v1_2_only_consumer_versions,
    ]:
        with pytest.raises(AssertionError):
            validator(fixture("demo_matrix_established_independent"))
        with pytest.raises(AssertionError):
            validator(MAPPING)

    structural_v1_2 = fixture("demo_matrix_established_independent")
    structural_v1_2["schema_version"] = PROJECTION_V1_2
    structural_v1_2["provenance"]["shared_taxonomy_version"] = TAXONOMY_V1_2
    structural_v1_2["provenance"]["mapping_revision"] = CORE_MAP_V1_2
    assert PROJECTION_VALIDATOR.is_valid(structural_v1_2)
    with pytest.raises(AssertionError):
        validate_projection_contract(structural_v1_2)

    structural_registry_v1_2 = deepcopy(MAPPING)
    structural_registry_v1_2["schema_version"] = MAPPING_V1_2
    structural_registry_v1_2["shared_taxonomy_version"] = TAXONOMY_V1_2
    structural_registry_v1_2["mapping_revision"] = CORE_MAP_V1_2
    MAPPING_VALIDATOR.validate(structural_registry_v1_2)
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(structural_registry_v1_2)

    stale_revision = fixture("demo_matrix_established_independent")
    stale_revision["provenance"]["mapping_revision"] = CORE_MAP_V1_2
    assert PROJECTION_VALIDATOR.is_valid(stale_revision)
    with pytest.raises(AssertionError):
        validate_projection_contract(stale_revision)

    stale_registry = deepcopy(MAPPING)
    stale_registry["mapping_revision"] = CORE_MAP_V1_2
    with pytest.raises(AssertionError):
        validate_mapping_version_compatibility(stale_registry)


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
        "lean_theorem_state",
        "lean_bridge_state",
        "manual_work_required",
        "translation_incomplete",
        "known_witness_fallback",
        "not universal correctness evidence",
        "never live generated-path success",
        "mumei.core-outcome-map/v1.3",
        "demo_matrix_cell_state",
        "demo_native_chain_coverage_state",
        "evidence_quality_fact",
        "native_chain_coverage",
        "never coerced to v0",
        "business approval",
        "human-review automation",
        "not_established`/`unsupported` are terminal absence classes",
    ]:
        assert phrase in text
