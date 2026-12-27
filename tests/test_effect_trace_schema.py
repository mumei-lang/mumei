"""Representation gates for the minimal effect-event trace profile.

These tests check closed schema shape and boundary vocabulary only. They do not
promote finite runtime observations to deductive proof or validate OS/runtime
behavior outside the narrow profile.
"""
from __future__ import annotations

import json
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
FIXTURE_DIR = ROOT / "tests/fixtures/effect_trace"
PROFILE_SCHEMA = json.loads(
    (ROOT / "schema/effect-trace-profile.schema.json").read_text(encoding="utf-8")
)
TRACE_SCHEMA = json.loads(
    (ROOT / "schema/effect-trace.schema.json").read_text(encoding="utf-8")
)
REPORT_SCHEMA = json.loads(
    (ROOT / "schema/effect-trace-check.schema.json").read_text(encoding="utf-8")
)
PROFILE = json.loads((FIXTURE_DIR / "line_read_profile.json").read_text(encoding="utf-8"))
TRACE = json.loads((FIXTURE_DIR / "line_read_valid_trace.json").read_text(encoding="utf-8"))
REPORT = json.loads((FIXTURE_DIR / "line_read_check_report.json").read_text(encoding="utf-8"))
PROFILE_VALIDATOR = jsonschema.Draft202012Validator(PROFILE_SCHEMA)
TRACE_VALIDATOR = jsonschema.Draft202012Validator(TRACE_SCHEMA)
REPORT_VALIDATOR = jsonschema.Draft202012Validator(REPORT_SCHEMA)
BOUNDARY = PROFILE_SCHEMA["properties"]["boundary"]["const"]


def profile() -> dict:
    return deepcopy(PROFILE)


def trace() -> dict:
    return deepcopy(TRACE)


def report() -> dict:
    return deepcopy(REPORT)


def test_schemas_are_valid_and_fixtures_conform() -> None:
    for validator, fixture in [
        (PROFILE_VALIDATOR, PROFILE),
        (TRACE_VALIDATOR, TRACE),
        (REPORT_VALIDATOR, REPORT),
    ]:
        validator.check_schema(validator.schema)
        validator.validate(fixture)


@pytest.mark.parametrize("field", PROFILE_SCHEMA["required"])
def test_required_profile_information_cannot_disappear(field: str) -> None:
    record = profile()
    del record[field]
    assert not PROFILE_VALIDATOR.is_valid(record)


@pytest.mark.parametrize("field", TRACE_SCHEMA["required"])
def test_required_trace_information_cannot_disappear(field: str) -> None:
    record = trace()
    del record[field]
    assert not TRACE_VALIDATOR.is_valid(record)


@pytest.mark.parametrize(
    ("record", "validator", "path", "value"),
    [
        (profile(), PROFILE_VALIDATOR, "schema_version", "mumei.effect-trace-profile/v2"),
        (profile(), PROFILE_VALIDATOR, "effect_domain", "network_send.v1"),
        (profile(), PROFILE_VALIDATOR, "operation", "read_some_lines"),
        (profile(), PROFILE_VALIDATOR, "boundary", "all executions are deductively proved"),
        (trace(), TRACE_VALIDATOR, "schema_version", "mumei.effect-trace/v2"),
        (trace(), TRACE_VALIDATOR, "boundary", "all executions are deductively proved"),
        (report(), REPORT_VALIDATOR, "schema_version", "mumei.effect-trace-check/v2"),
        (report(), REPORT_VALIDATOR, "proof_relationship", "deductive_proof"),
        (report(), REPORT_VALIDATOR, "status", "verified"),
    ],
)
def test_version_domain_boundary_and_proof_vocabulary_fail_closed(
    record: dict, validator: jsonschema.Draft202012Validator, path: str, value: object
) -> None:
    record[path] = value
    assert not validator.is_valid(record)


def test_unknown_top_level_or_nested_fields_fail_closed() -> None:
    for record, validator in [
        (profile(), PROFILE_VALIDATOR),
        (trace(), TRACE_VALIDATOR),
        (report(), REPORT_VALIDATOR),
    ]:
        record["proof_verdict"] = "verified"
        assert not validator.is_valid(record)

    record = trace()
    record["events"][0]["proof_verdict"] = "verified"
    assert not TRACE_VALIDATOR.is_valid(record)


def test_trace_fixture_distinguishes_observable_and_internal_events() -> None:
    visibilities = {event["visibility"] for event in TRACE["events"]}
    assert visibilities == {"observable", "internal"}
    observable = [event for event in TRACE["events"] if event["visibility"] == "observable"]
    assert {event["kind"] for event in observable} == {
        "file_line_read_request",
        "file_line_read_response",
    }


def test_profile_separates_always_invariants_from_terminal_postconditions() -> None:
    assert set(PROFILE["always_invariants"]).isdisjoint(PROFILE["terminal_postconditions"])
    assert "no_unresolved_requests" in PROFILE["terminal_postconditions"]
    assert "request_precedes_response" in PROFILE["always_invariants"]


@pytest.mark.parametrize(
    ("state", "procedure", "valid"),
    [
        (
            "available",
            "mumei evidence check-effect-trace <trace> --profile <profile> --json",
            True,
        ),
        ("available", None, False),
        ("available", "", False),
        ("unavailable", None, True),
        ("unavailable", "consumer can magically recheck", False),
    ],
)
def test_consumer_recheck_procedure_matches_availability(
    state: str, procedure: object, valid: bool
) -> None:
    record = profile()
    record["consumer_recheck"]["state"] = state
    record["consumer_recheck"]["procedure"] = procedure
    assert PROFILE_VALIDATOR.is_valid(record) is valid


@pytest.mark.parametrize(
    ("path", "value"),
    [
        ("capture.observation_kind", "deductive_proof"),
        ("capture.runtime_observed", "yes"),
        ("termination.kind", "success"),
        ("events.0.visibility", "external"),
        ("events.0.sequence", -1),
    ],
)
def test_invalid_trace_fields_are_rejected(path: str, value: object) -> None:
    record = trace()
    target = record
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[int(part)] if part.isdigit() else target[part]
    target[parts[-1]] = value
    assert not TRACE_VALIDATOR.is_valid(record)


def test_checked_report_is_finite_observation_not_deductive_proof() -> None:
    assert REPORT["status"] == "checked"
    assert REPORT["runtime_observation_present"] is True
    assert REPORT["proof_relationship"] == "finite_runtime_observation_not_deductive_proof"
    assert REPORT["boundary"] == BOUNDARY
    assert "not that all executions" in REPORT["boundary"]


@pytest.mark.parametrize("name", ["ideal", "error", "kill"])
def test_world_profiles_and_traces_conform(name: str) -> None:
    world_profile = json.loads((FIXTURE_DIR / f"world_{name}_profile.json").read_text())
    world_trace = (
        TRACE if name == "ideal"
        else json.loads((FIXTURE_DIR / f"world_{name}_trace.json").read_text())
    )
    PROFILE_VALIDATOR.validate(world_profile)
    TRACE_VALIDATOR.validate(world_trace)

    for axis in world_profile["world"]:
        malformed = deepcopy(world_profile)
        del malformed["world"][axis]
        assert not PROFILE_VALIDATOR.is_valid(malformed)
    malformed = deepcopy(world_profile)
    malformed["world"] = list(world_profile["world"].values())
    assert not PROFILE_VALIDATOR.is_valid(malformed)
    world_profile["world"] = None
    assert not PROFILE_VALIDATOR.is_valid(world_profile)


def test_world_report_separates_event_projection_and_response_coverage() -> None:
    record = report()
    ledger = json.loads(
        (FIXTURE_DIR.parent / "environment-premise-ledger.json").read_text(encoding="utf-8")
    )
    known_ids = {premise["id"] for premise in ledger["premises"]}
    premise_schema = REPORT_SCHEMA["properties"]["world"]["properties"]["environment_premise_ids"]
    assert set(premise_schema["items"]["enum"]) <= known_ids
    record["world"] = {
        "parameters": {
            "scheduler": "external_kill",
            "resources": "available",
            "service_response": "success_only",
        },
        "environment_premise_ids": ["io.trace-capture-fidelity"],
        "projection_available": True,
        "observed_effects": [{"sequence": 4, "kind": "request"}],
        "uncovered_responses": [{
            "request_sequence": 4,
            "kind": "aborted",
            "classification": "incomplete_execution",
        }],
        "terminal_postconditions_evaluated": False,
    }
    record["status"] = "unchecked"
    REPORT_VALIDATOR.validate(record)
    malformed = deepcopy(record)
    malformed["world"]["observed_effects"][0]["kind"] = "aborted"
    assert not REPORT_VALIDATOR.is_valid(malformed)
    malformed = deepcopy(record)
    malformed["world"]["uncovered_responses"][0]["kind"] = "commit"
    assert not REPORT_VALIDATOR.is_valid(malformed)
    malformed = deepcopy(record)
    malformed["world"]["uncovered_responses"][0]["classification"] = "model_unsupported"
    assert not REPORT_VALIDATOR.is_valid(malformed)
    malformed = deepcopy(record)
    malformed["world"]["uncovered_responses"][0]["request_sequence"] = 2**64
    assert not REPORT_VALIDATOR.is_valid(malformed)
    for premises in [[], ["missing-ledger-id"], ["io.fixed-input-stream"],
                     ["io.trace-capture-fidelity", "io.trace-capture-fidelity"]]:
        malformed = deepcopy(record)
        malformed["world"]["environment_premise_ids"] = premises
        assert not REPORT_VALIDATOR.is_valid(malformed)


def test_boundary_document_names_out_of_scope_and_recheck() -> None:
    doc = (ROOT / "docs/EFFECT_TRACE_PROFILE.md").read_text(encoding="utf-8")
    for phrase in [
        "not a deductive proof",
        "OS, filesystem, network, signal, process, loader",
        "runtime_observed: false",
        "agent-generated trace",
        "Consumer-side recheck",
        "finite_runtime_observation_not_deductive_proof",
    ]:
        assert phrase in doc


@pytest.mark.parametrize(("profile_name", "trace_name"), [
    ("ideal", "valid"), ("partial", "partial"),
    ("exhaustion", "exhaustion"), ("kill", "kill"),
])
def test_write_profiles_and_traces_conform(profile_name: str, trace_name: str) -> None:
    write_profile = json.loads((FIXTURE_DIR / f"world_write_{profile_name}_profile.json").read_text())
    write_trace = json.loads((FIXTURE_DIR / f"world_write_{trace_name}_trace.json").read_text())
    PROFILE_VALIDATOR.validate(write_profile)
    TRACE_VALIDATOR.validate(write_trace)


@pytest.mark.parametrize("path", [
    "effect_domain", "operation", "event_vocabulary.request",
    "event_vocabulary.response", "always_invariants", "terminal_postconditions",
])
def test_read_write_profile_fields_cannot_mix(path: str) -> None:
    write_profile = json.loads((FIXTURE_DIR / "world_write_ideal_profile.json").read_text())
    for base, other in [(PROFILE, write_profile), (write_profile, PROFILE)]:
        mixed = deepcopy(base)
        if "." in path:
            parent, key = path.split(".")
            mixed[parent][key] = other[parent][key]
        else:
            mixed[path] = other[path]
        assert not PROFILE_VALIDATOR.is_valid(mixed)


@pytest.mark.parametrize(("observation", "uncovered", "classification"), [
    ("error_response", "error_response", "model_unsupported"),
    ("partial_commit", "partial_write", "model_unsupported"),
    ("resource_exhausted", "resource_exhausted", "model_unsupported"),
    ("request", "no_response", "incomplete_execution"),
    ("request", "aborted", "incomplete_execution"),
])
def test_write_world_report_vocabulary(
    observation: str, uncovered: str, classification: str
) -> None:
    record = report()
    record["world"] = {
        "parameters": {
            "scheduler": "external_kill" if uncovered == "aborted" else "uninterrupted",
            "resources": "available",
            "service_response": "success_only",
        },
        "environment_premise_ids": ["io.trace-capture-fidelity", "io.write-commit-observability"],
        "projection_available": True,
        "observed_effects": [{"sequence": 1, "kind": "state_commit"}, {"sequence": 4, "kind": observation}],
        "uncovered_responses": [{
            "request_sequence": 3, "kind": uncovered, "classification": classification,
        }],
        "terminal_postconditions_evaluated": False,
    }
    record["status"] = "unchecked"
    REPORT_VALIDATOR.validate(record)
    record["world"]["uncovered_responses"][0]["classification"] = (
        "model_unsupported" if classification == "incomplete_execution" else "incomplete_execution"
    )
    assert not REPORT_VALIDATOR.is_valid(record)


@pytest.mark.parametrize(("axis", "invalid"), [
    ("scheduler", "sometimes_killed"),
    ("resources", "exhausted"),
    ("service_response", "partial_only"),
])
def test_new_world_enums_are_closed_in_profile_and_report(axis: str, invalid: str) -> None:
    write_profile = json.loads((FIXTURE_DIR / "world_write_exhaustion_profile.json").read_text())
    record = report()
    record["world"] = {
        "parameters": write_profile["world"],
        "environment_premise_ids": [
            "io.trace-capture-fidelity", "io.write-commit-observability",
            "io.resource-exhaustion-reporting",
        ],
        "projection_available": True,
        "observed_effects": [{"sequence": 4, "kind": "resource_exhausted"}],
        "uncovered_responses": [],
        "terminal_postconditions_evaluated": False,
    }
    PROFILE_VALIDATOR.validate(write_profile)
    REPORT_VALIDATOR.validate(record)
    write_profile["world"][axis] = invalid
    assert not PROFILE_VALIDATOR.is_valid(write_profile)
    assert not REPORT_VALIDATOR.is_valid(record)


@pytest.mark.parametrize("path", [
    "profile_id", "consumer_recheck.procedure", "consumer_recheck.reason",
    "assumptions.os.0", "assumptions.runtime.0", "assumptions.loader.0",
])
def test_trimmed_metadata_matches_rust_profile_validation(path: str) -> None:
    write_profile = json.loads((FIXTURE_DIR / "world_write_ideal_profile.json").read_text())
    target = write_profile
    parts = path.split(".")
    for part in parts[:-1]:
        target = target[part]
    key = int(parts[-1]) if parts[-1].isdigit() else parts[-1]
    for invalid in ["", "\u0085text", "text\n", "text\u3000"]:
        target[key] = invalid
        assert not PROFILE_VALIDATOR.is_valid(write_profile)
    target[key] = "\ufefftext\ncontinued"
    PROFILE_VALIDATOR.validate(write_profile)


def test_report_envelope_has_closed_objects_and_unsigned_counts() -> None:
    record = report()
    for key in ["total_event_count", "observable_event_count", "internal_event_count"]:
        for invalid in [-1, 2**64]:
            assert not REPORT_VALIDATOR.is_valid({**record, key: invalid})
        REPORT_VALIDATOR.validate({**record, key: 2**64 - 1})
    assert not REPORT_VALIDATOR.is_valid(list(record.values()))
    assert not REPORT_VALIDATOR.is_valid({**record, "failures": [["failure", "detail"]]})
    assert not REPORT_VALIDATOR.is_valid({**record, "failures": [{"kind": "", "detail": ""}]})
