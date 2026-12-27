#!/usr/bin/env python3
"""Measure the current first-run and verification UX surface.

The script is evidence collection only: it does not change the verifier or
interpret a nonzero verifier exit as a harness failure. It writes sanitized
stdout/stderr artifacts, a machine-readable baseline and a Markdown summary.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

METRICS_RE = re.compile(rb"\[metrics\]")
DEBUG_RE = re.compile(rb"\b(?:LossEntry|LossComponent)\s*\{")
ANSI_RE = re.compile(rb"\x1b\[[0-9;]*m")

SUCCESS_MM = """atom increment(n: i64) -> i64
requires: n >= 0;
ensures: result > n;
effects: [];
body: n + 1;
"""

WITHDRAW_MM = """atom withdraw(balance: i64, amount: i64) -> i64
requires: balance >= 0 && amount >= 0;
ensures: result >= 0;
effects: [];
body: balance - amount;
"""

CONTRADICTION_MM = """atom identity(x: i64) -> i64
requires: x > 0 && x < 0;
ensures: result == x;
effects: [];
body: x;
"""

PARSE_ERROR_MM = """atom broken(x: i64) -> i64
requires: x >= 0
ensures: result == x;
effects: [];
body: x;
"""

UNSUPPORTED_NESTED_ARRAY_MM = """atom nested(xs: [[i64]]) -> i64
requires: true;
ensures: result >= 0;
effects: [];
body: 0;
"""

VERIFY_CASES = {
    "success": SUCCESS_MM,
    "withdraw_refuted": WITHDRAW_MM,
    "contradictory_spec": CONTRADICTION_MM,
    "parse_error": PARSE_ERROR_MM,
    "unsupported_nested_array": UNSUPPORTED_NESTED_ARRAY_MM,
}


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def sanitize_bytes(data: bytes, replacements: dict[str, str]) -> bytes:
    text = data.decode("utf-8", errors="replace")
    for old, new in sorted(replacements.items(), key=lambda item: len(item[0]), reverse=True):
        if old:
            text = text.replace(old, new)
    return text.encode("utf-8")


def tree_snapshot(root: Path) -> dict[str, dict[str, Any]]:
    snapshot: dict[str, dict[str, Any]] = {}
    if not root.exists():
        return snapshot
    for path in sorted(item for item in root.rglob("*") if item.is_file()):
        rel = path.relative_to(root).as_posix()
        try:
            size = path.stat().st_size
            snapshot[rel] = {"size": size, "sha256": sha256_file(path)}
        except OSError:
            continue
    return snapshot


def tree_diff(before: dict[str, dict[str, Any]], after: dict[str, dict[str, Any]]) -> dict[str, list[str]]:
    created = sorted(path for path in after if path not in before)
    changed = sorted(
        path
        for path in after
        if path in before and after[path]["sha256"] != before[path]["sha256"]
    )
    deleted = sorted(path for path in before if path not in after)
    return {"created": created, "changed": changed, "deleted": deleted}


def count_help_commands(help_text: bytes) -> int | None:
    lines = help_text.decode("utf-8", errors="replace").splitlines()
    try:
        start = lines.index("Commands:") + 1
        end = lines.index("Arguments:", start)
    except ValueError:
        return None
    return sum(1 for line in lines[start:end] if re.match(r"^  [a-z][a-z0-9-]*\s", line))


class BaselineRunner:
    def __init__(self, binary: Path, output_dir: Path):
        self.binary = binary.resolve()
        self.output_dir = output_dir
        self.artifacts_dir = output_dir / "artifacts"
        self.temp_root = Path(tempfile.mkdtemp(prefix="mumei-ux-baseline-"))
        self.replacements = {
            str(self.temp_root): "<baseline-temp>",
            str(self.binary): "<mumei-bin>",
            str(self.binary.parent): "<mumei-bin-dir>",
            str(Path.home()): "<home>",
        }
        self.invocations: list[dict[str, Any]] = []
        self.cases: list[dict[str, Any]] = []

    def cleanup(self) -> None:
        shutil.rmtree(self.temp_root, ignore_errors=True)

    def run_command(self, case: str, name: str, args: list[str], cwd: Path) -> dict[str, Any]:
        before = tree_snapshot(cwd)
        started = time.monotonic()
        result = subprocess.run(
            [str(self.binary), *args],
            cwd=cwd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
            timeout=30,
        )
        wall_seconds = time.monotonic() - started
        after = tree_snapshot(cwd)
        diff = tree_diff(before, after)

        stdout = sanitize_bytes(result.stdout, self.replacements)
        stderr = sanitize_bytes(result.stderr, self.replacements)
        artifact_base = self.artifacts_dir / case
        artifact_base.mkdir(parents=True, exist_ok=True)
        stdout_path = artifact_base / f"{name}.stdout.txt"
        stderr_path = artifact_base / f"{name}.stderr.txt"
        stdout_path.write_bytes(stdout)
        stderr_path.write_bytes(stderr)

        parsed_json: dict[str, Any] | None = None
        json_error: str | None = None
        try:
            candidate = json.loads(stdout.decode("utf-8"))
            if isinstance(candidate, dict):
                parsed_json = candidate
        except (UnicodeDecodeError, json.JSONDecodeError):
            json_error = "stdout is not a JSON object"

        entry = {
            "case": case,
            "name": name,
            "argv": ["<mumei-bin>", *args],
            "cwd": cwd.relative_to(self.temp_root).as_posix() if cwd.is_relative_to(self.temp_root) else "<outside-temp>",
            "exit_code": result.returncode,
            "wall_seconds": round(wall_seconds, 6),
            "stdout_bytes": len(stdout),
            "stderr_bytes": len(stderr),
            "stdout_lines": stdout.count(b"\n"),
            "stderr_lines": stderr.count(b"\n"),
            "stdout_sha256": sha256_bytes(stdout),
            "stderr_sha256": sha256_bytes(stderr),
            "stdout_artifact": stdout_path.relative_to(self.output_dir).as_posix(),
            "stderr_artifact": stderr_path.relative_to(self.output_dir).as_posix(),
            "ansi_escape_bytes": len(ANSI_RE.findall(stdout + stderr)),
            "internal_metrics_present": bool(METRICS_RE.search(stdout + stderr)),
            "debug_representation_present": bool(DEBUG_RE.search(stdout + stderr)),
            "json_top_level_key_count": len(parsed_json) if parsed_json is not None else None,
            "json_parse_note": json_error if parsed_json is None else None,
            "file_changes": diff,
        }
        self.invocations.append(entry)
        return entry

    def run_verify_case(self, case: str, source: str, json_mode: bool) -> None:
        mode = "json" if json_mode else "human"
        case_id = f"{case}_{mode}"
        root = self.temp_root / case_id
        root.mkdir(parents=True)
        (root / "input.mm").write_text(source, encoding="utf-8")
        args = ["verify"]
        if json_mode:
            args.append("--json")
        args.append("input.mm")
        invocation = self.run_command(case_id, "verify", args, root)
        self.cases.append(
            {
                "id": case_id,
                "kind": "verify",
                "source_case": case,
                "mode": mode,
                "invocations": [invocation["name"]],
                "final_tree": tree_snapshot(root),
            }
        )

    def run_init_case(self) -> None:
        case_id = "init_verify"
        root = self.temp_root / case_id
        root.mkdir(parents=True)
        init_entry = self.run_command(case_id, "init", ["init", "sample"], root)
        project = root / "sample"
        if project.is_dir():
            verify_entry = self.run_command(case_id, "verify", ["verify", "src/main.mm"], project)
            invocations = [init_entry["name"], verify_entry["name"]]
        else:
            invocations = [init_entry["name"]]
        self.cases.append(
            {
                "id": case_id,
                "kind": "init_verify",
                "invocations": invocations,
                "final_tree": tree_snapshot(root),
            }
        )

    def help_surface(self) -> dict[str, Any]:
        root = self.temp_root / "help_surface"
        root.mkdir(parents=True)
        entry = self.run_command("help_surface", "help", ["--help"], root)
        stdout_path = self.artifacts_dir / "help_surface" / "help.stdout.txt"
        help_bytes = stdout_path.read_bytes() if stdout_path.exists() else b""
        return {
            "top_level_command_count": count_help_commands(help_bytes),
            "invocation": entry["name"],
        }

    def binary_version(self) -> str:
        result = subprocess.run(
            [str(self.binary), "--version"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
            timeout=10,
        )
        return sanitize_bytes(result.stdout + result.stderr, self.replacements).decode(
            "utf-8", errors="replace"
        ).strip()


def build_markdown(report: dict[str, Any]) -> str:
    rows = []
    for invocation in report["invocations"]:
        rows.append(
            "| {case} | {name} | {exit_code} | {wall_seconds} | {stdout_bytes} | {stderr_bytes} | {json_keys} | {metrics} | {debug} |".format(
                case=invocation["case"],
                name=invocation["name"],
                exit_code=invocation["exit_code"],
                wall_seconds=invocation["wall_seconds"],
                stdout_bytes=invocation["stdout_bytes"],
                stderr_bytes=invocation["stderr_bytes"],
                json_keys=invocation["json_top_level_key_count"] if invocation["json_top_level_key_count"] is not None else "—",
                metrics="yes" if invocation["internal_metrics_present"] else "no",
                debug="yes" if invocation["debug_representation_present"] else "no",
            )
        )

    artifact_rows = []
    for artifact in report["digest_pins"]:
        artifact_rows.append(
            f"| `{artifact['path']}` | {artifact['size']} | `{artifact['sha256']}` |"
        )

    created_names = sorted(
        {
            path
            for invocation in report["invocations"]
            for path in invocation["file_changes"]["created"]
        }
    )
    metrics_count = sum(1 for invocation in report["invocations"] if invocation["internal_metrics_present"])
    debug_count = sum(1 for invocation in report["invocations"] if invocation["debug_representation_present"])
    init_verify = next(
        (
            invocation
            for invocation in report["invocations"]
            if invocation["case"] == "init_verify" and invocation["name"] == "verify"
        ),
        None,
    )

    lines = [
        "# UX baseline — first-run and verification output",
        "",
        f"Date: {report['created_at']}",
        f"Binary: `{report['binary_version']}`",
        "",
        "This is a local baseline measurement, not a performance benchmark or a product verdict.",
        "The raw stdout/stderr artifacts are sanitized before pinning; generated local paths are replaced with placeholders.",
        "",
        "## Invocation summary",
        "",
        "| case | invocation | exit | wall seconds | stdout bytes | stderr bytes | JSON keys | internal metrics | debug repr |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- |",
        *rows,
        "",
        "## Observed baseline facts",
        "",
        f"- Top-level command count derived from `mumei --help`: `{report['help_surface']['top_level_command_count']}`.",
        f"- `init -> verify` exit code: `{init_verify['exit_code'] if init_verify else 'not run'}`.",
        f"- Invocations containing `[metrics]` internal phase output: `{metrics_count}` of `{len(report['invocations'])}`.",
        f"- Invocations containing Rust debug representations: `{debug_count}` of `{len(report['invocations'])}`.",
        "- Created or changed working-tree entries observed across runs:",
    ]
    lines.extend(f"  - `{name}`" for name in created_names)
    lines.extend(
        [
            "",
            "## Digest pins",
            "",
            "SHA-256 pins cover the committed sanitized stdout/stderr artifacts. Generated file metadata is recorded in `baseline.json`; rerun the script with the same trusted binary to regenerate those files. These pins are evidence integrity pins, not proof certificates or compatibility contracts.",
            "",
            "| artifact | bytes | sha256 |",
            "| --- | ---: | --- |",
            *artifact_rows,
            "",
        ]
    )
    return "\n".join(lines)


def digest_pins(output_dir: Path) -> list[dict[str, Any]]:
    pins = []
    artifacts = output_dir / "artifacts"
    for path in sorted(item for item in artifacts.rglob("*") if item.is_file()):
        rel = path.relative_to(output_dir).as_posix()
        data = path.read_bytes()
        pins.append({"path": rel, "size": len(data), "sha256": sha256_bytes(data)})
    return pins


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mumei-bin", type=Path, required=True, help="trusted mumei binary to measure")
    parser.add_argument("--output-dir", type=Path, required=True, help="new output directory for baseline artifacts")
    parser.add_argument("--force", action="store_true", help="replace an existing output directory")
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    binary = args.mumei_bin.resolve()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        print(f"mumei binary is not executable: {binary}", file=sys.stderr)
        return 2
    output_dir = args.output_dir
    if output_dir.exists():
        if not args.force:
            print(f"output directory already exists: {output_dir}", file=sys.stderr)
            return 2
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True)
    runner = BaselineRunner(binary, output_dir)
    try:
        version = runner.binary_version()
        help_surface = runner.help_surface()
        runner.run_init_case()
        for case, source in VERIFY_CASES.items():
            for json_mode in (False, True):
                runner.run_verify_case(case, source, json_mode)
        report: dict[str, Any] = {
            "schema": "mumei.ux-baseline/v1",
            "created_at": datetime.now(timezone.utc).isoformat(),
            "binary_version": version,
            "help_surface": help_surface,
            "cases": runner.cases,
            "invocations": runner.invocations,
            "environment": {
                "ld_library_path_set": bool(os.environ.get("LD_LIBRARY_PATH")),
                "dyld_library_path_set": bool(os.environ.get("DYLD_LIBRARY_PATH")),
            },
        }
        report["digest_pins"] = digest_pins(output_dir)
        baseline_json = output_dir / "baseline.json"
        baseline_json.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        markdown = build_markdown(report)
        (output_dir / "README.md").write_text(markdown, encoding="utf-8")
        print(f"UX baseline written to {output_dir}")
        return 0
    finally:
        runner.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
