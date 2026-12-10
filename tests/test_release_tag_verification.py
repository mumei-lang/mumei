from __future__ import annotations

import subprocess
from pathlib import Path

import pytest

from scripts.check_release_tag import validate


def git(repo: Path, *args: str) -> str:
    result = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode == 0, result.stderr
    return result.stdout.strip()


def commit_all(repo: Path, message: str = "fixture") -> str:
    git(repo, "add", ".")
    git(repo, "-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "-m", message)
    return git(repo, "rev-parse", "HEAD")


def generate_key(tmp_path: Path, name: str) -> tuple[Path, str]:
    key = tmp_path / name
    subprocess.run(
        ["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "release@example.com", "-f", str(key)],
        check=True,
        capture_output=True,
    )
    public_parts = key.with_suffix(".pub").read_text(encoding="utf-8").split()
    return key, f"release@example.com {public_parts[0]} {public_parts[1]}\n"


def sign_tag(repo: Path, key: Path, tag: str) -> None:
    git(
        repo,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "gpg.format=ssh",
        "-c",
        f"user.signingkey={key}",
        "tag",
        "-s",
        tag,
        "-m",
        "release",
    )


@pytest.fixture
def signed_repo(tmp_path: Path) -> tuple[Path, Path]:
    repo = tmp_path / "repo"
    repo.mkdir()
    git(repo, "init", "-q")
    key, allowed = generate_key(tmp_path, "release-key")
    (repo / "Cargo.toml").write_text('[package]\nversion = "0.7.5"\n', encoding="utf-8")
    (repo / ".github").mkdir()
    (repo / ".github" / "release-signing-keys").write_text(allowed, encoding="utf-8")
    main_commit = commit_all(repo)
    git(repo, "update-ref", "refs/remotes/origin/main", main_commit)
    sign_tag(repo, key, "v0.7.5")
    return repo, key


def test_verified_ssh_signed_tag_on_main_passes(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    assert validate(repo, "v0.7.5") == []


def test_version_is_read_from_tag_target_not_worktree(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    (repo / "Cargo.toml").write_text('[package]\nversion = "0.0.0"\n', encoding="utf-8")
    assert validate(repo, "v0.7.5") == []


def test_lightweight_tag_fails(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    git(repo, "tag", "-d", "v0.7.5")
    git(repo, "tag", "v0.7.5")
    problems = validate(repo, "v0.7.5")
    assert any("lightweight" in problem for problem in problems)


def test_unsigned_annotated_tag_fails(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    git(repo, "tag", "-d", "v0.7.5")
    git(
        repo,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "tag",
        "-a",
        "v0.7.5",
        "-m",
        "release",
    )
    problems = validate(repo, "v0.7.5")
    assert any("no SSH signature" in problem for problem in problems)


def test_version_mismatch_fails(signed_repo: tuple[Path, Path]) -> None:
    repo, key = signed_repo
    sign_tag(repo, key, "v0.7.6")
    problems = validate(repo, "v0.7.6")
    assert any("expects Cargo.toml version 0.7.6" in problem for problem in problems)


def test_tag_commit_must_be_on_origin_main(signed_repo: tuple[Path, Path]) -> None:
    repo, key = signed_repo
    (repo / "Cargo.toml").write_text('[package]\nversion = "0.7.6"\n', encoding="utf-8")
    commit_all(repo, "release candidate")
    sign_tag(repo, key, "v0.7.6")
    problems = validate(repo, "v0.7.6")
    assert any("not on origin/main" in problem for problem in problems)


def test_tampered_signed_tag_object_fails_even_with_signature_header(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    original = subprocess.run(
        ["git", "-C", str(repo), "cat-file", "-p", "refs/tags/v0.7.5"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    tampered = original.replace("release", "forged", 1)
    assert tampered != original
    object_id = subprocess.run(
        ["git", "-C", str(repo), "hash-object", "-t", "tag", "-w", "--stdin"],
        input=tampered,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    git(repo, "update-ref", "refs/tags/v0.7.5", object_id)
    problems = validate(repo, "v0.7.5")
    assert any("does not verify against trusted release signing keys" in problem for problem in problems)


def test_signature_must_verify_against_main_trusted_keys(signed_repo: tuple[Path, Path], tmp_path: Path) -> None:
    repo, _key = signed_repo
    _other_key, other_allowed = generate_key(tmp_path, "other-key")
    (repo / ".github" / "release-signing-keys").write_text(other_allowed, encoding="utf-8")
    main_commit = commit_all(repo, "rotate trusted keys")
    git(repo, "update-ref", "refs/remotes/origin/main", main_commit)
    problems = validate(repo, "v0.7.5")
    assert any("does not verify against trusted release signing keys" in problem for problem in problems)


def test_missing_trusted_keys_fail_closed(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    (repo / ".github" / "release-signing-keys").unlink()
    main_commit = commit_all(repo, "remove trusted keys")
    git(repo, "update-ref", "refs/remotes/origin/main", main_commit)
    problems = validate(repo, "v0.7.5")
    assert any("trusted release signing keys are missing" in problem for problem in problems)


def test_nonsemantic_tag_fails_before_git_lookup(signed_repo: tuple[Path, Path]) -> None:
    repo, _key = signed_repo
    assert validate(repo, "release") == ["tag release is not a semantic version tag"]
