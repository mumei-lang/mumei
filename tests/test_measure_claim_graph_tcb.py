"""Deterministic measurement checks for the claim-graph TCB inventory."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys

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
