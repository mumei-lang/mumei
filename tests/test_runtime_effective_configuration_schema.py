"""Schema and fixture validation tests for runtime effective configuration (#2046)."""
from __future__ import annotations

import copy
import json
from pathlib import Path

import jsonschema
import pytest

REPO_ROOT = Path(__file__).resolve().parent.parent
RUNTIME_SCHEMA_PATH = (
    REPO_ROOT / "schema" / "runtime-effective-configuration.schema.json"
)
POLICY_SCHEMA_PATH = REPO_ROOT / "schema" / "runtime-consumer-policy.schema.json"


def _load_runtime_schema() -> dict:
    return json.loads(RUNTIME_SCHEMA_PATH.read_text(encoding="utf-8"))


def _load_policy_schema() -> dict:
    return json.loads(POLICY_SCHEMA_PATH.read_text(encoding="utf-8"))


def _minimal_valid_policy() -> dict:
    return {
        "schema": "mumei.runtime-consumer-policy/v1",
        "requirements": [
            {
                "kind": "surface_value",
                "canonical_id": "mumei.cli.verify.solver_timeout",
                "value": 1234,
                "provenance_any_of": ["explicit_cli"],
            },
            {
                "kind": "atom_execution",
                "atom_index": 0,
                "fresh_solver_invocation": True,
                "execution_state": "resolved",
            },
            {
                "kind": "atom_timeout",
                "atom_index": 0,
                "base_ms": 1234,
                "multiplier": 1,
                "effective_ms": 1234,
            },
        ],
    }


def _minimal_valid_runtime_object() -> dict:
    return {
        "schema": "mumei.runtime-effective-configuration/v1",
        "taxonomy": {
            "schema_version": "mumei.option-taxonomy/v1",
            "taxonomy_revision": "2026-12-20",
        },
        "static_mapping": {
            "schema_version": "mumei.option-surface-mapping/v1",
            "mapping_revision": "2026-12-20.1",
        },
        "producer": {
            "name": "mumei",
            "version": "0.7.6",
            "producer_schema_revision": "2026-12-20",
        },
        "lane_binding": {
            "capability_id": "verify_contract",
            "execution_lane_instance_id": "verify-main",
            "invocation_surface": "mumei.cli.verify",
        },
        "surface_inputs": [
            {
                "canonical_id": "mumei.cli.verify.solver_timeout",
                "surface_kind": "cli_option",
                "spelling": "--solver-timeout",
                "value": {"kind": "integer", "value": 1234},
                "provenance_kind": "explicit_cli",
                "capture_point": "argv_pre_profile",
                "resolution_state": "resolved",
                "applicability_state": "applicable",
                "secret_value_policy": "not_sensitive",
                "source_detail": "clap_value_source",
            }
        ],
        "effective_settings": [
            {
                "facet_id": "solver_resource.timeout",
                "value": {"kind": "integer", "value": 1234},
                "input_refs": ["mumei.cli.verify.solver_timeout"],
                "resolution_state": "resolved",
                "provenance_kind": "explicit_cli",
                "applicability_state": "applicable",
                "execution_state": "resolved",
                "detail": "solver_base_timeout_ms",
            }
        ],
        "lanes": [
            {
                "execution_lane_instance_id": "verify-main",
                "capability_id": "verify_contract",
                "execution_state": "resolved",
                "applicability_state": "applicable",
                "detail": "primary_verify_lane",
            }
        ],
        "atoms": [
            {
                "atom_index": 0,
                "semantic_model": {
                    "integer_encoding": {
                        "facet_id": "semantic_model.integer_encoding",
                        "value": {"kind": "string", "value": "int"},
                        "input_refs": ["mumei.cli.verify.bitvec_i64"],
                        "resolution_state": "defaulted",
                        "provenance_kind": "default",
                        "crosscheck": "consistent",
                    },
                    "f64_model": {
                        "facet_id": "semantic_model.f64_model",
                        "value": {"kind": "string", "value": "exact_rational"},
                        "input_refs": ["mumei.cli.verify.ieee754_f64"],
                        "resolution_state": "defaulted",
                        "provenance_kind": "default",
                        "crosscheck": "consistent",
                    },
                },
                "solver_timeout": {
                    "base_ms": 1234,
                    "multiplier": 1,
                    "multiplier_reasons": [],
                    "effective_ms": 1234,
                    "resolution_state": "resolved",
                },
                "solver_execution": {
                    "execution_state": "resolved",
                    "fresh_solver_invocation": True,
                    "reuse_kind": "none",
                    "detail": "solver_invocation_observed",
                },
                "cache_reuse": {
                    "project_cache": {
                        "applicability_state": "applicable",
                        "execution_state": "resolved",
                        "outcome": "miss",
                        "detail": "project_cache_lookup_miss",
                    },
                    "proof_store": {
                        "applicability_state": "not_applicable",
                        "execution_state": "not_applicable",
                        "outcome": "disabled",
                        "detail": "proof_store_disabled",
                    },
                    "query_cache": {
                        "applicability_state": "not_applicable",
                        "execution_state": "not_applicable",
                        "outcome": "disabled",
                        "detail": "query_cache_disabled",
                    },
                    "import_reuse": {
                        "applicability_state": "applicable",
                        "execution_state": "resolved",
                        "outcome": "miss",
                        "detail": "import_reuse_not_used",
                    },
                },
                "property_based_test": {
                    "configured": False,
                    "count": {"kind": "integer", "value": 100},
                    "seed": {"kind": "absent"},
                    "max_shrink_steps": {"kind": "integer", "value": 50},
                    "execution_state": "feature_not_executed",
                },
                "assurance_checks": {
                    "vacuity_check": {"kind": "boolean", "value": False},
                    "fixed_width_overflow_check": {"kind": "boolean", "value": False},
                    "loop_detection": {"kind": "boolean", "value": False},
                },
            }
        ],
        "coverage": {
            "complete_for_slice": True,
            "unmapped_evidence_affecting_surfaces": [],
            "notes": [
                "solver_cache_scope_dead_write",
                "runtime_facts_producer_declared",
            ],
        },
        "semantic_crosscheck": {
            "state": "consistent",
            "checks": [
                {
                    "atom_index": 0,
                    "dimension": "integer_encoding",
                    "state": "consistent",
                },
                {
                    "atom_index": 0,
                    "dimension": "f64_model",
                    "state": "consistent",
                },
            ],
        },
    }


def test_runtime_and_policy_schemas_are_valid_draft_2020_12() -> None:
    jsonschema.Draft202012Validator.check_schema(_load_runtime_schema())
    jsonschema.Draft202012Validator.check_schema(_load_policy_schema())


def test_valid_policy_fixture_conforms_to_schema() -> None:
    jsonschema.validate(_minimal_valid_policy(), _load_policy_schema())


def test_policy_rejects_unknown_schema_version() -> None:
    policy = _minimal_valid_policy()
    policy["schema"] = "mumei.runtime-consumer-policy/v2"
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(policy, _load_policy_schema())


def test_policy_rejects_unknown_requirement_kind_and_extra_fields() -> None:
    schema = _load_policy_schema()
    bad_kind = _minimal_valid_policy()
    bad_kind["requirements"][0]["kind"] = "arbitrary_dsl_expr"
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(bad_kind, schema)

    extra_field = _minimal_valid_policy()
    extra_field["unexpected"] = True
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(extra_field, schema)


def test_valid_runtime_object_conforms_to_schema() -> None:
    jsonschema.validate(_minimal_valid_runtime_object(), _load_runtime_schema())


def test_zero_seed_and_zero_shrink_steps_conform_to_schema() -> None:
    runtime = _minimal_valid_runtime_object()
    runtime["atoms"][0]["property_based_test"]["configured"] = True
    runtime["atoms"][0]["property_based_test"]["seed"] = {"kind": "integer", "value": 0}
    runtime["atoms"][0]["property_based_test"]["max_shrink_steps"] = {
        "kind": "integer",
        "value": 0,
    }
    jsonschema.validate(runtime, _load_runtime_schema())


@pytest.mark.parametrize(
    ("mutator_name", "mutator"),
    [
        (
            "unknown_schema",
            lambda obj: obj.__setitem__(
                "schema", "mumei.runtime-effective-configuration/v2"
            ),
        ),
        (
            "extra_top_level_field",
            lambda obj: obj.__setitem__("extra_field", "unexpected"),
        ),
        (
            "unknown_provenance_kind",
            lambda obj: obj["surface_inputs"][0].__setitem__(
                "provenance_kind", "ambient_magic"
            ),
        ),
        (
            "unknown_execution_state",
            lambda obj: obj["effective_settings"][0].__setitem__(
                "execution_state", "guessed"
            ),
        ),
        (
            "unknown_tagged_value_kind",
            lambda obj: obj["surface_inputs"][0].__setitem__(
                "value", {"kind": "secret_raw", "value": "oops"}
            ),
        ),
    ],
)
def test_runtime_schema_rejects_malformed_or_unknown_values(
    mutator_name: str, mutator
) -> None:
    obj = copy.deepcopy(_minimal_valid_runtime_object())
    mutator(obj)
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(obj, _load_runtime_schema())
