import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

import measure_ux_baseline as baseline


def test_count_help_commands():
    text = b"""Usage: mumei [COMMAND]

Commands:
  verify   Verify
  init     Initialize
  help     Help

Arguments:
  [INPUT]
"""
    assert baseline.count_help_commands(text) == 3


def test_tree_diff_reports_created_changed_deleted(tmp_path):
    before = {
        "same": {"sha256": "1"},
        "changed": {"sha256": "old"},
        "deleted": {"sha256": "x"},
    }
    after = {
        "same": {"sha256": "1"},
        "changed": {"sha256": "new"},
        "created": {"sha256": "y"},
    }
    assert baseline.tree_diff(before, after) == {
        "created": ["created"],
        "changed": ["changed"],
        "deleted": ["deleted"],
    }


def test_sanitize_bytes_replaces_longest_paths_first():
    raw = b"/home/example/project/file and /home/example"
    assert baseline.sanitize_bytes(raw, {"/home/example": "<home>", "/home/example/project": "<case>"}) == b"<case>/file and <home>"
