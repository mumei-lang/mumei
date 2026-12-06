"""Check that each Python test file has a whole-file CI pytest lane."""

from __future__ import annotations

import re
import shlex
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
PYTEST = re.compile(r"python(?:3(?:\.\d+)?)? -m pytest(?:\s|$)")
TEST_PATH = re.compile(r"tests/(?:[\w-]+/)*test_[\w-]+\.py")
REPORT_FLAGS = {"-q", "-v", "-vv", "--tb=short"}
CONTRACT_ACTION = "./.github/actions/contract-vocabulary"


def pytest_paths(command: str) -> set[str]:
    paths = set()
    for line in command.replace("\\\n", " ").splitlines():
        match = PYTEST.match(line.strip())
        if not match:
            continue
        try:
            words = shlex.split(line.strip()[match.end():], comments=True)
        except ValueError:
            continue
        selectors = {word.removeprefix("./") for word in words if word not in REPORT_FLAGS}
        if all(path in {"tests", "tests/"} or TEST_PATH.fullmatch(path) for path in selectors):
            paths.update(selectors or {"tests/"})
    return paths


def unregistered_tests(root: Path) -> list[str]:
    paths = set()
    workflows = root / ".github" / "workflows"
    for workflow in (*workflows.glob("*.yml"), *workflows.glob("*.yaml")):
        document = yaml.safe_load(workflow.read_text(encoding="utf-8"))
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
    files = (root / "tests").rglob("test_*.py")
    return sorted(path.relative_to(root).as_posix() for path in files if path.relative_to(root).as_posix() not in paths)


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
