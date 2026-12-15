#!/usr/bin/env python3
"""Fail-closed release tag validation for version tags.

The cryptographic trust root is the SSH allowed-signers file read from
``origin/main`` at workflow runtime, not from the tagged commit alone.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

TAG_RE = re.compile(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?$")
SIGNATURE_RE = re.compile(r"^-----BEGIN SSH SIGNATURE-----$", re.MULTILINE)
SIGNERS_PATH = ".github/release-signing-keys"


def git(repo: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True,
        text=True,
        errors="replace",
        check=False,
    )
    if check and result.returncode != 0:
        raise RuntimeError(result.stderr.strip() or f"git {' '.join(args)} failed")
    return result


def cargo_version(repo: Path, commit: str) -> str | None:
    result = git(repo, "show", f"{commit}:Cargo.toml", check=False)
    if result.returncode != 0:
        return None
    match = re.search(r'^version\s*=\s*"([^"]+)"', result.stdout, re.MULTILINE)
    return match.group(1) if match else None


def validate(repo: Path, tag: str) -> list[str]:
    problems: list[str] = []
    if not TAG_RE.fullmatch(tag):
        return [f"tag {tag} is not a semantic version tag"]

    tag_ref = f"refs/tags/{tag}"
    object_type = git(repo, "cat-file", "-t", tag_ref, check=False)
    if object_type.returncode != 0:
        return [f"tag {tag} does not exist in the release checkout"]
    if object_type.stdout.strip() != "tag":
        problems.append(f"tag {tag} is lightweight; an annotated signed tag is required")
        tag_object = ""
    else:
        tag_object = git(repo, "cat-file", "-p", tag_ref).stdout
        if not SIGNATURE_RE.search(tag_object):
            problems.append(f"tag {tag} has no SSH signature section")

    commit_result = git(repo, "rev-parse", f"{tag_ref}^{{commit}}", check=False)
    if commit_result.returncode != 0:
        problems.append(f"tag {tag} does not resolve to a commit")
        target_commit = None
    else:
        target_commit = commit_result.stdout.strip()

    expected_version = tag.removeprefix("v")
    actual_version = cargo_version(repo, target_commit) if target_commit else None
    if actual_version != expected_version:
        problems.append(
            f"tag {tag} expects Cargo.toml version {expected_version}, found {actual_version or 'unreadable'}"
        )

    main_exists = git(repo, "rev-parse", "--verify", "origin/main", check=False)
    if main_exists.returncode != 0:
        problems.append("origin/main is unavailable; release tags must be checked against main")
    elif target_commit:
        ancestor = git(repo, "merge-base", "--is-ancestor", target_commit, "origin/main", check=False)
        if ancestor.returncode != 0:
            problems.append(f"tag {tag} commit is not on origin/main")

    if not SIGNATURE_RE.search(tag_object):
        return problems

    signers = git(repo, "show", f"origin/main:{SIGNERS_PATH}", check=False)
    if signers.returncode != 0 or not signers.stdout.strip():
        problems.append(f"trusted release signing keys are missing from origin/main:{SIGNERS_PATH}")
        return problems

    with tempfile.TemporaryDirectory(prefix="mumei-release-signers-") as tmp:
        allowed_signers = Path(tmp) / "allowed-signers"
        allowed_signers.write_text(signers.stdout, encoding="utf-8")
        verified = git(
            repo,
            "-c",
            f"gpg.ssh.allowedSignersFile={allowed_signers}",
            "tag",
            "-v",
            tag,
            check=False,
        )
    if verified.returncode != 0:
        problems.append(f"tag {tag} signature does not verify against trusted release signing keys")
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--tag", required=True)
    args = parser.parse_args()

    problems = validate(args.repo.resolve(), args.tag)
    if problems:
        for problem in problems:
            print(f"::error::{problem}")
        return 1
    print(f"Tag {args.tag} matches the package version, is on origin/main, and has a verified signature.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
