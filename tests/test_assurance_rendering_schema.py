"""Contract gates for the persona-specific assurance rendering projection.

These fixtures validate rendering discipline only. They do not create proof,
evidence promotion, implementation approval, or host-language correspondence.
"""
from __future__ import annotations

import json
import os
import re
import subprocess
from collections import Counter
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_PATH = ROOT / "schema" / "assurance-rendering.schema.json"
FIXTURE_DIR = ROOT / "tests" / "fixtures" / "assurance-rendering"
SCHEMA = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA)
FIXTURES = {
    path.name: json.loads(path.read_text(encoding="utf-8"))
    for path in sorted(FIXTURE_DIR.glob("*.json"))
}

VALID_FIXTURES = {
    "machine-valid.json",
    "practitioner-valid.json",
    "practitioner-counterexample-valid.json",
    "adopter-valid.json",
}
INVALID_FIXTURES = {
    "missing-unsupported-count.invalid.json": "schema",
    "unknown-count-mismatch.invalid.json": "count_mismatch",
    "unknown-promoted.invalid.json": "hidden_gap_state",
    "unsupported-promoted.invalid.json": "hidden_gap_state",
    "unchecked-promoted.invalid.json": "hidden_gap_state",
    "stale-promoted.invalid.json": "hidden_gap_state",
    "stale-carries-semantic-profile.invalid.json": "stale_semantic_profile",
    "observation-contradiction-hidden.invalid.json": "hidden_negative_signal",
    "negative-controls-weak-hidden.invalid.json": "hidden_negative_signal",
    "external-check-failed-hidden.invalid.json": "hidden_negative_signal",
}
EXPECTED_FIXTURES = VALID_FIXTURES | set(INVALID_FIXTURES)
GAP_STATES = {"unknown", "unsupported", "stale", "unchecked"}
SUCCESS_WORDS = re.compile(r"\b(?:verified|passed|proven|correct|safe)\b", re.IGNORECASE)
NEGATION_WORDS = re.compile(r"\b(?:not|unestablished|unknown|unchecked|unsupported|stale|failed)\b", re.IGNORECASE)


def schema_errors(document: dict) -> list[str]:
    return [error.message for error in VALIDATOR.iter_errors(document)]


def contract_errors(document: dict) -> list[str]:
    errors = schema_errors(document)
    if errors:
        return ["schema"]

    items = document["items"]
    actual = Counter(item["state"] for item in items)
    expected = {state: count for state, count in document["by_state"].items() if count}
    if actual != expected:
        errors.append("count_mismatch")

    for item in items:
        state = item["state"]
        non_established = item["scope"]["non_established"]
        summary = item["presentation"]["summary"]

        if state in GAP_STATES:
            success_framing = SUCCESS_WORDS.search(summary) and not NEGATION_WORDS.search(summary)
            if not non_established or success_framing:
                errors.append("hidden_gap_state")
        if state == "stale" and "semantic_profile" in item:
            errors.append("stale_semantic_profile")
        if state == "deductively_established" and "semantic_profile" not in item:
            errors.append("missing_required_semantic_profile")

        observation = item.get("observation")
        if observation and observation["contradicting"] > 0:
            if not any("contrad" in boundary.lower() for boundary in non_established):
                errors.append("hidden_negative_signal")

        controls = item.get("negative_controls")
        if controls and (
            controls["status"] in {"weak", "inconclusive"}
            or controls["survived"] > 0
            or controls["unanalyzable"] > 0
        ):
            signal_text = " ".join(non_established).lower()
            if not any(word in signal_text for word in ("weak", "inconclusive", "surviv", "unanalyz", "untested")):
                errors.append("hidden_negative_signal")

        external = item.get("external_check")
        if external and external["reported_outcome"] in {"failed", "inconclusive"}:
            signal_text = " ".join(non_established).lower()
            if external["reported_outcome"] not in signal_text or "revalid" not in signal_text:
                errors.append("hidden_negative_signal")

    return sorted(set(errors))


def test_schema_is_valid_json_schema() -> None:
    jsonschema.Draft202012Validator.check_schema(SCHEMA)


def test_expected_fixture_set_is_complete() -> None:
    assert set(FIXTURES) == EXPECTED_FIXTURES


@pytest.mark.parametrize("name", sorted(VALID_FIXTURES))
def test_valid_rendering_fixtures(name: str) -> None:
    assert contract_errors(FIXTURES[name]) == []


@pytest.mark.parametrize(("name", "reason"), sorted(INVALID_FIXTURES.items()))
def test_negative_rendering_fixtures(name: str, reason: str) -> None:
    assert reason in contract_errors(FIXTURES[name])


def test_machine_fixture_preserves_machine_unknown_over_cell_payload() -> None:
    row = next(item for item in FIXTURES["machine-valid.json"]["items"] if item["claim"] == "machine_lift")
    assert row["state"] == "unknown"
    assert row["correspondence"]["status"] == "unchecked"
    assert FIXTURES["machine-valid.json"]["by_state"]["unknown"] == 1


def test_counterexample_fixture_preserves_fidelity_and_replay_reference() -> None:
    row = next(
        item
        for item in FIXTURES["practitioner-counterexample-valid.json"]["items"]
        if item["state"] == "inconsistent"
    )
    assert row["failure_context"]["counterexample_fidelity"] == "exact"
    assert row["failure_context"]["counterexample_artifact"]["path"] == "report.json"
    assert row["failure_context"]["replay_command"].startswith("mumei verify ")


def test_success_rows_remain_scope_qualified() -> None:
    for fixture_name in sorted(VALID_FIXTURES):
        for item in FIXTURES[fixture_name]["items"]:
            if item["state"] == "deductively_established":
                assert item["scope"]["established"]
                assert item["scope"]["non_established"]
                assert item["semantic_profile"]["schema"] == "mumei.evidence-generation/v1"


def schema_mutation_cases() -> list[tuple[str, dict]]:
    unknown_schema = deepcopy(FIXTURES["machine-valid.json"])
    unknown_schema["schema"] = "mumei.assurance-rendering/v2"

    extra_field = deepcopy(FIXTURES["machine-valid.json"])
    extra_field["x_future_field"] = "not part of v1"

    missing_adoption = deepcopy(FIXTURES["adopter-valid.json"])
    del missing_adoption["adoption"]

    empty_effectiveness = deepcopy(FIXTURES["adopter-valid.json"])
    empty_effectiveness["adoption"]["measured_effectiveness"] = []

    wrong_mapping = deepcopy(FIXTURES["machine-valid.json"])
    wrong_mapping["source"]["mapping_revision"] = "mumei.assurance-rendering-map/v0"

    missing_next_action = deepcopy(FIXTURES["practitioner-valid.json"])
    missing_next_action["items"][0]["presentation"]["next_actions"] = []

    missing_provenance = deepcopy(FIXTURES["machine-valid.json"])
    missing_provenance["items"][0]["provenance"] = []

    return [
        ("unknown_schema", unknown_schema),
        ("unknown_additional_field", extra_field),
        ("adopter_missing_adoption", missing_adoption),
        ("adopter_empty_measured_effectiveness", empty_effectiveness),
        ("wrong_mapping_revision", wrong_mapping),
        ("practitioner_missing_next_action", missing_next_action),
        ("machine_missing_provenance", missing_provenance),
    ]


SCHEMA_MUTATION_CASES = schema_mutation_cases()


@pytest.mark.parametrize(
    ("name", "document"),
    SCHEMA_MUTATION_CASES,
    ids=[name for name, _ in SCHEMA_MUTATION_CASES],
)
def test_schema_versioning_and_required_shape_mutations(name: str, document: dict) -> None:
    assert schema_errors(document), name


def _find_mumei_binary() -> Path | None:
    for candidate in (
        ROOT / "target" / "debug" / "mumei",
        ROOT / "target" / "release" / "mumei",
    ):
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    return None


@pytest.mark.parametrize("audience", ["machine", "practitioner", "adopter"])
def test_cli_emitted_assurance_rendering_satisfies_schema_and_contract(
    tmp_path: Path, audience: str
) -> None:
    binary = _find_mumei_binary()
    if binary is None:
        pytest.skip("compiled mumei binary not present in target/{debug,release}")

    source = tmp_path / "sample.mm"
    source.write_text(
        "atom increment(n: i64) -> i64\n"
        "  requires: n >= 0;\n"
        "  ensures: result == n + 1;\n"
        "  effects: [];\n"
        "  body: n + 1;\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / f"out-{audience}"

    verify_proc = subprocess.run(
        [str(binary), "verify", "sample.mm", "--proof-cert"],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        check=False,
    )
    assert verify_proc.returncode == 0, verify_proc.stderr

    claims_proc = subprocess.run(
        [
            str(binary),
            "claims",
            "sample.mm",
            "--out-dir",
            str(out_dir),
            "--assurance-rendering",
            audience,
        ],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        check=False,
    )
    assert claims_proc.returncode == 0, claims_proc.stderr

    rendering_path = out_dir / "assurance-rendering.json"
    assert rendering_path.is_file()
    document = json.loads(rendering_path.read_text(encoding="utf-8"))
    assert document["audience"] == audience
    assert schema_errors(document) == []
    assert contract_errors(document) == []
