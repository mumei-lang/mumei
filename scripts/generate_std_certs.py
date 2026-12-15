"""Generate std certificates and retry modules blocked by missing import proofs."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

from bundle_std_certs import build_bundle


def generate(binary: Path, certs: Path, bundle: Path, mumei_version: str) -> None:
    certs.mkdir(parents=True, exist_ok=True)
    if any(certs.iterdir()):
        raise ValueError(f"certificate directory must be empty: {certs}")
    bundle.parent.mkdir(parents=True, exist_ok=True)
    pending = sorted(Path("std").rglob("*.mm"))
    if not pending:
        raise ValueError("no std sources found; run from the tree to certify")
    env = os.environ.copy()
    env.pop("MUMEI_PROOF_BUNDLE", None)
    evidence = set()
    with TemporaryDirectory() as reports:
        while pending:
            retry = []
            for source in pending:
                cert = (certs / source.relative_to("std")).with_suffix(".proof.json")
                cert.parent.mkdir(parents=True, exist_ok=True)
                cert.unlink(missing_ok=True)
                result = subprocess.run(
                    [str(binary), "verify", "--json", "--proof-cert", "--output",
                     str(cert), "--report-dir", reports, str(source)],
                    env=env, capture_output=True, text=True, check=False,
                )
                print(f"{source}: exit {result.returncode}", flush=True)
                if result.returncode not in (0, 1, 3, 4) or (
                    result.returncode == 0 and not cert.is_file()
                ):
                    raise RuntimeError(f"certificate generation failed for {source}:\n"
                                       f"{result.stdout}\n{result.stderr}")
                if not cert.is_file():
                    continue
                report = json.loads(result.stdout)
                if any(d.get("code") == "unproven_import"
                       for d in report.get("diagnostics", [])):
                    retry.append(source)

            payload = build_bundle(certs, mumei_version)
            if not payload["modules"]:
                raise RuntimeError("no proof certificates were generated")
            bundle.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
            current = {
                (module, atom["name"], atom["proof_hash"])
                for module, cert in payload["modules"].items()
                for atom in cert["atoms"]
                if atom["status"] == "trusted"
                or atom["z3_check_result"] in {"unsat", "lean_verified"}
            }
            if not current - evidence:
                break
            evidence.update(current)
            pending = retry
            env["MUMEI_PROOF_BUNDLE"] = str(bundle.resolve())


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mumei-bin", required=True, type=Path)
    parser.add_argument("--certs-dir", required=True, type=Path)
    parser.add_argument("--bundle", required=True, type=Path)
    parser.add_argument("--mumei-version", default="unknown")
    args = parser.parse_args()
    generate(args.mumei_bin.resolve(), args.certs_dir, args.bundle, args.mumei_version)


if __name__ == "__main__":
    main()
