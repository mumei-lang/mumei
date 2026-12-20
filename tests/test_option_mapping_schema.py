"""Representation and drift gates for the #1827 slice-1 option taxonomy."""

from __future__ import annotations

import json
import re
import subprocess
import sys
from copy import deepcopy
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

import generate_option_surface_mapping as generation
import jsonschema
import validate_option_mapping as validation

ROOT = Path(__file__).resolve().parents[1]
TAXONOMY = json.loads((ROOT / "conformance/option-taxonomy.v1.json").read_text())
CONTRACT = json.loads((ROOT / "conformance/capability-contract.v1.json").read_text())
MAPPING = json.loads(
    (ROOT / "inventory/mumei-option-surface-mapping.v1.json").read_text()
)
ANNOTATIONS = json.loads(
    (ROOT / "inventory/mumei-option-annotations.v1.json").read_text()
)
CLAP = json.loads((ROOT / "inventory/mumei-clap-surfaces.json").read_text())
FIXTURES = json.loads(
    (ROOT / "tests/fixtures/option-mapping/conditional-applicability.json").read_text()
)
ROWS = {row["canonical_id"]: row for row in MAPPING["surfaces"]}


def test_mcp_parameter_parser_preserves_nested_defaults_and_annotations() -> None:
    signature = (
        "source_code: str, options: dict[str, list[int]] = {'x': [1, 2]}, "
        "label: str = 'a,b'"
    )
    parameters = generation.split_parameters(signature)
    assert [parameter["name"] for parameter in parameters] == [
        "source_code",
        "options",
        "label",
    ]
    assert parameters[1]["annotation"] == "dict[str, list[int]]"
    assert parameters[1]["default"] is not None
    assert "," in parameters[1]["default"]
    assert parameters[2]["default"] == "'a,b'"


def test_env_registry_string_unescape_preserves_unicode_and_escapes() -> None:
    assert generation._unescape_rust_string(r"caf\u{e9}\n") == "café\n"
    assert generation._unescape_rust_string(r"line\x21") == "line!"


def test_capability_evidence_artifacts_must_be_outputs() -> None:
    bad = deepcopy(CONTRACT)
    bad["capabilities"][0]["evidence_artifacts"].append("not_an_output")
    schema = json.loads((ROOT / "schema/capability-contract.schema.json").read_text())
    assert (
        "malformed_mapping:capability_contract:evidence_artifact_not_output"
        in validation.validate_capability_contract(bad, schema, TAXONOMY)
    )


def test_certificate_provenance_and_trust_admission_surfaces_are_not_generic() -> None:
    provenance_envs = [
        "MUMEI_SOLVER_CONFIG_FINGERPRINT",
        "MUMEI_SOLVER_CACHE_KEY",
        "MUMEI_SOLVER_PROCESS_START_TIME",
        "MUMEI_GENERATION_ID",
        "MUMEI_CANCEL_REASON",
        "MUMEI_SEMANTIC_DRIFT_DETECTED",
        "MUMEI_INTENT_PROMPT_HASH",
        "MUMEI_SPEC_TRACEABILITY_SCORE",
        "MUMEI_MANUAL_REVIEW_REQUIRED",
    ]
    for name in provenance_envs:
        row = ROWS["mumei.env." + name]
        assert row["effect_facets"] != ["operational.general"]
        assert row["applicability"]["state"] == "conditionally_applicable"
        assert "producer_recorded" in row["provenance_kinds"]
        assert "integration_provenance" in row["evidence_identity_roles"]
    assert (
        "cache_or_reuse_identity"
        in ROWS["mumei.env.MUMEI_SOLVER_CONFIG_FINGERPRINT"]["evidence_identity_roles"]
    )
    assert (
        "cache_or_reuse_identity"
        in ROWS["mumei.env.MUMEI_SOLVER_CACHE_KEY"]["evidence_identity_roles"]
    )
    for canonical_id in [
        "mumei.env.MUMEI_SOLVER_CONFIG_FINGERPRINT",
        "mumei.env.MUMEI_SOLVER_CACHE_KEY",
    ]:
        row = ROWS[canonical_id]
        assert "cache_reuse.orchestration_result_cache" in row["effect_facets"]
        assert "integration_injection.provenance_metadata" in row["effect_facets"]
        assert "cache_reuse.verification_cache_scope" not in row["effect_facets"]
        assert (
            "does not control the child project verification cache"
            in row["applicability"]["condition"]
        )

    trust_rows = [
        "mumei.env.MUMEI_ALLOW_UNTESTED_Z3",
        "mumei.env.MUMEI_PROOF_BUNDLE",
        "mumei.cli.native_bundle.recheck_machine_tv.independent_semantics",
        "mumei.cli.native_bundle.recheck_object_acceptance.expected_producer_key",
        "mumei.cli.native_bundle.recheck_object_acceptance.reference_time",
        "mumei.cli.native_bundle.recheck_object_acceptance.min_revocation_version",
        "mumei.cli.claims.cert",
        "mumei.cli.claims.allow_lean_verified",
        "mumei.cli.claims.require_evidence_acceptance",
        "mumei.cli.charter.check.cert",
        "mumei.cli.charter.check.allow_lean_verified",
    ]
    for canonical_id in trust_rows:
        assert ROWS[canonical_id]["effect_facets"] != ["operational.general"], (
            canonical_id
        )
    assert (
        "trust_admission.evidence_freshness"
        in ROWS["mumei.cli.native_bundle.recheck_object_acceptance.reference_time"][
            "effect_facets"
        ]
    )
    assert (
        "additional_assurance.machine_tv_independent_semantics"
        in ROWS["mumei.cli.native_bundle.recheck_machine_tv.independent_semantics"][
            "effect_facets"
        ]
    )


def test_import_reuse_facets_are_bound_to_import_evidence_surfaces() -> None:
    proof_bundle = ROWS["mumei.env.MUMEI_PROOF_BUNDLE"]
    assert "cache_reuse.import_reuse" in proof_bundle["effect_facets"]
    assert "trust_admission.import_reuse" in proof_bundle["effect_facets"]
    assert "cache_or_reuse_identity" in proof_bundle["evidence_identity_roles"]

    for canonical_id in [
        "mumei.cli.verify.strict_imports",
        "mumei.cli.build.strict_imports",
    ]:
        assert "trust_admission.import_reuse" in ROWS[canonical_id]["effect_facets"]
        assert "cache_reuse.import_reuse" not in ROWS[canonical_id]["effect_facets"]


def test_runtime_slice_controlled_vocabulary_and_stage_lanes_exist() -> None:
    facets = {facet["facet_id"] for facet in TAXONOMY["effect_facets"]}
    for facet in [
        "cache_reuse.orchestration_result_cache",
        "solver_resource.worker_memory",
        "cache_reuse.import_reuse",
        "trust_admission.import_reuse",
        "consumer_policy.runtime_policy",
    ]:
        assert facet in facets
    lanes = {
        binding["execution_lane_instance_id"]: binding
        for binding in CONTRACT["lane_bindings"]
    }
    for lane in [
        "verify-project-cache",
        "verify-proof-store",
        "verify-import-reuse",
        "verify-query-cache",
        "mcp-orchestration-parent",
    ]:
        assert lanes[lane]["capability_id"] == "verify_contract"
        assert lanes[lane]["binding_kind"] == "stage"


def test_mcp_orchestration_cache_timeout_and_task_provenance_are_precise() -> None:
    cache = ROWS["mumei.mcp.verify_with_orchestration.enable_cache"]
    assert cache["effect_facets"] == ["cache_reuse.orchestration_result_cache"]
    assert cache["provenance_kinds"] == ["explicit_mcp", "default"]
    assert cache["value_shape"]["default"] == "True"

    timeout = ROWS["mumei.mcp.verify_with_orchestration.timeout_ms"]
    assert timeout["effect_facets"] == [
        "solver_resource.timeout",
        "solver_resource.external_tool_timeout",
    ]
    assert timeout["provenance_kinds"] == ["explicit_mcp", "default"]
    assert timeout["value_shape"]["default"] == "30000"
    assert "wall-clock" in timeout["applicability"]["condition"]

    task = ROWS["mumei.mcp.verify_with_orchestration.task_id"]
    assert task["provenance_kinds"] == [
        "explicit_mcp",
        "derived",
        "producer_recorded",
    ]
    assert task["value_shape"]["default"] == "None"

    for name in [
        "MUMEI_INTENT_PROMPT_HASH",
        "MUMEI_ARTIFACT_PATHS",
        "MUMEI_HARNESS_CONTRACT",
    ]:
        assert "integration_injection" in ROWS["mumei.env." + name]["provenance_kinds"]


def test_proof_cache_static_lane_mismatch_is_conditional_not_unconditional() -> None:
    row = ROWS["mumei.config.proof.cache"]
    applicability = row["applicability"]
    assert applicability["state"] == "conditionally_applicable"
    assert applicability["applicable_capabilities"] == ["build_artifact"]
    assert applicability["not_applicable_capabilities"] == ["verify_contract"]
    cases = {case["case_id"]: case for case in FIXTURES["cases"]}
    assert (
        cases["proof_cache_config_build_is_applicable"]["expected_applicability_state"]
        == "applicable"
    )
    assert (
        cases["proof_cache_config_verify_is_not_applicable_currently"][
            "expected_applicability_state"
        ]
        == "not_applicable"
    )


def test_closed_contracts_validate_cleanly() -> None:
    assert validation.validate_all(ROOT) == []


def test_generated_mapping_and_human_projection_are_current() -> None:
    result = subprocess.run(
        [sys.executable, "scripts/generate_option_surface_mapping.py", "--check"],
        cwd=ROOT,
        text=True,
        capture_output=True,
        check=False,
    )
    assert result.returncode == 0, result.stderr + result.stdout
    human = (ROOT / "docs/OPTION_SURFACE_MAPPING.md").read_text()
    assert "inventory/mumei-option-surface-mapping.v1.json" in human
    assert "not runtime effective configuration evidence" in human


def test_external_check_claim_mapping_is_reporting_only() -> None:
    row = ROWS["mumei.cli.claims.external_check_claim"]
    assert row["spelling"] == "--external-check-claim"
    assert row["command_path"] == "claims"
    assert set(row["effect_facets"]) == {
        "integration_injection.provenance_metadata",
        "execution_behavior.filesystem_read",
    }
    assert set(row["evidence_identity_roles"]) == {
        "integration_provenance",
        "execution_behavior",
    }


def test_inventory_matches_generated_clap_truth_without_count_hardcoding() -> None:
    expected_commands = len(CLAP["commands"])
    expected_arguments = sum(len(command["arguments"]) for command in CLAP["commands"])
    cli_rows = [
        row
        for row in MAPPING["surfaces"]
        if row["source"]["kind"] == "clap_introspection"
    ]
    assert (
        len([row for row in cli_rows if row["surface_kind"] == "cli_command"])
        == expected_commands
    )
    assert (
        len(
            [
                row
                for row in cli_rows
                if row["surface_kind"] in {"cli_option", "cli_positional"}
            ]
        )
        == expected_arguments
    )
    assert (
        len(
            [
                row
                for row in MAPPING["surfaces"]
                if row["surface_kind"] == "environment_variable"
            ]
        )
        > 0
    )
    assert (
        len([row for row in MAPPING["surfaces"] if row["surface_kind"] == "mcp_tool"])
        > 0
    )
    assert (
        len([row for row in MAPPING["surfaces"] if row["surface_kind"] == "config_key"])
        > 0
    )


def test_env_mcp_and_config_rows_cover_source_truth() -> None:
    env_source = (ROOT / "src/env_registry.rs").read_text()
    registry_start = env_source.index("pub(crate) const ENV_VARS")
    registry_end = env_source.index("\n];", registry_start)
    env_names = set(
        re.findall(r'name:\s*"([A-Z0-9_]+)"', env_source[registry_start:registry_end])
    )
    assert env_names
    assert env_names == {
        row["spelling"]
        for row in MAPPING["surfaces"]
        if row["surface_kind"] == "environment_variable"
    }

    mcp_source = (ROOT / "mcp_server.py").read_text()
    tools = set(re.findall(r"@mcp\.tool\(\)\s*(?:async\s+)?def\s+(\w+)", mcp_source))
    assert tools == {
        row["spelling"]
        for row in MAPPING["surfaces"]
        if row["surface_kind"] == "mcp_tool"
    }

    config_rows = {
        row["spelling"]
        for row in MAPPING["surfaces"]
        if row["surface_kind"] == "config_key"
    }
    assert {
        "package.name",
        "build.verify",
        "proof.timeout_ms",
        "verify.profile",
        "dependencies.*.path",
    } <= config_rows
    assert "mumei.config.dependencies.dynamic.path" in ROWS


def test_every_visible_clap_command_and_argument_is_inventoried() -> None:
    for command in CLAP["commands"]:
        command_id = (
            "mumei.cli.root"
            if not command["path"]
            else "mumei.cli." + command["path"].replace(" ", ".").replace("-", "_")
        )
        assert command_id in ROWS
        for arg in command["arguments"]:
            assert f"{command_id}.{arg['id']}" in ROWS


def test_negative_regression_fixture_matrix_is_closed_and_explicit() -> None:
    fixture = json.loads(
        (ROOT / "tests/fixtures/option-mapping/negative-regressions.json").read_text()
    )
    required = {
        "unknown_effect_facet",
        "unknown_capability",
        "malformed_mapping",
        "unmapped_evidence_affecting_surface",
        "unknown_canonical_id_resolution",
        "withdrawn_canonical_id_resolution",
        "unsupported_taxonomy_schema_version",
        "unsupported_capability_contract_schema_version",
    }
    cases = {case["case_id"]: case for case in fixture["cases"]}
    assert required <= set(cases)
    for case in fixture["cases"]:
        assert case.get("expected_error") or case.get("expected_error_prefix")
    assert cases["unknown_effect_facet"]["expected_error"] == "unknown_effect_facet"
    assert cases["unknown_capability"]["expected_error"] == "unknown_capability_id"
    assert (
        cases["unknown_canonical_id_resolution"]["expected_error"]
        == "unknown_canonical_id"
    )
    assert (
        cases["withdrawn_canonical_id_resolution"]["expected_error"]
        == "withdrawn_canonical_id"
    )


def test_runtime_slice_interface_uses_exact_controlled_state_names() -> None:
    assert "internal_propagation" in {
        item["id"] for item in TAXONOMY["provenance_kinds"]
    }
    assert "resolved" in {item["id"] for item in TAXONOMY["resolution_states"]}
    assert "not_evaluated" in {item["id"] for item in TAXONOMY["applicability_states"]}
    assert "feature_not_executed" in {
        item["id"] for item in TAXONOMY["applicability_states"]
    }


def test_negative_fixture_mutations_produce_their_declared_fail_closed_errors() -> None:
    fixture = json.loads(
        (ROOT / "tests/fixtures/option-mapping/negative-regressions.json").read_text()
    )

    def apply_mutation(mapping, case):
        mutation = case["mutation"]
        first = mapping["surfaces"][0]
        if mutation == "replace_first_surface_effect_facets":
            first["effect_facets"] = [case["unknown_value"]]
        elif mutation == "replace_first_surface_capabilities":
            first["capabilities"] = [case["unknown_value"]]
        elif mutation == "replace_first_surface_applicability_state":
            first["applicability"]["state"] = case["unknown_value"]
        elif mutation == "replace_first_surface_inventory_state":
            first["inventory_state"] = case["unknown_value"]
        elif mutation == "mark_first_surface_out_of_scope_without_reason":
            first["inventory_state"] = "out_of_scope"
        elif mutation == "replace_first_surface_provenance_kinds":
            first["provenance_kinds"] = [case["unknown_value"]]
        elif mutation == "replace_first_surface_kind":
            first["surface_kind"] = case["unknown_value"]
        elif mutation == "add_first_surface_unknown_property":
            first["unexpected"] = True
        elif mutation == "semantic_role_with_operational_only_facet":
            first["evidence_identity_roles"] = ["semantic_mode"]
            first["effect_facets"] = ["operational.general"]
        else:
            raise AssertionError(f"unimplemented negative fixture mutation: {mutation}")

    for case in fixture["cases"]:
        if "mutation" not in case:
            continue
        errors = _mapping_errors(
            lambda mapping, case=case: apply_mutation(mapping, case)
        )
        if "expected_error" in case:
            assert case["expected_error"] in errors
        else:
            assert any(
                error.startswith(case["expected_error_prefix"]) for error in errors
            )


def test_alias_compatibility_projection_is_checked_against_rows() -> None:
    def alias_error(mutate):
        bad = deepcopy(MAPPING)
        mutate(bad["canonical_id_compatibility"]["aliases"][-1])
        schema = json.loads(
            (ROOT / "schema/option-surface-mapping.schema.json").read_text()
        )
        return validation.validate_mapping(bad, schema, TAXONOMY, CONTRACT)

    assert "malformed_mapping:compatibility:canonical_spelling_mismatch" in alias_error(
        lambda alias: alias.update(canonical_spelling="--out")
    )
    assert "malformed_mapping:compatibility:alias_spelling_mismatch" in alias_error(
        lambda alias: alias["alias_spellings"].append("--missing")
    )
    assert (
        "malformed_mapping:compatibility:canonical_spelling_repeated_as_alias"
        in alias_error(lambda alias: alias["alias_spellings"].append("--output"))
    )


def test_output_out_alias_is_one_canonical_identity() -> None:
    row = ROWS["mumei.cli.verify.output"]
    assert row["spelling"] == "--output"
    assert "--out" in row["surface_spellings"]
    assert "--out" in row["aliases"]
    assert (
        len([r for r in MAPPING["surfaces"] if "--out" in r["surface_spellings"]]) == 1
    )
    aliases = MAPPING["canonical_id_compatibility"]["aliases"]
    entry = next(
        item for item in aliases if item["canonical_id"] == "mumei.cli.verify.output"
    )
    assert entry["alias_spellings"] == ["--out"]


def test_escalate_lean_composite_effect_is_not_flattened() -> None:
    row = ROWS["mumei.cli.verify.escalate_lean"]
    assert len(row["effect_facets"]) >= 3
    assert "trust_admission.external_proof_bridge" in row["effect_facets"]
    assert "execution_behavior.external_tool_invocation" in row["effect_facets"]
    assert "artifact_output.evidence_emission" in row["effect_facets"]


def test_conditional_and_negative_fixture_files_match_their_closed_schemas() -> None:
    pairs = [
        (
            "schema/option-applicability-fixtures.schema.json",
            "tests/fixtures/option-mapping/conditional-applicability.json",
        ),
        (
            "schema/option-mapping-negative-fixtures.schema.json",
            "tests/fixtures/option-mapping/negative-regressions.json",
        ),
    ]
    for schema_path, fixture_path in pairs:
        jsonschema.Draft202012Validator(
            json.loads((ROOT / schema_path).read_text())
        ).validate(json.loads((ROOT / fixture_path).read_text()))


def test_conditional_applicability_fixture_cases_cross_reference_mapping() -> None:
    assert FIXTURES["schema_version"] == "mumei.option-applicability-fixtures/v1"
    assert len(FIXTURES["cases"]) >= 8
    for case in FIXTURES["cases"]:
        row, error = validation.canonical_row(MAPPING, case["canonical_id"])
        assert error is None
        assert row is not None
        assert case["capability_id"] in {
            cap["capability_id"] for cap in CONTRACT["capabilities"]
        }
        assert case["execution_lane_instance_id"] in {
            binding["execution_lane_instance_id"]
            for binding in CONTRACT["lane_bindings"]
        }
        assert case["surface_input_state"] in {
            item["id"] for item in TAXONOMY["resolution_states"]
        }
        assert case["provenance_kind"] in {
            item["id"] for item in TAXONOMY["provenance_kinds"]
        }
        if "expansion_provenance_kind" in case:
            assert case["expansion_provenance_kind"] in {
                item["id"] for item in TAXONOMY["provenance_kinds"]
            }
        if case["expected_applicability_state"] == "not_applicable":
            lane_ref = case.get(
                "surface_ref",
                "mumei.cli." + case["execution_lane_instance_id"].replace("-", "_"),
            )
            assert case["capability_id"] in row["applicability"][
                "not_applicable_capabilities"
            ] or lane_ref in row["applicability"].get("not_applicable_surface_refs", [])
        elif case["case_id"] != "output_and_out_are_same_canonical_option":
            assert (
                case["capability_id"] in row["applicability"]["applicable_capabilities"]
            )


def test_required_conditional_cases_are_explicit() -> None:
    cases = {case["case_id"]: case for case in FIXTURES["cases"]}
    vacuity = cases["vacuity_env_set_during_verify_is_not_applicable"]
    assert vacuity["expected_applicability_state"] == "not_applicable"
    assert vacuity["expected_evidence_effect"] == "none_because_not_applicable"
    bounded = cases["bounded_aggregates_chain_coverage_is_applicable"]
    assert bounded["execution_lane_instance_id"] == "native-bundle-chain-coverage"
    assert bounded["expected_applicability_state"] == "applicable"
    unrelated = cases["bounded_aggregates_verify_is_not_applicable"]
    assert unrelated["expected_evidence_effect"] == "none_because_not_applicable"
    machine_tv = cases["bounded_aggregates_machine_tv_recheck_is_not_applicable"]
    assert machine_tv["expected_applicability_state"] == "not_applicable"
    env_row = ROWS["mumei.env.MUMEI_ENABLE_BOUNDED_AGGREGATES"]
    assert (
        "mumei.cli.native_bundle.chain_coverage"
        in env_row["applicability"]["applicable_surface_refs"]
    )
    assert (
        "mumei.cli.native_bundle.recheck_machine_tv"
        in env_row["applicability"]["not_applicable_surface_refs"]
    )
    overflow = cases["fixed_width_overflow_conditional_on_fixed_width_arithmetic"]
    assert overflow["expected_applicability_state"] == "conditionally_applicable"
    assert "fixed-width" in overflow["rationale"]
    assert "strict_profile_expansion_provenance" in cases
    assert "audit_profile_expansion_provenance" in cases
    profile = ROWS["mumei.cli.verify.profile"]["profile_expansions"]
    assert profile["strict"] == [
        "mumei.cli.verify.strict_imports",
        "mumei.cli.verify.strict_array_types",
        "mumei.cli.verify.warn_fragment",
    ]
    assert profile["audit"] == profile["strict"] + [
        "mumei.cli.verify.warn_untyped_arrays",
        "mumei.cli.verify.enable_vacuity_check",
        "mumei.cli.verify.detect_loops",
    ]


def test_profile_expansion_targets_carry_profile_expansion_provenance() -> None:
    expansions = ROWS["mumei.cli.verify.profile"]["profile_expansions"]
    for expanded_ids in expansions.values():
        for canonical_id in expanded_ids:
            assert "profile_expansion" in ROWS[canonical_id]["provenance_kinds"]


def test_runtime_slice_canonical_ids_exist() -> None:
    required = {
        "mumei.cli.verify.bitvec_i64",
        "mumei.cli.verify.ieee754_f64",
        "mumei.cli.verify.check_i64_overflow",
        "mumei.cli.verify.enable_vacuity_check",
        "mumei.cli.verify.strict_imports",
        "mumei.cli.verify.allow_lean_verified",
        "mumei.cli.verify.solver_timeout",
        "mumei.cli.verify.cache_scope",
        "mumei.cli.verify.proof_store",
        "mumei.cli.verify.profile",
        "mumei.cli.verify.task_id",
        "mumei.cli.verify.harness_contract",
        "mumei.env.MUMEI_VERIFICATION_TIMEOUT_MS",
        "mumei.env.MUMEI_ENABLE_BOUNDED_AGGREGATES",
        "mumei.config.proof.timeout_ms",
        "mumei.config.proof.cache",
        "mumei.config.verify.profile",
    }
    assert required <= set(ROWS)
    assert (
        "semantic_mode"
        in ROWS["mumei.cli.verify.bitvec_i64"]["evidence_identity_roles"]
    )
    assert (
        "semantic_mode"
        in ROWS["mumei.cli.verify.ieee754_f64"]["evidence_identity_roles"]
    )


def test_lane_instance_ids_are_bound_without_renaming_existing_1826_ids() -> None:
    bindings = {
        row["execution_lane_instance_id"]: row["capability_id"]
        for row in CONTRACT["lane_bindings"]
    }
    for lane in [
        "verify-main",
        "verify-cert-main",
        "lean-bridge",
        "audit-extraction",
        "audit-environment",
        "migration-execution",
        "demo-evidence-matrix",
    ]:
        assert lane in bindings
    outcome_lanes = set()
    for path in (ROOT / "tests/fixtures/outcome-projection").glob("*.json"):
        if path.name == "mumei_mapping.json":
            continue
        artifact = json.loads(path.read_text())
        for lane in artifact.get("artifact_lane_facts", {}).get("lanes", []):
            outcome_lanes.add(lane["lane_id"])
    assert outcome_lanes <= set(bindings)


def _mapping_errors(mutate) -> list[str]:
    mapping = deepcopy(MAPPING)
    mutate(mapping)
    return validation.validate_mapping(
        mapping,
        json.loads((ROOT / "schema/option-surface-mapping.schema.json").read_text()),
        TAXONOMY,
        CONTRACT,
    )


def test_unknown_effect_facet_fails_closed() -> None:
    def mutate(mapping):
        mapping["surfaces"][0]["effect_facets"] = ["semantic_model.unknown_future"]

    assert "unknown_effect_facet" in _mapping_errors(mutate)


def test_duplicate_capability_id_fails_closed() -> None:
    bad = deepcopy(CONTRACT)
    duplicate = dict(bad["capabilities"][0])
    duplicate["summary"] = "duplicate capability id with distinct object content"
    bad["capabilities"].append(duplicate)
    errors = validation.validate_capability_contract(
        bad,
        json.loads((ROOT / "schema/capability-contract.schema.json").read_text()),
        TAXONOMY,
    )
    assert "malformed_mapping:capability_contract:duplicate_capability_id" in errors


def test_unknown_capability_fails_closed() -> None:
    def mutate(mapping):
        mapping["surfaces"][0]["capabilities"] = ["future_capability"]

    assert "unknown_capability_id" in _mapping_errors(mutate)


def test_unknown_applicability_state_fails_closed() -> None:
    def mutate(mapping):
        mapping["surfaces"][0]["applicability"]["state"] = "sometimes"

    assert "unknown_applicability_state" in _mapping_errors(mutate)


def test_unknown_provenance_and_surface_kind_fail_closed() -> None:
    assert "unknown_provenance_kind" in _mapping_errors(
        lambda mapping: mapping["surfaces"][0].update(
            provenance_kinds=["injected_provenance"]
        )
    )
    assert "unknown_surface_kind" in _mapping_errors(
        lambda mapping: mapping["surfaces"][0].update(surface_kind="future_surface")
    )


def test_unknown_inventory_state_fails_closed() -> None:
    def mutate(mapping):
        mapping["surfaces"][0]["inventory_state"] = "visible-ish"

    assert "unknown_inventory_state" in _mapping_errors(mutate)


def test_unmapped_evidence_affecting_surface_fails_closed() -> None:
    def mutate(mapping):
        mapping["surfaces"][0]["evidence_identity_roles"] = ["semantic_mode"]
        mapping["surfaces"][0]["effect_facets"] = ["operational.general"]

    assert "unmapped_evidence_affecting_surface" in _mapping_errors(mutate)


def test_withdrawn_compatibility_rows_cannot_shadow_live_inventory() -> None:
    def mutate(mapping):
        mapping["canonical_id_compatibility"]["withdrawn_ids"].append(
            {
                "canonical_id": "mumei.cli.verify.output",
                "reason": "synthetic regression",
                "replacement_canonical_id": "mumei.cli.verify.missing_replacement",
            }
        )

    errors = _mapping_errors(mutate)
    assert "malformed_mapping:compatibility:withdrawn_id_still_inventoried" in errors
    assert "unknown_canonical_id:compatibility_replacement" in errors


def test_malformed_mapping_fails_closed() -> None:
    def mutate(mapping):
        mapping["surfaces"][0]["unexpected"] = True

    assert any(
        error.startswith("malformed_mapping:") for error in _mapping_errors(mutate)
    )


def test_unknown_and_withdrawn_canonical_id_resolution_fails_closed() -> None:
    row, error = validation.canonical_row(MAPPING, "mumei.cli.verify.unknown_future")
    assert row is None
    assert error == "unknown_canonical_id"
    withdrawn = deepcopy(MAPPING)
    target = next(
        row
        for row in withdrawn["surfaces"]
        if row["canonical_id"] == "mumei.cli.verify.output"
    )
    target["lifecycle_state"] = "withdrawn"
    row, error = validation.canonical_row(withdrawn, "mumei.cli.verify.output")
    assert row is None
    assert error == "withdrawn_canonical_id"
    compat_withdrawn = deepcopy(MAPPING)
    compat_withdrawn["canonical_id_compatibility"]["withdrawn_ids"].append(
        {
            "canonical_id": "mumei.cli.verify.legacy_removed_option",
            "reason": "synthetic conformance fixture only",
        }
    )
    row, error = validation.canonical_row(
        compat_withdrawn, "mumei.cli.verify.legacy_removed_option"
    )
    assert row is None
    assert error == "withdrawn_canonical_id"
    assert "unknown_canonical_id:compatibility_alias" in _mapping_errors(
        lambda mapping: mapping["canonical_id_compatibility"]["aliases"].append(
            {
                "canonical_id": "mumei.cli.verify.legacy_removed_option",
                "canonical_spelling": "--legacy",
                "alias_spellings": ["--old"],
            }
        )
    )


def test_unknown_taxonomy_or_contract_schema_versions_are_rejected() -> None:
    taxonomy_schema = json.loads(
        (ROOT / "schema/option-taxonomy.schema.json").read_text()
    )
    bad = deepcopy(TAXONOMY)
    bad["schema_version"] = "mumei.option-taxonomy/v2"
    assert validation.validate_taxonomy(bad, taxonomy_schema) == [
        "unsupported_schema_version:taxonomy"
    ]
    contract_schema = json.loads(
        (ROOT / "schema/capability-contract.schema.json").read_text()
    )
    bad_contract = deepcopy(CONTRACT)
    bad_contract["schema_version"] = "mumei.capability-contract/v2"
    assert validation.validate_capability_contract(
        bad_contract, contract_schema, TAXONOMY
    ) == ["unsupported_schema_version:capability_contract"]


def test_stale_taxonomy_or_capability_revision_refs_fail_closed() -> None:
    assert "unsupported_taxonomy_revision" in _mapping_errors(
        lambda mapping: mapping["taxonomy_ref"].update(taxonomy_revision="1999-01-01")
    )
    assert "unsupported_capability_contract_revision" in _mapping_errors(
        lambda mapping: mapping["capability_contract_ref"].update(
            contract_revision="1999-01-01"
        )
    )


def test_unknown_mapping_schema_version_is_rejected() -> None:
    bad = deepcopy(MAPPING)
    bad["schema_version"] = "mumei.option-surface-mapping/v2"
    schema = json.loads(
        (ROOT / "schema/option-surface-mapping.schema.json").read_text()
    )
    assert validation.validate_mapping(bad, schema, TAXONOMY, CONTRACT) == [
        "unsupported_schema_version:surface_mapping"
    ]


def test_runtime_interface_docs_use_exact_controlled_state_names() -> None:
    docs = (ROOT / "docs/OPTION_CAPABILITY_TAXONOMY.md").read_text()
    for state in [
        "`resolved`",
        "`unresolved`",
        "`not_applicable`",
        "`not_evaluated`",
        "`feature_not_executed`",
    ]:
        assert state in docs
    assert "present, absent, defaulted" not in docs


def test_central_taxonomy_is_not_repo_local_inventory_or_adoption_guidance() -> None:
    text = json.dumps(TAXONOMY)
    assert "mumei.cli.verify.output" not in text
    assert "MUMEI_ENABLE_VACUITY_CHECK" not in text
    schema_text = (ROOT / "schema/option-taxonomy.schema.json").read_text()
    for term in [
        "safe early",
        "report first",
        "requires explicit policy",
        "defer experimental",
        "adoption_posture",
    ]:
        assert term not in text
        assert term not in schema_text


def test_sensitive_values_are_not_environment_dumped() -> None:
    env_rows = [
        row
        for row in MAPPING["surfaces"]
        if row["surface_kind"] == "environment_variable"
    ]
    for row in env_rows:
        if row["env_registry"]["sensitive"]:
            assert row["secret_value_policy"] in {
                "redacted",
                "presence_only",
                "omitted",
            }
    assert "env_dump" not in json.dumps(MAPPING)


def test_solver_cache_scope_writer_is_static_inventory_negative_fixture() -> None:
    assert "mumei.env.MUMEI_SOLVER_CACHE_SCOPE" not in ROWS
    verify_source = (ROOT / "src/commands/verify.rs").read_text()
    assert 'set_var("MUMEI_SOLVER_CACHE_SCOPE"' in verify_source
    registry = (ROOT / "src/env_registry.rs").read_text()
    assert "MUMEI_SOLVER_CACHE_SCOPE" not in registry


def test_unknown_annotation_target_fails_closed() -> None:
    annotations = deepcopy(ANNOTATIONS)
    annotations["annotations"]["mumei.cli.verify.unknown_future"] = {
        "capabilities": ["verify_contract"]
    }
    assert "unknown_canonical_id:annotation" in validation.validate_documents(
        TAXONOMY, CONTRACT, MAPPING, annotations, ROOT
    )


def test_annotations_cover_assurance_relevant_rows() -> None:
    annotated = set(ANNOTATIONS["annotations"])
    assert "mumei.cli.verify.bitvec_i64" in annotated
    assert "mumei.cli.verify.ieee754_f64" in annotated
    assert "mumei.cli.verify.check_i64_overflow" in annotated
    assert "mumei.env.MUMEI_ENABLE_VACUITY_CHECK" in annotated
    assert "mumei.env.MUMEI_ENABLE_BOUNDED_AGGREGATES" in annotated
    assert "mumei.env.ENABLE_RECONSTRUCTION_LOSS" in annotated
    for name in ["MUMEI_TASK_ID", "MUMEI_VERIFICATION_TIMEOUT_MS"]:
        provenance = ROWS["mumei.env." + name]["provenance_kinds"]
        assert "environment" in provenance
        assert "internal_propagation" in provenance
        assert "integration_injection" in provenance
    assert "mumei.cli.publish.proof_only" in annotated
    assert "mumei.cli.publish.allow_lean_verified" in annotated
    assert "mumei.cli.evidence.accept_source.expected_producer_key" in annotated
    assert "mumei.cli.evidence.accept_source.min_revocation_version" in annotated
    assert "mumei.cli.evidence.recheck_source.solver_resource_limit" in annotated
    assert "mumei.cli.native_bundle.accept_evidence.expected_build_id" in annotated
    assert "mumei.mcp.validate_logic" in annotated
    assert ROWS["mumei.mcp.validate_logic"]["effect_facets"] != ["operational.general"]
    assert "mumei.mcp.verify_with_orchestration.timeout_ms" in annotated
    assert "mumei.mcp.analyze_contract_conflicts" in annotated
    assert "mumei.mcp.get_structured_feedback" in annotated
    assert ROWS["mumei.mcp.get_proof_certificate"]["capabilities"] == [
        "conformance_traceability"
    ]
    assert (
        "verify_certificate"
        not in ROWS["mumei.mcp.get_proof_certificate"]["capabilities"]
    )
    condition = ROWS["mumei.env.ENABLE_RECONSTRUCTION_LOSS"]["applicability"][
        "condition"
    ]
    assert "--emit loss-vector" in condition
    assert "--emit-loss-vector" not in condition
    assert "mumei.cli.native_bundle.build.caller_memory_store_lift" in annotated
    assert (
        ROWS["mumei.cli.native_bundle.build.caller_memory_store_lift"][
            "stability_state"
        ]
        == "experimental"
    )
