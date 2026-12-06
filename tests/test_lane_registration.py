import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_test_lane_registration import ROOT, pytest_paths, unregistered_tests


def test_repo_python_tests_have_ci_lanes():
    assert unregistered_tests(ROOT) == []


@pytest.mark.parametrize(
    ("command", "paths"),
    [
        ("python -m pytest -v", {"tests/"}),
        ("python -m pytest --verbose --quiet tests/feature_test.py", {"tests/feature_test.py"}),
        ("python3 -m pytest \\\n  tests/test_one.py ./tests/test_two.py -q", {"tests/test_one.py", "tests/test_two.py"}),
        ("python -m pytest tests/ -m unit", set()),
        ("python -m pytest tests/ -k working", set()),
        ("python -m pytest tests/test_one.py::test_first", set()),
        ("python -m pytest tests/ --collect-only", set()),
        ("python -m pytest tests/ --ignore=tests/test_one.py", set()),
        ("# python -m pytest tests/", set()),
        ("echo python -m pytest tests/", set()),
        ("if false; then\n  python -m pytest tests/\nfi", set()),
        ("cat <<'EOF'\npython -m pytest tests/\nEOF", set()),
        ("exit 0\npython -m pytest tests/", set()),
        ("pip install --quiet pytest\npython -m pytest tests/test_one.py", {"tests/test_one.py"}),
    ],
)
def test_pytest_paths(command, paths):
    assert pytest_paths(command) == paths


def test_orphan_and_conditional_lane_are_detected(tmp_path):
    workflows = tmp_path / ".github" / "workflows"
    workflows.mkdir(parents=True)
    tests = tmp_path / "tests"
    tests.mkdir()
    (tests / "test_one.py").touch()
    (tests / "test_two.py").touch()
    (tests / "feature_test.py").touch()
    (workflows / "ci.yml").write_text(
        "jobs:\n  python:\n    steps:\n"
        "      - run: python -m pytest tests/test_one.py\n"
        "      - if: false\n        run: python -m pytest tests/test_two.py\n",
        encoding="utf-8",
    )
    assert unregistered_tests(tmp_path) == ["tests/feature_test.py", "tests/test_two.py"]
