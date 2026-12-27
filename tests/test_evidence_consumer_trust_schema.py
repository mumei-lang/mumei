"""Representation gate only: consumer trust inputs establish neither claim
truth nor real-world producer identity."""
from __future__ import annotations

import json
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
POLICY_SCHEMA = json.loads(
    (ROOT / "schema/evidence-consumer-trust-policy.schema.json").read_text(encoding="utf-8")
)
INPUTS_SCHEMA = json.loads(
    (ROOT / "schema/evidence-consumer-trust-inputs.schema.json").read_text(encoding="utf-8")
)
POLICY_VALIDATOR = jsonschema.Draft202012Validator(POLICY_SCHEMA)
INPUTS_VALIDATOR = jsonschema.Draft202012Validator(INPUTS_SCHEMA)

KEY = "a" * 64
DIGEST = "b" * 64
POLICY = {
    "schema_version": "mumei.evidence-consumer-trust-policy/v1",
    "producer_key_id": "producer-a",
    "producer_public_key": KEY,
    "registry_root_public_key": KEY,
    "revocation_root_public_key": KEY,
    "max_age_seconds": 7200,
    "min_revocation_list_version": 2,
    "required_provenance": {
        "adapter_id": "adapter-a",
        "adapter_version": "1.0.0",
        "adapter_protocol_version": "1",
        "tool_name": "tool-a",
        "tool_version": "2.0.0",
        "configuration_fingerprint": DIGEST,
    },
}


def pinned(path: str = "artifacts/policy.json") -> dict[str, str]:
    return {"path": path, "sha256": DIGEST}


def inputs(path: str = "artifacts/policy.json") -> dict[str, object]:
    entry = pinned(path)
    return {
        "schema_version": "mumei.evidence-consumer-trust-inputs/v1",
        "consumer_trust_policy": entry,
        "producer_signature": dict(entry),
        "key_registry": dict(entry),
        "registry_signature": dict(entry),
        "revocation_list": dict(entry),
        "revocation_signature": dict(entry),
    }


def test_policy_schema_is_valid_and_accepts_closed_policy() -> None:
    POLICY_VALIDATOR.check_schema(POLICY_SCHEMA)
    assert POLICY_VALIDATOR.is_valid(POLICY)


@pytest.mark.parametrize(
    "field,value",
    [
        ("schema_version", "mumei.evidence-consumer-trust-policy/v0"),
        ("producer_key_id", ""),
        ("producer_key_id", None),
        ("producer_public_key", "A" * 64),
        ("producer_public_key", "a" * 63),
        ("producer_public_key", "a" * 64 + "\n"),
        ("registry_root_public_key", "g" * 64),
        ("revocation_root_public_key", 0),
        ("max_age_seconds", 0),
        ("max_age_seconds", 1.5),
        ("min_revocation_list_version", 0),
    ],
)
def test_policy_rejects_out_of_shape_fields(field: str, value: object) -> None:
    changed = deepcopy(POLICY)
    changed[field] = value
    assert not POLICY_VALIDATOR.is_valid(changed), (field, value)


def test_policy_is_closed_and_required_provenance_is_closed() -> None:
    for field in list(POLICY):
        changed = deepcopy(POLICY)
        del changed[field]
        assert not POLICY_VALIDATOR.is_valid(changed), field
    changed = deepcopy(POLICY)
    changed["extra"] = True
    assert not POLICY_VALIDATOR.is_valid(changed)

    provenance = deepcopy(POLICY)
    provenance["required_provenance"]["extra"] = True
    assert not POLICY_VALIDATOR.is_valid(provenance)
    for field in list(POLICY["required_provenance"]):
        provenance = deepcopy(POLICY)
        del provenance["required_provenance"][field]
        assert not POLICY_VALIDATOR.is_valid(provenance), field


def test_inputs_schema_is_valid_and_accepts_closed_manifest() -> None:
    INPUTS_VALIDATOR.check_schema(INPUTS_SCHEMA)
    assert INPUTS_VALIDATOR.is_valid(inputs())


@pytest.mark.parametrize(
    "path",
    [
        "",
        "/absolute.json",
        "C:/policy.json",
        "../outside.json",
        "a/../outside.json",
        "./policy.json",
        "a/./policy.json",
        "a//policy.json",
        "a/",
        "a\\policy.json",
        "a\0policy.json",
    ],
)
def test_inputs_reject_unsafe_paths(path: str) -> None:
    assert not INPUTS_VALIDATOR.is_valid(inputs(path)), path


def test_inputs_are_closed_and_digest_pinned() -> None:
    changed = inputs()
    changed["extra"] = True
    assert not INPUTS_VALIDATOR.is_valid(changed)
    for field in list(inputs()):
        changed = inputs()
        del changed[field]
        assert not INPUTS_VALIDATOR.is_valid(changed), field

    changed = inputs()
    changed["producer_signature"]["sha256"] = "B" * 64
    assert not INPUTS_VALIDATOR.is_valid(changed)
    changed = inputs()
    changed["producer_signature"]["extra"] = True
    assert not INPUTS_VALIDATOR.is_valid(changed)
