#!/usr/bin/env python3
"""Run the Claim Book trust gate for every std module and its certificate."""

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mumei-bin", type=Path, required=True)
    parser.add_argument("--certs-dir", type=Path, default=ROOT / "std/certs")
    parser.add_argument("--baseline", type=Path, default=ROOT / "scripts/std_trust_baseline.json")
    parser.add_argument("--approvals", type=Path, default=ROOT / "scripts/std_trust_approvals.json")
    parser.add_argument("--snapshot", action="store_true", help="Print a fresh baseline instead of gating")
    args = parser.parse_args()
    modules = sorted((ROOT / "std").rglob("*.mm"))
    if not modules:
        print("Std trust gate: no std modules found", file=sys.stderr)
        return 1
    entries = {}
    counts = {}
    kinds = {}
    with tempfile.TemporaryDirectory() as directory:
        out_dir = Path(directory)
        for module in modules:
            relative = module.relative_to(ROOT)
            cert = args.certs_dir.resolve() / module.relative_to(ROOT / "std").with_suffix(".proof.json")
            if not cert.is_file():
                print(f"Std trust gate: missing certificate for {ascii(str(relative))}", file=sys.stderr)
                return 1
            command = [
                str(args.mumei_bin.resolve()), "claims", str(relative), "--cert", str(cert),
                "--format", "json", "--out-dir", directory,
            ]
            if args.snapshot:
                command.append("--trust-inventory")
            else:
                command.extend([
                    "--trust-baseline", str(args.baseline.absolute()),
                    "--trust-approvals", str(args.approvals.absolute()),
                ])
            result = subprocess.run(command, cwd=ROOT, text=True, capture_output=True, check=False)
            if result.returncode:
                print(f"Std trust gate: rejected {ascii(str(relative))}", file=sys.stderr)
                lines = result.stdout.split("\n")
                for index, line in enumerate(lines):
                    if line.startswith("Trust Gate: "):
                        print("\n".join(lines[index:]), file=sys.stderr, end="")
                        break
                return 1
            if args.snapshot:
                inventory = json.loads((out_dir / "trust-inventory.json").read_text(encoding="utf-8"))
                kinds.update(dict.fromkeys(inventory["by_kind"], 0))
                counts.update(dict.fromkeys(inventory["by_module"]))
                for entry in inventory["entries"]:
                    key = (entry["module"], entry["kind"], entry["atom"], entry.get("detail"))
                    entries[key] = {**entry, "dependent_atoms": []}
    if args.snapshot:
        counts = {module: kinds.copy() for module in counts}
        for entry in entries.values():
            counts[entry["module"]][entry["kind"]] += 1
        snapshot = {
            "schema": "mumei.trust-inventory/v1",
            "by_kind": {kind: sum(module[kind] for module in counts.values()) for kind in kinds},
            "by_module": dict(sorted(counts.items())),
            "entries": sorted(entries.values(), key=lambda entry: (
                entry["module"], entry["kind"], entry["atom"], entry.get("detail") is not None,
                entry.get("detail") or "",
            )),
            "non_trust_skips": [],
        }
        print(json.dumps(snapshot, indent=2))
    else:
        print(f"Std trust gate: accepted {len(modules)} modules")
    return 0


if __name__ == "__main__":
    sys.exit(main())
