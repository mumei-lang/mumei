"""Shape and boundary checks for the read-only refinement claim graph."""
from __future__ import annotations

from copy import deepcopy
import json
from pathlib import Path

import jsonschema
import referencing.jsonschema
from referencing import Registry, Resource

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = json.loads(
    (ROOT / "schema/refinement-claim-graph.schema.json").read_text(encoding="utf-8")
)
EDGE_SCHEMA = json.loads(
    (ROOT / "schema/transformation-edge.schema.json").read_text(encoding="utf-8")
)
FIXTURE = json.loads(
    (ROOT / "tests/fixtures/refinement-claim-graph/scalar_report.json").read_text(
        encoding="utf-8"
    )
)
EDGE_RESOURCE = Resource.from_contents(
    EDGE_SCHEMA, default_specification=referencing.jsonschema.DRAFT202012
)
REGISTRY = Registry().with_resource(EDGE_SCHEMA["$id"], EDGE_RESOURCE)
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA, registry=REGISTRY)


def report() -> dict:
    return deepcopy(FIXTURE)


def test_schema_and_scalar_report_fixture_conform() -> None:
    fixture = report()
    VALIDATOR.check_schema(SCHEMA)
    assert "proof_cert" not in fixture
    VALIDATOR.validate(fixture)


def test_schema_accepts_v1_core_semantics_without_definedness_obligations() -> None:
    fixture = report()
    semantics = fixture["atoms"][0]["core_semantics"]
    semantics["version"] = "mumei.core-source-semantics/v1"
    semantics.pop("definedness_obligations")
    VALIDATOR.validate(fixture)


def test_schema_accepts_v2_definedness_obligations() -> None:
    fixture = report()
    fixture["atoms"][0]["core_semantics"]["definedness_obligations"] = [
        "divisor_nonzero",
        "i64_arithmetic_no_overflow",
        "signed_division_no_overflow",
    ]
    VALIDATOR.validate(fixture)


def test_schema_rejects_unknown_definedness_obligation() -> None:
    fixture = report()
    fixture["atoms"][0]["core_semantics"]["definedness_obligations"] = [
        "unknown_obligation"
    ]
    assert not VALIDATOR.is_valid(fixture)


def test_schema_rejects_unknown_status_relation_and_extra_fields() -> None:
    fixture = report()
    fixture["atoms"][0]["edges"][0]["status"] = "verified"
    assert not VALIDATOR.is_valid(fixture)

    fixture = report()
    fixture["atoms"][0]["edges"][0]["relation_kind"] = "compiler_correct"
    assert not VALIDATOR.is_valid(fixture)

    fixture = report()
    fixture["atoms"][0]["semantic_equivalence"] = True
    assert not VALIDATOR.is_valid(fixture)


def test_schema_accepts_checked_kernel_statement_projection() -> None:
    fixture = report()
    fixture["boundary"] = (
        "read-only claim-graph projection of disclosed per-layer evidence; it does not rerun verification "
        "or establish semantic equivalence or compiler correctness; pinned proof-certificate structure "
        "and freshness are checked only to project eligible kernel evidence, never to promote Proof "
        "Certificates, Claim Book entries, Seal Grade, Trust Inventory or routing"
    )
    fixture["proof_cert"] = {
        "path": "proof.json",
        "sha256": "a" * 64,
    }
    kernel = fixture["atoms"][0]["edges"][2]
    kernel.update(
        {
            "status": "assumed",
            "reason": "Lean kernel recheck passed for theorem inc_recheck",
            "bounded_profile": "lean translator current/bridge",
            "evidence": {
                "kind": "proof_cert",
                "sha256": "a" * 64,
                "entry": "inc",
            },
            "assumptions": ["translator correspondence is trusted"],
        }
    )
    VALIDATOR.validate(fixture)

    kernel.update(
        {
            "status": "checked",
            "reason": "kernel theorem statement structurally corresponds to the canonical obligation within mumei.kernel-statement-correspondence.int-scalar/v1",
            "bounded_profile": "mumei.kernel-statement-correspondence.int-scalar/v1",
            "evidence": {
                "kind": "kernel_statement",
                "sha256": "b" * 64,
                "entry": "inc",
            },
            "assumptions": [
                "Lean kernel and audited axioms are trusted",
                "the certificate's kernel_statement is the statement of the theorem the Lean kernel checked (bridge exporter fidelity; the generated .lean source is not re-read)",
                "correspondence is structural over Lean Int and the verifier's unbounded Int encoding for +, -, *, comparisons and Boolean connectives; it does not establish 64-bit runtime semantics",
                "the HIR-to-solver encoding is a separate edge and remains assumed",
            ],
        }
    )
    VALIDATOR.validate(fixture)

    kernel["status"] = "assumed"
    fixture["atoms"][0]["edges"][8]["status"] = "assumed"
    assert not VALIDATOR.is_valid(fixture)


def test_schema_accepts_pinned_runtime_observation_projection() -> None:
    fixture = report()
    fixture["runtime_observation"] = {
        "record_path": "bundle/native-bundle.json",
        "build_id": "a" * 64,
        "descriptor_path": "runtime-observation.json",
        "descriptor_sha256": "b" * 64,
        "object_sha256": "c" * 64,
        "symbol": "main",
    }
    edge = fixture["atoms"][0]["edges"][8]
    edge.update(
        {
            "status": "checked",
            "source": "native_runtime_observation",
            "reason": "pinned runtime observation of object program.o, entry symbol main",
            "bounded_profile": "mumei.runtime-observation.pinned-single-invocation/v1",
            "input_domain": "one pinned invocation on a host of the recorded os/arch",
            "evidence": {
                "kind": "native_runtime_observation",
                "sha256": "b" * 64,
                "entry": "main",
            },
            "excluded_behavior": ["historical execution"],
            "assumptions": ["the descriptor producer is trusted"],
        }
    )
    VALIDATOR.validate(fixture)

    invalid = deepcopy(fixture)
    invalid["runtime_observation"]["symbol"] = "helper"
    assert not VALIDATOR.is_valid(invalid)


def test_schema_requires_fixed_edge_order_and_count() -> None:
    fixture = report()
    fixture["atoms"][0]["edges"].reverse()
    assert not VALIDATOR.is_valid(fixture)

    fixture = report()
    fixture["atoms"][0]["edges"].pop()
    assert not VALIDATOR.is_valid(fixture)


def test_required_report_fields_cannot_disappear() -> None:
    fixture = report()
    for field in SCHEMA["required"]:
        invalid = deepcopy(fixture)
        del invalid[field]
        assert not VALIDATOR.is_valid(invalid)
