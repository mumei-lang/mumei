#!/usr/bin/env python3
"""Measure Rust source size for the claim-graph trusted-base inventory."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_INVENTORY = ROOT / "inventory/claim-graph-tcb.v1.json"
STATUSES = ("checked", "assumed", "unchecked", "unsupported", "inconsistent")
EXTERNAL_KINDS = ("external_repo", "external_tool", "platform")


def rust_files_for_component(component: dict[str, Any]) -> set[Path]:
    files: set[Path] = set()
    for raw_path in component["paths"]:
        path = ROOT / raw_path
        if path.is_file():
            candidates = [path]
        elif path.is_dir():
            candidates = path.rglob("*.rs")
        else:
            raise ValueError(f"component path does not exist: {raw_path}")
        for candidate in candidates:
            if candidate.suffix != ".rs" or candidate.name == "tests.rs":
                continue
            relative = candidate.relative_to(ROOT)
            if "tests" not in relative.parts:
                files.add(candidate)
    return files


def nonblank_line_count(path: Path) -> int:
    return sum(
        1
        for line in path.read_text(encoding="utf-8").splitlines()
        if line.strip()
    )


def current_commit() -> str | None:
    try:
        result = subprocess.run(
            ["git", "rev-parse", "HEAD"],
            cwd=ROOT,
            capture_output=True,
            check=False,
            text=True,
        )
    except OSError:
        return None
    if result.returncode == 0:
        commit = result.stdout.strip()
        return commit or None
    return None


def measure(inventory_path: Path) -> dict[str, Any]:
    inventory = json.loads(inventory_path.read_text(encoding="utf-8"))
    components = {
        component["id"]: component
        for component in inventory["components"]
    }
    component_measurements: dict[str, dict[str, Any]] = {}
    component_files: dict[str, set[Path]] = {}
    for component_id in sorted(components):
        component = components[component_id]
        kind = component["kind"]
        if kind == "mumei_code":
            files = rust_files_for_component(component)
            component_files[component_id] = files
            component_measurements[component_id] = {
                "kind": kind,
                "rs_files": len(files),
                "nonblank_lines": sum(nonblank_line_count(path) for path in files),
            }
        else:
            component_measurements[component_id] = {"kind": kind}

    edge_measurements = []
    for edge in sorted(inventory["edges"], key=lambda item: (item["from"], item["to"])):
        status_measurements: dict[str, dict[str, Any]] = {}
        for status in STATUSES:
            referenced = edge["statuses"][status]
            code_ids = sorted(
                component_id
                for component_id in referenced
                if components[component_id]["kind"] == "mumei_code"
            )
            files = set().union(*(component_files[id_] for id_ in code_ids))
            external = {
                kind: sorted(
                    component_id
                    for component_id in referenced
                    if components[component_id]["kind"] == kind
                )
                for kind in EXTERNAL_KINDS
            }
            status_measurements[status] = {
                "mumei_code": {
                    "components": code_ids,
                    "rs_files": len(files),
                    "nonblank_lines": sum(nonblank_line_count(path) for path in files),
                },
                "external": {
                    kind: {"count": len(ids), "ids": ids}
                    for kind, ids in external.items()
                },
            }
        edge_measurements.append(
            {
                "from": edge["from"],
                "to": edge["to"],
                "statuses": status_measurements,
            }
        )

    return {
        "inventory": inventory["inventory"],
        "commit": current_commit(),
        "components": component_measurements,
        "edges": edge_measurements,
    }


def render_text(report: dict[str, Any]) -> str:
    lines = [
        f"Inventory: {report['inventory']}",
        f"Commit: {report['commit'] if report['commit'] is not None else 'null'}",
        "Components:",
    ]
    for component_id, component in report["components"].items():
        if component["kind"] == "mumei_code":
            lines.append(
                f"  {component_id}: {component['rs_files']} .rs files, "
                f"{component['nonblank_lines']} nonblank lines"
            )
        else:
            lines.append(f"  {component_id}: {component['kind']}")
    lines.append("Edges by status:")
    for edge in report["edges"]:
        for status in STATUSES:
            measurement = edge["statuses"][status]
            code = measurement["mumei_code"]
            external = measurement["external"]
            external_text = "; ".join(
                f"{kind}={item['count']} [{', '.join(item['ids'])}]"
                for kind, item in external.items()
            )
            lines.append(
                f"  {edge['from']} -> {edge['to']} [{status}]: "
                f"{code['rs_files']} .rs files, {code['nonblank_lines']} nonblank lines; "
                f"mumei_code=[{', '.join(code['components'])}]; {external_text}"
            )
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--inventory", default=str(DEFAULT_INVENTORY))
    parser.add_argument("--format", choices=("json", "text"), default="json")
    args = parser.parse_args()

    inventory_path = Path(args.inventory)
    if not inventory_path.is_absolute():
        inventory_path = Path.cwd() / inventory_path
    try:
        report = measure(inventory_path)
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as error:
        print(f"cannot measure claim-graph TCB inventory: {error}", file=sys.stderr)
        return 1

    if args.format == "json":
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(render_text(report))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
