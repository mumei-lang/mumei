"""Check that each Python test file has a whole-file CI pytest lane."""

from __future__ import annotations

import re
import shlex
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
PYTEST = re.compile(r"python(?:3(?:\.\d+)?)? -m pytest(?:\s|$)")
TEST_PATH = re.compile(r"tests/(?:[\w-]+/)*(?:test_[\w-]*|[\w-]*_test)\.py")
REPORT_FLAGS = {"-q", "--quiet", "-v", "--verbose", "-vv", "--tb=short"}
CONTRACT_ACTION = "./.github/actions/contract-vocabulary"
SETUP_COMMANDS = {
    ("pip", "install", "--quiet", "pytest"),
    ("python", "-m", "pip", "install", "pytest", "pyyaml"),
    ("python3", "scripts/check_contract_vocabulary.py"),
    ("python3", "scripts/check_mcp_tool_contract.py"),
}


def pytest_paths(command: str) -> set[str]:
    paths = set()
    for line in command.replace("\\\n", " ").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        try:
            words = shlex.split(line, comments=True)
        except ValueError:
            return set()
        if tuple(words) in SETUP_COMMANDS:
            continue
        if not PYTEST.match(line):
            return set()
        selectors = {word.removeprefix("./") for word in words[3:] if word not in REPORT_FLAGS}
        if all(path in {"tests", "tests/"} or TEST_PATH.fullmatch(path) for path in selectors):
            paths.update(selectors or {"tests/"})
    return paths


def unregistered_tests(root: Path) -> list[str]:
    paths = set()
    workflows = root / ".github" / "workflows"
    for workflow in (*workflows.glob("*.yml"), *workflows.glob("*.yaml")):
        document = yaml.safe_load(workflow.read_text(encoding="utf-8"))
        if document.get("defaults", {}).get("run", {}).get("working-directory"):
            continue
        for job in document.get("jobs", {}).values():
            if "if" in job or job.get("defaults", {}).get("run", {}).get("working-directory"):
                continue
            for step in job.get("steps", []):
                if "if" in step or step.get("working-directory"):
                    continue
                paths.update(pytest_paths(step.get("run", "")))
                if step.get("uses") == CONTRACT_ACTION:
                    paths.update(pytest_paths(step["with"]["check_command"]))
    if paths & {"tests", "tests/"}:
        return []
    files = {
        path.relative_to(root).as_posix()
        for pattern in ("test_*.py", "*_test.py")
        for path in (root / "tests").rglob(pattern)
    }
    return sorted(files - paths)


def main() -> int:
    missing = unregistered_tests(ROOT)
    if missing:
        print("Python test files without a whole-file CI pytest lane:")
        print("\n".join(missing))
        return 1
    print("All Python test files have a whole-file CI pytest lane.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
