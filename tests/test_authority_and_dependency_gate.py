"""Tests for scripts/check_authority_and_dependency_gate.py (#2073)."""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCRIPT = REPO_ROOT / "scripts" / "check_authority_and_dependency_gate.py"


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def _make_minimal_valid_repo(tmp_path: Path) -> Path:
    _write(
        tmp_path / "Cargo.toml",
        """
[workspace]
members = ["mumei-core", "mumei-emit-json", "mumei-emit-llvm"]

[package]
name = "mumei"
version = "0.1.0"

[dependencies]
mumei-core = { path = "mumei-core" }
mumei-emit-json = { path = "mumei-emit-json" }
mumei-emit-llvm = { path = "mumei-emit-llvm" }
""",
    )
    _write(
        tmp_path / "mumei-core" / "Cargo.toml",
        """
[package]
name = "mumei-core"
version = "0.1.0"

[dependencies]
""",
    )
    _write(
        tmp_path / "mumei-emit-json" / "Cargo.toml",
        """
[package]
name = "mumei-emit-json"
version = "0.1.0"

[dependencies]
mumei-core = { path = "../mumei-core" }
""",
    )
    _write(
        tmp_path / "mumei-emit-llvm" / "Cargo.toml",
        """
[package]
name = "mumei-emit-llvm"
version = "0.1.0"

[dependencies]
mumei-core = { path = "../mumei-core" }
""",
    )
    _write(
        tmp_path / "mumei-core" / "src" / "proof_cert" / "generation.rs",
        "pub fn generate_certificate() { let _ = ProofCertificate {}; }\n",
    )
    _write(
        tmp_path / "mumei-core" / "src" / "proof_cert" / "authority.rs",
        "pub fn mint() { let _ = AcceptancePermit {}; generate_certificate(); }\n",
    )
    _write(
        tmp_path / "src" / "commands" / "verify.rs",
        "pub fn run() { let a = CertificateMintAuthority::for_policy(p); a.mint_certificate(); }\n",
    )
    return tmp_path


def _run_gate(repo_root: Path) -> tuple[int, dict]:
    proc = subprocess.run(
        [sys.executable, str(SCRIPT), "--repo-root", str(repo_root), "--json"],
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.returncode, json.loads(proc.stdout)


def test_real_repository_passes_gate() -> None:
    rc, payload = _run_gate(REPO_ROOT)
    assert rc == 0, payload
    assert payload["status"] == "passed"
    assert payload["violation_count"] == 0


def test_minimal_valid_synthetic_repo_passes(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    rc, payload = _run_gate(repo)
    assert rc == 0, payload
    assert payload["violation_count"] == 0


def test_rejects_mumei_core_depending_on_emitter(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-core" / "Cargo.toml",
        """
[package]
name = "mumei-core"
version = "0.1.0"

[dependencies]
mumei-emit-llvm = { path = "../mumei-emit-llvm" }
""",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    assert any(v["rule"] == "disallowed_crate_dependency" for v in payload["violations"])


def test_rejects_cross_emitter_dependency(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-emit-json" / "Cargo.toml",
        """
[package]
name = "mumei-emit-json"
version = "0.1.0"

[dependencies]
mumei-core = { path = "../mumei-core" }
mumei-emit-llvm = { path = "../mumei-emit-llvm" }
""",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    assert any(v["rule"] == "disallowed_crate_dependency" for v in payload["violations"])


def test_rejects_unauthorized_certificate_struct_construction(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-emit-json" / "src" / "lib.rs",
        "pub fn forge() { let _ = ProofCertificate { atoms: vec![] }; }\n",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    assert any(
        v["rule"] == "unauthorized_certificate_struct_construction"
        for v in payload["violations"]
    )


def test_rejects_unauthorized_raw_generate_certificate_call(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "src" / "commands" / "other.rs",
        "pub fn shortcut() { proof_cert::generate_certificate(); }\n",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    assert any(
        v["rule"] == "unauthorized_raw_certificate_generation"
        for v in payload["violations"]
    )


def test_rejects_unauthorized_mint_authority_caller(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "src" / "commands" / "other.rs",
        "pub fn shortcut() { let a = CertificateMintAuthority::for_policy(p); a.mint_certificate(); }\n",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    assert any(
        v["rule"] == "unauthorized_mint_authority_caller"
        for v in payload["violations"]
    )


def test_rejects_verification_importing_authority_or_claimbook(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-core" / "src" / "verification" / "bad.rs",
        "use crate::proof_cert::authority::AcceptancePermit;\nuse crate::claimbook;\n",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    rules = [v["rule"] for v in payload["violations"]]
    assert rules.count("disallowed_module_dependency") == 2


def test_rejects_claimbook_minting_certificates(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-core" / "src" / "claimbook.rs",
        "pub fn sneaky() { auth.mint_certificate(); }\n",
    )
    rc, payload = _run_gate(repo)
    assert rc == 1
    assert any(
        v["rule"] == "disallowed_module_dependency" for v in payload["violations"]
    )


def test_cfg_test_blocks_do_not_trigger_false_positives(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-emit-json" / "src" / "lib.rs",
        """
pub fn ok() {}

#[cfg(test)]
mod tests {
    fn fixture() {
        let _ = ProofCertificate { atoms: vec![] };
        generate_certificate();
    }
}
""",
    )
    rc, payload = _run_gate(repo)
    assert rc == 0, payload


def test_raw_strings_do_not_desync_scanner_or_false_positive(tmp_path: Path) -> None:
    repo = _make_minimal_valid_repo(tmp_path)
    _write(
        repo / "mumei-emit-json" / "src" / "lib.rs",
        'pub const DOC: &str = r#"ProofCertificate { atoms: vec![] } "quote" generate_certificate()"#;\n',
    )
    rc, payload = _run_gate(repo)
    assert rc == 0, payload
