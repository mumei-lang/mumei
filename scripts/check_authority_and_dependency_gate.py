#!/usr/bin/env python3
"""Mechanical gate for verdict/certificate minting authority and dependency graph (#2073).

Enforces three invariants across the mumei workspace:
1. Workspace crate dependency allowlist (e.g. mumei-core never depends on
   mumei-emit-* crates; emitters only depend on mumei-core).
2. Internal module dependency allowlist inside mumei-core and emitters
   (e.g. verification/** never imports proof_cert::authority/generation or
   claimbook; claimbook never mints certificates; emitters never mint
   certificates or construct ProofCertificate/AtomCertificate).
3. Constructor-ownership allowlist for ProofCertificate, AtomCertificate,
   AcceptancePermit, CertificateMintAuthority, and generate_certificate* in
   non-test production code.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

# ---------------------------------------------------------------------------
# Explicit allowlists (single source for Issue #2073; referenced by #2075/#2082)
# ---------------------------------------------------------------------------

WORKSPACE_CRATE_DEPENDENCY_ALLOWLIST: dict[str, set[str]] = {
    "mumei-core": set(),
    "mumei-emit-llvm": {"mumei-core"},
    "mumei-emit-json": {"mumei-core"},
    "mumei-emit-proofbook": {"mumei-core"},
    "mumei-emit-rust": {"mumei-core"},
    "mumei-emit-python": {"mumei-core"},
    "mumei-emit-monitor": {"mumei-core"},
    "mumei-ffi-tests": {"mumei-core"},
    "mumei": {
        "mumei-core",
        "mumei-emit-llvm",
        "mumei-emit-json",
        "mumei-emit-proofbook",
        "mumei-emit-rust",
        "mumei-emit-python",
        "mumei-emit-monitor",
    },
}

# Production files allowed to construct ProofCertificate / AtomCertificate literals.
CERTIFICATE_STRUCT_OWNER_ALLOWLIST: set[str] = {
    "mumei-core/src/proof_cert/generation.rs",
}

# Production files allowed to construct AcceptancePermit / CertificateMintAuthority literals.
AUTHORITY_STRUCT_OWNER_ALLOWLIST: set[str] = {
    "mumei-core/src/proof_cert/authority.rs",
}

# Production files allowed to call raw generate_certificate / generate_certificate_with_reconstruction_losses.
RAW_GENERATE_CERTIFICATE_ALLOWLIST: set[str] = {
    "mumei-core/src/proof_cert/generation.rs",
    "mumei-core/src/proof_cert/authority.rs",
    # Re-export declaration in proof_cert.rs is not a call; calls are matched with '('.
}

# Production files allowed to invoke CertificateMintAuthority::for_policy / .mint_certificate(.
MINT_AUTHORITY_CALLER_ALLOWLIST: set[str] = {
    "mumei-core/src/proof_cert/authority.rs",
    "src/commands/verify.rs",
    "src/commands/build.rs",
    "src/commands/publish.rs",
    "src/commands/native_bundle.rs",
}

# Forbidden module import patterns per directory prefix (non-test production code).
FORBIDDEN_MODULE_IMPORTS: list[tuple[str, re.Pattern[str], str]] = [
    (
        "mumei-core/src/verification/",
        re.compile(
            r"\bcrate::(claimbook|emitter|proof_cert::(authority|generation))\b"
        ),
        "verification layer must not depend on claimbook, emitter, or certificate minting",
    ),
    (
        "mumei-core/src/proof_cert/authority.rs",
        re.compile(r"\bcrate::(claimbook|emitter|ffi)\b"),
        "proof_cert::authority must not depend on claimbook, emitter, or ffi",
    ),
    (
        "mumei-core/src/claimbook",
        re.compile(
            r"\b(generate_certificate|generate_certificate_with_reconstruction_losses|mint_certificate)\s*\("
        ),
        "claimbook is read-only assurance reporting and must not mint certificates",
    ),
]


@dataclass(frozen=True)
class GateViolation:
    rule: str
    path: str
    line: int
    detail: str

    def to_dict(self) -> dict[str, object]:
        return {
            "rule": self.rule,
            "path": self.path,
            "line": self.line,
            "detail": self.detail,
        }


def strip_comments_and_strings(source: str) -> str:
    """Replace Rust comments and string literals with spaces while preserving newlines."""
    out: list[str] = []
    i = 0
    n = len(source)
    while i < n:
        ch = source[i]
        nxt = source[i + 1] if i + 1 < n else ""
        if ch == "/" and nxt == "/":
            while i < n and source[i] != "\n":
                out.append(" ")
                i += 1
            continue
        if ch == "/" and nxt == "*":
            depth = 1
            out.append("  ")
            i += 2
            while i < n and depth > 0:
                if source[i] == "/" and i + 1 < n and source[i + 1] == "*":
                    depth += 1
                    out.append("  ")
                    i += 2
                elif source[i] == "*" and i + 1 < n and source[i + 1] == "/":
                    depth -= 1
                    out.append("  ")
                    i += 2
                else:
                    out.append("\n" if source[i] == "\n" else " ")
                    i += 1
            continue
        # Rust raw string literals: r"...", r#"..."#, br"...", br#"..."#
        if ch == "r" or (ch == "b" and nxt == "r"):
            r_start = i + 1 if ch == "r" else i + 2
            j = r_start
            while j < n and source[j] == "#":
                j += 1
            if j < n and source[j] == '"':
                hashes = j - r_start
                # Blank out prefix + opening quote
                out.append(" " * (j - i + 1))
                i = j + 1
                closing = '"' + ("#" * hashes)
                while i < n:
                    if source.startswith(closing, i):
                        out.append(" " * len(closing))
                        i += len(closing)
                        break
                    out.append("\n" if source[i] == "\n" else " ")
                    i += 1
                continue
        if ch == '"':
            out.append(" ")
            i += 1
            while i < n:
                if source[i] == "\\":
                    out.append(" ")
                    if i + 1 < n:
                        out.append("\n" if source[i + 1] == "\n" else " ")
                        i += 2
                    else:
                        i += 1
                elif source[i] == '"':
                    out.append(" ")
                    i += 1
                    break
                else:
                    out.append("\n" if source[i] == "\n" else " ")
                    i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def strip_cfg_test_blocks(cleaned: str) -> str:
    """Blank out `#[cfg(test)]` items (modules or functions) while preserving line numbers."""
    chars = list(cleaned)
    pattern = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
    n = len(chars)
    pos = 0
    while True:
        match = pattern.search("".join(chars), pos)
        if not match:
            break
        start = match.start()
        i = match.end()
        # Advance to the first '{' or ';' of the annotated item.
        while i < n and chars[i] not in "{;":
            i += 1
        if i >= n:
            break
        if chars[i] == ";":
            end = i + 1
        else:
            depth = 0
            while i < n:
                if chars[i] == "{":
                    depth += 1
                elif chars[i] == "}":
                    depth -= 1
                    if depth == 0:
                        i += 1
                        break
                i += 1
            end = i
        for idx in range(start, end):
            if chars[idx] != "\n":
                chars[idx] = " "
        pos = end
    return "".join(chars)


def check_workspace_dependencies(repo_root: Path) -> list[GateViolation]:
    violations: list[GateViolation] = []
    root_cargo = repo_root / "Cargo.toml"
    if not root_cargo.is_file():
        return [
            GateViolation(
                rule="workspace_manifest_missing",
                path="Cargo.toml",
                line=1,
                detail="workspace Cargo.toml not found",
            )
        ]

    root_data = tomllib.loads(root_cargo.read_text(encoding="utf-8"))
    members = list(root_data.get("workspace", {}).get("members", []))
    cargo_paths = [root_cargo] + [repo_root / member / "Cargo.toml" for member in members]

    workspace_crate_names: set[str] = set()
    parsed_manifests: list[tuple[Path, dict[str, object]]] = []
    for cargo_path in cargo_paths:
        if not cargo_path.is_file():
            continue
        data = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
        pkg = data.get("package", {})
        if isinstance(pkg, dict) and isinstance(pkg.get("name"), str):
            workspace_crate_names.add(pkg["name"])
            parsed_manifests.append((cargo_path, data))

    for cargo_path, data in parsed_manifests:
        rel_path = cargo_path.relative_to(repo_root).as_posix()
        pkg_name = str(data["package"]["name"])  # type: ignore[index]
        if pkg_name not in WORKSPACE_CRATE_DEPENDENCY_ALLOWLIST:
            violations.append(
                GateViolation(
                    rule="crate_not_in_dependency_allowlist",
                    path=rel_path,
                    line=1,
                    detail=f"workspace crate '{pkg_name}' is not registered in WORKSPACE_CRATE_DEPENDENCY_ALLOWLIST",
                )
            )
            continue
        allowed = WORKSPACE_CRATE_DEPENDENCY_ALLOWLIST[pkg_name]
        deps = data.get("dependencies", {})
        if isinstance(deps, dict):
            for dep_name in sorted(deps.keys()):
                if dep_name in workspace_crate_names and dep_name not in allowed:
                    violations.append(
                        GateViolation(
                            rule="disallowed_crate_dependency",
                            path=rel_path,
                            line=1,
                            detail=f"crate '{pkg_name}' depends on workspace crate '{dep_name}', which is outside allowlist {sorted(allowed)}",
                        )
                    )
    return violations


def _iter_production_rust_files(repo_root: Path) -> list[Path]:
    roots = [repo_root / "mumei-core" / "src", repo_root / "src"]
    for child in sorted(repo_root.iterdir()):
        if child.is_dir() and child.name.startswith("mumei-emit-"):
            src_dir = child / "src"
            if src_dir.is_dir():
                roots.append(src_dir)
    files: list[Path] = []
    for root in roots:
        if root.is_dir():
            files.extend(sorted(root.rglob("*.rs")))
    return files


def _line_of_offset(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def check_source_authority_and_imports(repo_root: Path) -> list[GateViolation]:
    violations: list[GateViolation] = []

    cert_struct_re = re.compile(r"\b(ProofCertificate|AtomCertificate)\s*\{")
    authority_struct_re = re.compile(r"\b(AcceptancePermit|CertificateMintAuthority)\s*\{")
    raw_generate_re = re.compile(
        r"\b(generate_certificate|generate_certificate_with_reconstruction_losses)\s*\("
    )
    mint_caller_re = re.compile(
        r"(CertificateMintAuthority\s*::\s*for_policy|\.\s*mint_certificate\s*\()"
    )
    fn_def_re = re.compile(r"\bfn\s+$")

    for rs_file in _iter_production_rust_files(repo_root):
        rel = rs_file.relative_to(repo_root).as_posix()
        raw_text = rs_file.read_text(encoding="utf-8")
        prod_text = strip_cfg_test_blocks(strip_comments_and_strings(raw_text))

        # 1. Certificate struct literal ownership
        if rel not in CERTIFICATE_STRUCT_OWNER_ALLOWLIST:
            for match in cert_struct_re.finditer(prod_text):
                # Skip `pub struct ProofCertificate {` definitions in models.rs
                prefix = prod_text[max(0, match.start() - 24) : match.start()]
                if re.search(r"\bstruct\s+$", prefix):
                    continue
                violations.append(
                    GateViolation(
                        rule="unauthorized_certificate_struct_construction",
                        path=rel,
                        line=_line_of_offset(prod_text, match.start()),
                        detail=f"direct construction of '{match.group(1)}' is only allowed in {sorted(CERTIFICATE_STRUCT_OWNER_ALLOWLIST)}",
                    )
                )

        # 2. Authority struct literal ownership
        if rel not in AUTHORITY_STRUCT_OWNER_ALLOWLIST:
            for match in authority_struct_re.finditer(prod_text):
                prefix = prod_text[max(0, match.start() - 24) : match.start()]
                if re.search(r"\bstruct\s+$", prefix):
                    continue
                violations.append(
                    GateViolation(
                        rule="unauthorized_authority_struct_construction",
                        path=rel,
                        line=_line_of_offset(prod_text, match.start()),
                        detail=f"direct construction of '{match.group(1)}' is only allowed in {sorted(AUTHORITY_STRUCT_OWNER_ALLOWLIST)}",
                    )
                )

        # 3. Raw generate_certificate* call ownership
        if rel not in RAW_GENERATE_CERTIFICATE_ALLOWLIST:
            for match in raw_generate_re.finditer(prod_text):
                prefix = prod_text[max(0, match.start() - 16) : match.start()]
                if fn_def_re.search(prefix):
                    continue
                violations.append(
                    GateViolation(
                        rule="unauthorized_raw_certificate_generation",
                        path=rel,
                        line=_line_of_offset(prod_text, match.start()),
                        detail=f"raw call to '{match.group(1)}' is only allowed in {sorted(RAW_GENERATE_CERTIFICATE_ALLOWLIST)}; use CertificateMintAuthority::mint_certificate",
                    )
                )

        # 4. CertificateMintAuthority caller allowlist
        if rel not in MINT_AUTHORITY_CALLER_ALLOWLIST:
            for match in mint_caller_re.finditer(prod_text):
                prefix = prod_text[max(0, match.start() - 16) : match.start()]
                if fn_def_re.search(prefix):
                    continue
                violations.append(
                    GateViolation(
                        rule="unauthorized_mint_authority_caller",
                        path=rel,
                        line=_line_of_offset(prod_text, match.start()),
                        detail=f"certificate minting via CertificateMintAuthority is only allowed in {sorted(MINT_AUTHORITY_CALLER_ALLOWLIST)}",
                    )
                )

        # 5. Internal module import allowlist
        for path_prefix, pattern, reason in FORBIDDEN_MODULE_IMPORTS:
            if rel.startswith(path_prefix):
                for match in pattern.finditer(prod_text):
                    violations.append(
                        GateViolation(
                            rule="disallowed_module_dependency",
                            path=rel,
                            line=_line_of_offset(prod_text, match.start()),
                            detail=f"{reason} (matched '{match.group(0)}')",
                        )
                    )

    return violations


def run_gate(repo_root: Path) -> list[GateViolation]:
    violations: list[GateViolation] = []
    violations.extend(check_workspace_dependencies(repo_root))
    violations.extend(check_source_authority_and_imports(repo_root))
    return violations


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Check mumei certificate/verdict authority and dependency allowlists."
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Repository root directory.",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit JSON summary.",
    )
    args = parser.parse_args(argv)
    violations = run_gate(args.repo_root.resolve())

    if args.json:
        payload = {
            "status": "passed" if not violations else "failed",
            "violation_count": len(violations),
            "violations": [v.to_dict() for v in violations],
        }
        print(json.dumps(payload, indent=2))
    else:
        if not violations:
            print("authority-and-dependency-gate: PASSED (0 violations)")
        else:
            print(
                f"authority-and-dependency-gate: FAILED ({len(violations)} violation(s))",
                file=sys.stderr,
            )
            for v in violations:
                print(f"  - [{v.rule}] {v.path}:{v.line}: {v.detail}", file=sys.stderr)
    return 0 if not violations else 1


if __name__ == "__main__":
    raise SystemExit(main())
