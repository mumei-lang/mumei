"""End-to-end consumer contract tests for #2047 (#1827 slice 3).

Proves that a consumer can identify actual semantic model, assurance checks,
trust admissions, execution lanes, resource bounds, and consumer-policy inputs
without parsing command lines, while keeping four layers strictly separate:

1. Central taxonomy and capability contract (`conformance/`)
2. Static repo-local option-surface mapping (`inventory/` + `docs/`)
3. Producer-declared runtime effective configuration (`mumei.runtime-effective-configuration/v1`)
4. Consumer-side policy (`mumei.runtime-consumer-policy/v1`) vs curated adoption
   guidance (`docs/ADOPTION_GUIDE.md`)
"""

from __future__ import annotations

import copy
import json
import os
import subprocess
import sys
from pathlib import Path

import jsonschema
import pytest

from tests.test_runtime_effective_configuration_schema import (
    _load_policy_schema,
    _load_runtime_schema,
    _minimal_valid_runtime_object,
)

REPO_ROOT = Path(__file__).resolve().parent.parent
CONFORMANCE_DIR = REPO_ROOT / "conformance"
INVENTORY_DIR = REPO_ROOT / "inventory"
DOCS_DIR = REPO_ROOT / "docs"
SCHEMA_DIR = REPO_ROOT / "schema"

CURATED_ADOPTION_POSTURES = {
    "safe-early",
    "report-first",
    "requires-explicit-policy",
    "defer-experimental",
}


def _load_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def test_consumer_distinguishes_four_layers_without_parsing_cli() -> None:
    taxonomy = _load_json(CONFORMANCE_DIR / "option-taxonomy.v1.json")
    capabilities = _load_json(CONFORMANCE_DIR / "capability-contract.v1.json")
    mapping = _load_json(INVENTORY_DIR / "mumei-option-surface-mapping.v1.json")
    runtime = _minimal_valid_runtime_object()
    policy = {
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

    # Validate runtime and policy independently against their schemas.
    jsonschema.validate(runtime, _load_runtime_schema())
    jsonschema.validate(policy, _load_policy_schema())

    # Consumer resolves semantic model, assurance checks, execution lanes, and
    # resource bounds strictly via canonical IDs and structured runtime facts.
    surface_by_id = {row["canonical_id"]: row for row in mapping["surfaces"]}
    capability_ids = {cap["capability_id"] for cap in capabilities["capabilities"]}
    lane_ids = {lane["execution_lane_instance_id"] for lane in capabilities["lane_bindings"]}

    assert runtime["lane_binding"]["capability_id"] in capability_ids
    assert runtime["lane_binding"]["execution_lane_instance_id"] in lane_ids

    timeout_input = next(
        item
        for item in runtime["surface_inputs"]
        if item["canonical_id"] == "mumei.cli.verify.solver_timeout"
    )
    assert timeout_input["canonical_id"] in surface_by_id
    assert timeout_input["value"] == {"kind": "integer", "value": 1234}
    assert timeout_input["provenance_kind"] == "explicit_cli"

    atom0 = runtime["atoms"][0]
    assert atom0["semantic_model"]["integer_encoding"]["value"] == {
        "kind": "string",
        "value": "int",
    }
    assert atom0["semantic_model"]["f64_model"]["value"] == {
        "kind": "string",
        "value": "exact_rational",
    }
    assert atom0["solver_timeout"]["effective_ms"] == 1234
    assert atom0["solver_execution"]["fresh_solver_invocation"] is True

    # Taxonomy effect facets must never encode curated adoption postures.
    facet_ids = {facet["facet_id"] for facet in taxonomy["effect_facets"]}
    assert facet_ids.isdisjoint(CURATED_ADOPTION_POSTURES)


def test_curated_adoption_guide_separates_guidance_from_runtime_and_policy() -> None:
    guide_text = (DOCS_DIR / "ADOPTION_GUIDE.md").read_text(encoding="utf-8")
    assert "## 11. Evidence-semantics identity and option mapping" in guide_text
    assert "evidence_generation" in guide_text
    assert "mumei.runtime-effective-configuration/v1" in guide_text
    assert "mumei.runtime-consumer-policy/v1" in guide_text
    assert "curated guidance only" in guide_text

    # Runtime schema must reject producer attempts to inject adoption posture or
    # consumer-acceptance verdicts into runtime metadata.
    runtime_schema = _load_runtime_schema()
    for forbidden_key in (
        "adoption_posture",
        "consumer_policy_accepted",
        "freshness_verified",
        "trust_admitted",
        "suppression_approved",
    ):
        tampered = copy.deepcopy(_minimal_valid_runtime_object())
        tampered[forbidden_key] = True
        with pytest.raises(jsonschema.ValidationError):
            jsonschema.validate(tampered, runtime_schema)


def test_unknown_generation_evidence_not_promoted_to_default_mode() -> None:
    """Legacy certificate without evidence_generation stays unknown-generation."""
    proof_cert_schema = _load_json(SCHEMA_DIR / "proof-cert.schema.json")
    sample_cert = _load_json(
        REPO_ROOT / "tests" / "fixtures" / "proof-cert" / "verified_sample.proof-cert.json"
    )
    legacy_cert = copy.deepcopy(sample_cert)
    legacy_cert.pop("runtime_effective_configuration", None)
    for atom in legacy_cert["atoms"]:
        atom.pop("evidence_generation", None)

    # Legacy cert remains valid under the additive proof-cert schema...
    jsonschema.validate(legacy_cert, proof_cert_schema)

    # ...yet a semantic-sensitive consumer must classify it as unknown-generation,
    # never silently promoting it to default-mode (`int` / `real` / overflow=false).
    for atom in legacy_cert["atoms"]:
        generation = atom.get("evidence_generation")
        classification = (
            "unknown_generation"
            if generation is None
            else generation["semantic_model"]["integer_encoding"]
        )
        assert classification == "unknown_generation"
        assert classification != "int"


def test_lane_and_capability_ids_coordinate_with_outcome_projection_without_flattening() -> None:
    capabilities = _load_json(CONFORMANCE_DIR / "capability-contract.v1.json")
    outcome_schema = _load_json(SCHEMA_DIR / "evidence-outcome-projection.schema.json")
    runtime_schema = _load_runtime_schema()

    # Outcome projection keeps row/claim facts separate from runtime config facts.
    outcome_props = set(outcome_schema.get("properties", {}).keys())
    runtime_props = set(runtime_schema.get("properties", {}).keys())
    assert "surface_inputs" not in outcome_props
    assert "effective_settings" not in outcome_props
    assert "rows" not in runtime_props

    # Every lane bound in a valid runtime object belongs to the central capability contract.
    valid_lane_ids = {
        lane["execution_lane_instance_id"] for lane in capabilities["lane_bindings"]
    }
    runtime = _minimal_valid_runtime_object()
    assert runtime["lane_binding"]["execution_lane_instance_id"] in valid_lane_ids
    for lane in runtime["lanes"]:
        assert lane["execution_lane_instance_id"] in valid_lane_ids


def test_secret_sentinel_never_appears_in_mappings_docs_or_fixtures() -> None:
    sentinel = "MUMEI_FAKE_SECRET_SENTINEL_2047"
    env = {
        **os.environ,
        "OPENAI_API_KEY": sentinel,
        "GITHUB_TOKEN": sentinel,
        "MUMEI_REGISTRY_TOKEN": sentinel,
    }
    for script_args in (
        [sys.executable, str(REPO_ROOT / "scripts" / "validate_option_mapping.py")],
        [
            sys.executable,
            str(REPO_ROOT / "scripts" / "generate_option_surface_mapping.py"),
            "--check",
        ],
    ):
        proc = subprocess.run(
            script_args,
            cwd=REPO_ROOT,
            env=env,
            capture_output=True,
            text=True,
            check=True,
        )
        assert sentinel not in proc.stdout
        assert sentinel not in proc.stderr

    checked_paths = [
        CONFORMANCE_DIR / "option-taxonomy.v1.json",
        CONFORMANCE_DIR / "capability-contract.v1.json",
        INVENTORY_DIR / "mumei-option-surface-mapping.v1.json",
        DOCS_DIR / "OPTION_SURFACE_MAPPING.md",
        DOCS_DIR / "ADOPTION_GUIDE.md",
    ]
    for path in checked_paths:
        text = path.read_text(encoding="utf-8")
        assert sentinel not in text

    mapping = _load_json(INVENTORY_DIR / "mumei-option-surface-mapping.v1.json")
    taxonomy = _load_json(CONFORMANCE_DIR / "option-taxonomy.v1.json")
    allowed_policies = {entry["id"] for entry in taxonomy["secret_value_policies"]}
    assert {"presence_only", "redacted"}.issubset(allowed_policies)
    for row in mapping["surfaces"]:
        assert row["secret_value_policy"] in allowed_policies
