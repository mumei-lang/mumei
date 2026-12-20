from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

import pytest
from jsonschema import Draft202012Validator

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

from validate_environment_premise_ledger import SCHEMA_PATH, resolve_premise_refs, validate_ledger

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = ROOT / "tests" / "fixtures" / "environment-premise-ledger.json"
SCRIPT = ROOT / "scripts" / "validate_environment_premise_ledger.py"


@pytest.fixture
def ledger():
    return json.loads(SAMPLE.read_text(encoding="utf-8"))


def test_schema_and_exact_ordered_resolution(ledger):
    Draft202012Validator.check_schema(json.loads(SCHEMA_PATH.read_text(encoding="utf-8")))
    rows = resolve_premise_refs(["io.fixed-input-stream", "io.trace-capture-fidelity"], validate_ledger(ledger))
    assert [row["status"] for row in rows] == ["tested", "assumed"]


def test_wake_debt_premises_are_assumptions_not_schedule_observations(ledger):
    refs = ["concurrency.runtime-resources", "concurrency.waiter-scheduling"]
    rows = resolve_premise_refs(refs, validate_ledger(ledger))
    assert [row["status"] for row in rows] == ["assumed", "assumed"]


@pytest.mark.parametrize("key", ["schema_version", "premises"])
def test_missing_ledger_fields(ledger, key):
    del ledger[key]
    with pytest.raises(ValueError, match=r"\$: invalid ledger \(required\)"):
        validate_ledger(ledger)


@pytest.mark.parametrize(
    "key",
    ["id", "statement", "breaker", "status", "invalidation_impact", "scope", "dependent_evidence_refs"],
)
def test_missing_premise_fields(ledger, key):
    del ledger["premises"][0][key]
    with pytest.raises(ValueError, match=r"\$\.premises\[0\]: invalid ledger \(required\)"):
        validate_ledger(ledger)


def test_duplicate_id_with_different_content(ledger):
    ledger["premises"][1]["id"] = ledger["premises"][0]["id"]
    with pytest.raises(ValueError, match="duplicate premise ID"):
        validate_ledger(ledger)


@pytest.mark.parametrize("status", ["assumed", "tested", "measured", "expired", "invalidated"])
def test_confirmation_states_are_preserved(ledger, status):
    row = ledger["premises"][0]
    row["status"] = status
    assert resolve_premise_refs([row["id"]], validate_ledger(ledger))[0]["status"] == status


@pytest.mark.parametrize(
    ("field", "value", "rule"),
    [
        ("status", "proved", "enum"),
        ("id", " \t", "pattern"),
        ("dependent_evidence_refs", ["report", "report"], "uniqueItems"),
        ("dependent_evidence_refs", [42], "type"),
    ],
)
def test_invalid_premise_values(ledger, field, value, rule):
    ledger["premises"][0][field] = value
    with pytest.raises(ValueError, match=rf"\.\b{field}\b.*\({rule}\)"):
        validate_ledger(ledger)


def test_empty_ledger(ledger):
    ledger["premises"] = []
    index = validate_ledger(ledger)
    assert resolve_premise_refs([], index) == []
    with pytest.raises(ValueError, match="unknown premise ID"):
        resolve_premise_refs(["io.fixed-input-stream"], index)


@pytest.mark.parametrize(
    ("refs", "message"),
    [
        (["IO.fixed-input-stream"], "unknown premise ID"),
        (["io.fixed-input-stream"] * 2, "duplicate premise reference"),
        ([""], "expected a nonempty premise ID"),
        ([{}], "expected a nonempty premise ID"),
        (None, "expected a list"),
    ],
)
def test_invalid_references(ledger, refs, message):
    with pytest.raises(ValueError, match=message):
        resolve_premise_refs(refs, validate_ledger(ledger))


@pytest.mark.parametrize(
    ("scenario_json", "exit_code", "message"),
    [
        ('{"environment_premise_ids": ["io.fixed-input-stream"]}', 0, "validation passed"),
        ('{"environment_premise_ids": ["no-such-id"]}', 1, "unknown premise ID"),
        ('{"environment_premise_ids": [], "environment_premise_ids": []}', 1, "duplicate JSON object key"),
        ('{"unused": NaN}', 1, "non-finite JSON constant"),
        ('{"unused": Infinity}', 1, "non-finite JSON constant"),
        ('{"unused": -Infinity}', 1, "non-finite JSON constant"),
        ('{}', 0, "validation passed"),
        ("[", 1, "unreadable or malformed JSON"),
        ("[]", 1, "scenario must be a JSON object"),
    ],
)
def test_cli_checks_optional_scenario(tmp_path, scenario_json, exit_code, message):
    scenario = tmp_path / "scenario.json"
    scenario.write_text(scenario_json, encoding="utf-8")
    result = subprocess.run(
        [sys.executable, str(SCRIPT), str(SAMPLE), "--scenario", str(scenario)],
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode == exit_code
    assert message in result.stdout + result.stderr
