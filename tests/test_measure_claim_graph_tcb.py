"""Deterministic measurement checks for the claim-graph TCB inventory."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys

import pytest

from scripts.measure_claim_graph_tcb import check_schema_budget

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/measure_claim_graph_tcb.py"
STATUS_KEYS = {"checked", "assumed", "unchecked", "unsupported", "inconsistent"}
EXTERNAL_KINDS = {"external_repo", "external_tool", "platform"}


def measure() -> dict:
    output = subprocess.run(
        [sys.executable, str(SCRIPT), "--format", "json"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(output.stdout)


def test_measurement_shape_determinism_and_edge_one_totals() -> None:
    report = measure()
    assert measure() == report
    assert report["inventory"] == "mumei.claim-graph-tcb-inventory/v1"
    assert report["commit"] is None or isinstance(report["commit"], str)
    assert report["components"]
    assert len(report["edges"]) == 9

    edge_one = next(
        edge
        for edge in report["edges"]
        if (edge["from"], edge["to"]) == ("source_atom", "hir")
    )
    checked = edge_one["statuses"]["checked"]["mumei_code"]
    assert checked["rs_files"] > 0
    assert checked["nonblank_lines"] > 0
    assumed = edge_one["statuses"]["assumed"]["mumei_code"]
    assert assumed["components"] == []
    assert assumed["rs_files"] == 0
    assert assumed["nonblank_lines"] == 0

    for edge in report["edges"]:
        assert set(edge["statuses"]) == STATUS_KEYS
        for status in STATUS_KEYS:
            status_report = edge["statuses"][status]
            assert set(status_report["external"]) == EXTERNAL_KINDS
            for kind in EXTERNAL_KINDS:
                external = status_report["external"][kind]
                assert external["count"] == len(external["ids"])


def test_measurement_uses_null_commit_when_git_is_unavailable() -> None:
    output = subprocess.run(
        [sys.executable, str(SCRIPT), "--format", "json"],
        cwd=ROOT,
        env={"PATH": ""},
        check=True,
        capture_output=True,
        text=True,
    )
    assert json.loads(output.stdout)["commit"] is None


def test_schema_budget_cli_passes() -> None:
    result = subprocess.run(
        [sys.executable, str(SCRIPT), "--check-schema-budget"],
        cwd=ROOT,
        check=False,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    assert "schema budget check passed" in result.stdout


def test_schema_budget_rejects_unregistered_schema_file(tmp_path: Path) -> None:
    schema_dir = tmp_path / "schema"
    schema_dir.mkdir()
    (schema_dir / "registered.schema.json").write_text("{}", encoding="utf-8")
    (schema_dir / "unregistered.schema.json").write_text("{}", encoding="utf-8")
    inventory = {
        "schema_budget": {
            "max_active": 1,
            "budget_history": [{"max_active": 1}],
            "schemas": [
                {
                    "file": "schema/registered.schema.json",
                    "status": "active",
                }
            ],
        }
    }

    errors = check_schema_budget(tmp_path, inventory)

    assert "unregistered schema files: schema/unregistered.schema.json" in errors


def test_schema_budget_rejects_active_count_over_budget(tmp_path: Path) -> None:
    schema_dir = tmp_path / "schema"
    schema_dir.mkdir()
    schema_files = ("first.schema.json", "second.schema.json")
    for schema_file in schema_files:
        (schema_dir / schema_file).write_text("{}", encoding="utf-8")
    inventory = {
        "schema_budget": {
            "max_active": 1,
            "budget_history": [{"max_active": 1}],
            "schemas": [
                {"file": f"schema/{schema_file}", "status": "active"}
                for schema_file in schema_files
            ],
        }
    }

    errors = check_schema_budget(tmp_path, inventory)

    assert "active schema count 2 does not equal max_active 1" in errors


@pytest.mark.parametrize(
    ("status", "expected_status"),
    [(None, "None"), ("unknown", "'unknown'")],
    ids=("missing-status", "unknown-status"),
)
def test_schema_budget_rejects_missing_or_unknown_status(
    tmp_path: Path, status: str | None, expected_status: str
) -> None:
    schema_dir = tmp_path / "schema"
    schema_dir.mkdir()
    (schema_dir / "example.schema.json").write_text("{}", encoding="utf-8")
    schema_entry = {"file": "schema/example.schema.json"}
    if status is not None:
        schema_entry["status"] = status
    inventory = {
        "schema_budget": {
            "max_active": 0,
            "budget_history": [{"max_active": 0, "reason": "fixture"}],
            "schemas": [schema_entry],
        }
    }

    errors = check_schema_budget(tmp_path, inventory)

    expected_error = (
        f"schema_budget.schemas[0] file 'schema/example.schema.json' "
        f"has status {expected_status}"
    )
    assert any(expected_error in error for error in errors)


@pytest.mark.parametrize(
    "invalid_history_entry",
    [
        {"max_active": 0, "reason": ""},
        {"max_active": 0},
    ],
    ids=("empty-reason", "missing-reason"),
)
def test_schema_budget_rejects_empty_or_missing_history_reason(
    tmp_path: Path, invalid_history_entry: dict[str, int | str]
) -> None:
    schema_dir = tmp_path / "schema"
    schema_dir.mkdir()
    (schema_dir / "example.schema.json").write_text("{}", encoding="utf-8")
    inventory = {
        "schema_budget": {
            "max_active": 0,
            "budget_history": [
                invalid_history_entry,
                {"max_active": 0, "reason": "valid history entry"},
            ],
            "schemas": [
                {
                    "file": "schema/example.schema.json",
                    "status": "deprecated",
                }
            ],
        }
    }

    errors = check_schema_budget(tmp_path, inventory)

    assert (
        "schema_budget.budget_history[0].reason must be a non-empty string"
    ) in errors
