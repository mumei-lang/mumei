#!/usr/bin/env python3
"""Measure #2125 without changing the opt-in release gate.

Pre-registered decision rule: consider a separate expansion/default review only
if both representative module acceptance and representative atom comparability
reach 50%, there are zero disagreements or unclassified outcomes, all positive
anchor runs pass, and the median of representative live-module medians is at
most 30 s total and 5x its verify-only baseline. The coverage floors require
usefulness at both granularities; the two cost limits protect absolute latency
and relative overhead. An empty live cohort cannot pass the cost rule.
"""

from __future__ import annotations

import argparse
from collections import Counter
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import stat
import statistics
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
ANCHORS = (
    "tests/fixtures/dual_checker_release.mm",
    "tests/fixtures/dual_checker_quantified_release.mm",
)
STAGES = {
    "specification": "shared",
    "normalization": "shared",
    "obligation": "shared_input",
    "serialization": "shared_input",
    "checker": "distinct_checkers",
    "acceptance": "shared",
}
PHASES = ("verify", "bridge", "claims")
VERIFY_DECISIONS = (0, 1, 3)  # Verified, rejected, or inconclusive (can emit a certificate).
SECOND_CHECKER_OUTCOMES = ("discharged", "refuted", "nondecision")
INCOMPARABLE_REASONS = {
    "unbound_evidence", "unknown", "resource_limit", "timeout", "no_solver_decision",
    "obligation_binding_mismatch", "uncheckable_refutation", "second_checker_nondecision",
    "stale_source", "unsupported_atom", "not_fresh_z3", "unchecked_quantified_precondition",
    "specification_not_validated", "unsatisfiable_specification", "no_lean_proof",
    "stale_lean_proof", "lean_audit_not_passed", "lean_not_verified", "not_live_lean",
}
REPEATS = 3
TIMEOUT_SECONDS = 60
LEAN_PREP_TIMEOUT_SECONDS = 180
COVERAGE_FLOOR = 0.5
COST_MS = 30_000
COST_RATIO = 5
Z3_VERSION_SOURCE = "mumei native-bundle observe-toolchain --json: solvers.z3.version (linked)"
TOOL_VERSIONS = {
    "lean": ("lean", "--version"),
    "lake": ("lake", "--version"),
}


def contained(root: Path, relative: str | Path) -> Path:
    relative = Path(relative)
    if not relative.parts or relative.is_absolute() or ".." in relative.parts:
        raise ValueError("path must be relative and contained")
    root = root.resolve(strict=True)
    path = root / relative
    current = root
    for component in relative.parts:
        current /= component
        try:
            mode = current.lstat().st_mode
        except FileNotFoundError:
            break
        if stat.S_ISLNK(mode):
            raise ValueError("path must be contained without symlinks")
        if not (stat.S_ISDIR(mode) or (current == path and stat.S_ISREG(mode))):
            raise ValueError("path must contain only directories and regular files")
    return path


def source_files(root: Path, tree: str) -> list[str]:
    root = root.resolve(strict=True)
    directory = contained(root, tree)
    if not directory.is_dir():
        raise ValueError("source tree unavailable")
    files = []
    for current, dirs, names in os.walk(directory):
        for child in dirs:
            contained(root, (Path(current) / child).relative_to(root))
        for name in names:
            if name.endswith(".mm"):
                relative = (Path(current) / name).relative_to(root)
                if not contained(root, relative).is_file():
                    raise ValueError("nonregular source")
                files.append(relative.as_posix())
    return sorted(files)


@contextmanager
def parent_directory(path: Path):
    absolute = path.absolute()
    if ".." in absolute.parts:
        raise ValueError("path must be relative and contained")
    directory_flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    directory = os.open(absolute.anchor, directory_flags)
    try:
        for component in absolute.parts[1:-1]:
            child = os.open(component, directory_flags, dir_fd=directory)
            os.close(directory)
            directory = child
        yield directory
    finally:
        os.close(directory)


def open_regular(path: Path):
    with parent_directory(path) as directory:
        if not stat.S_ISREG(os.stat(path.name, dir_fd=directory, follow_symlinks=False).st_mode):
            raise ValueError("not a regular file")
        fd = os.open(path.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
    stream = os.fdopen(fd, "rb")
    if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
        stream.close()
        raise ValueError("not a regular file")
    return stream


def read_regular(path: Path) -> bytes:
    with open_regular(path) as source:
        return source.read()


def open_new(path: Path, mode: str, **options):
    with parent_directory(path) as directory:
        fd = os.open(path.name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                     0o666, dir_fd=directory)
    return os.fdopen(fd, mode, **options)


def copy_regular(source: Path, target: Path) -> None:
    with open_regular(source) as input_file, open_new(target, "wb") as output_file:
        shutil.copyfileobj(input_file, output_file)


def digest(path: Path) -> str:
    with open_regular(path) as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def read_json(path: Path) -> tuple[str, dict | None]:
    def unique_object(pairs: list[tuple]) -> dict:
        result = dict(pairs)
        if len(result) != len(pairs):
            raise ValueError("duplicate JSON key")
        return result

    def invalid_constant(_value: str) -> None:
        raise ValueError("nonstandard JSON constant")

    try:
        data = json.loads(read_regular(path), object_pairs_hook=unique_object, parse_constant=invalid_constant)
    except FileNotFoundError:
        return "missing", None
    except (OSError, ValueError, RecursionError):
        return "malformed", None
    return ("ok", data) if isinstance(data, dict) else ("malformed", None)


@contextmanager
def temporary_workspace(prefix: str):
    with tempfile.TemporaryDirectory(prefix=prefix) as workspace:
        yield Path(workspace).resolve(strict=True)


def command(args: list[str], cwd: Path, env: dict[str, str], timeout: int = TIMEOUT_SECONDS) -> dict:
    start = time.monotonic_ns()
    status, code = "exited", None
    try:
        with subprocess.Popen(
            args, cwd=cwd, env=env, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, start_new_session=True,
        ) as process:
            try:
                code = process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                status = "timeout"
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.wait()
    except OSError:
        status = "spawn_error"
    return {"status": status, "exit_code": code,
            "elapsed_ms": (time.monotonic_ns() - start) // 1_000_000}


def matches_exit(phase: dict, code: int) -> bool:
    return phase["status"] == "exited" and phase["exit_code"] == code


def valid_report(book: dict) -> dict:
    report = book["dual_checker_release"]
    atoms, stages, blockers = report["atoms"], report["stages"], report["blockers"]
    if (
        report["profile"] != "closed-integer-contracts/v1"
        or type(report["accepted"]) is not bool
        or not isinstance(atoms, list)
        or not isinstance(stages, list)
        or not isinstance(blockers, list)
        or any(not isinstance(blocker, str) for blocker in blockers)
        or len(set(blockers)) != len(blockers)
        or any(
            not isinstance(atom["atom"], str)
            or atom["comparison"] not in {"agreement", "disagreement", "incomparable"}
            or not isinstance(atom["reason"], str)
            or (atom["reason"] in {"both_discharged", "both_refuted"}) != (atom["comparison"] == "agreement")
            or (atom["reason"] == "opposite_decisions") != (atom["comparison"] == "disagreement")
            or (atom["comparison"] == "incomparable" and atom["reason"] not in INCOMPARABLE_REASONS)
            or atom.get("second_checker_outcome") not in (None, *SECOND_CHECKER_OUTCOMES)
            or type(atom.get("obligation_bound", False)) is not bool
            or (atom.get("second_checker_outcome") == "nondecision" and atom["comparison"] != "incomparable")
            or (atom["reason"] == "obligation_binding_mismatch" and atom.get("obligation_bound"))
            or (atom["reason"] == "both_refuted" and atom.get("second_checker_outcome") != "refuted")
            or (atom.get("second_checker_outcome") == "refuted" and atom["comparison"] != "incomparable"
                and (atom["reason"] == "both_discharged" or not atom.get("obligation_bound")))
            or (blockers and (atom["comparison"], atom["reason"]) != ("incomparable", "unbound_evidence"))
            for atom in atoms
        )
        or len({atom["atom"] for atom in atoms}) != len(atoms)
        or len(stages) != len(STAGES)
        or {stage["stage"]: stage["relationship"] for stage in stages} != STAGES
        or any(not isinstance(stage[key], str) for stage in stages
               for key in ("guarantee", "added_trust", "recheck"))
        or type(book["summary"]["total"]) is not int
        or book["summary"]["total"] != len(atoms)
    ):
        raise ValueError("invalid dual-checker report")
    counts = Counter(atom["comparison"] for atom in atoms)
    expected = {
        "agreement": counts["agreement"],
        "comparable": counts["agreement"] + counts["disagreement"],
        "incomparable": counts["incomparable"],
    }
    if any(type(report[key]) is not int or report[key] != count for key, count in expected.items()):
        raise ValueError("inconsistent dual-checker counts")
    if report["accepted"] != (
        not blockers and bool(atoms) and all(atom["reason"] == "both_discharged" for atom in atoms)
    ):
        raise ValueError("inconsistent acceptance")
    return {
        "profile": report["profile"], "accepted": report["accepted"], **expected,
        "blockers": blockers,
        "atoms": [
            {key: atom[key] for key in (
                "atom", "comparison", "reason", "second_checker_outcome", "obligation_bound",
            ) if key in atom}
            for atom in atoms
        ],
        "stages": [{key: stage[key] for key in ("stage", "relationship", "guarantee", "added_trust", "recheck")}
                   for stage in stages],
    }


def bridge_completed(summary: dict | None) -> bool:
    execution = (summary or {}).get("execution")
    return isinstance(execution, dict) and (
        execution.get("operational_state"),
        execution.get("build_state"),
        execution.get("certificate_output_state"),
    ) == ("completed", "success", "written")


def classify(phases: dict, book_state: str, report: dict | None, inputs: dict,
             completed_bridge: bool) -> str:
    for phase in PHASES:
        if phases[phase]["status"] in {"timeout", "spawn_error"}:
            return f"{phase}_{phases[phase]['status']}"
    if not any(matches_exit(phases["verify"], code) for code in VERIFY_DECISIONS):
        return "verify_error"
    if inputs["original"] != "ok":
        return f"original_{inputs['original']}"
    if not matches_exit(phases["bridge"], 0):
        return "bridge_error"
    for key in ("bridge", "bridge_summary"):
        if inputs[key] != "ok":
            return f"{key}_{inputs[key]}"
    if not completed_bridge:
        return "bridge_incomplete"
    if book_state != "ok":
        return f"claimbook_{book_state}"
    if not matches_exit(phases["claims"], int(not report["accepted"])):
        return "claims_exit_mismatch"
    if report["accepted"]:
        if matches_exit(phases["verify"], 0):
            return "accepted"
        return "verify_rejected" if matches_exit(phases["verify"], 1) else "verify_inconclusive"
    return "rejected"


def isolate_lean(source: Path, target: Path) -> None:
    source = source.resolve(strict=True)
    target.mkdir()
    lean_modules = contained(source, "MumeiLean")
    if not lean_modules.is_dir():
        raise ValueError("Lean support modules unavailable")
    for current, dirs, files in os.walk(lean_modules):
        relative = Path(current).relative_to(source)
        (target / relative).mkdir()
        for name in dirs:
            contained(source, relative / name)
        for name in files:
            copy_regular(contained(source, relative / name), target / relative / name)
    for name in ("MumeiLean.lean", "lakefile.lean", "lake-manifest.json", "lean-toolchain"):
        copy_regular(contained(source, name), target / name)
    (target / ".lake").mkdir()
    (target / ".lake/packages").symlink_to(contained(source, ".lake/packages"), target_is_directory=True)
    (target / "generated").mkdir()
    copy_regular(contained(source, "generated/Generated.lean"), target / "generated/Generated.lean")


def run_module(root: Path, lean: Path, lean_seed: Path, binary: Path, env: dict[str, str],
               sources: list[str], relative: str) -> dict:
    start = time.monotonic_ns()
    with temporary_workspace("dual-checker-") as cwd:
        for name in sources:
            dest = contained(cwd, name)
            dest.parent.mkdir(parents=True, exist_ok=True)
            copy_regular(contained(root, name), dest)
        lean_work = cwd / "lean"
        skipped = {"status": "skipped", "exit_code": None, "elapsed_ms": None}
        phases = {phase: dict(skipped) for phase in PHASES}
        inputs = dict.fromkeys(("original", "bridge", "bridge_summary"), "missing")
        phases["verify"] = command([str(binary), "verify", "--proof-cert", relative], cwd, env)
        original = cwd / Path(relative).with_suffix(".proof.json")
        inputs["original"], _ = read_json(original)
        bridge = cwd / "bridge.json"
        bridge_summary = None
        if inputs["original"] == "ok" and phases["verify"]["exit_code"] in VERIFY_DECISIONS:
            shutil.copytree(lean_seed, lean_work, symlinks=True)
            phases["bridge"] = command([
                sys.executable, str(contained(lean, "scripts/bridge.py")),
                "--dual-check", "--no-tactic-search-history", "--cert", str(original),
                "--repo-dir", str(lean_work), "--out-dir", str(lean_work / "generated"),
                "--lean-cert-out", str(bridge), "--summary-json", str(cwd / "bridge-summary.json"),
            ], lean_work, env)
            inputs["bridge"], _ = read_json(bridge)
            inputs["bridge_summary"], bridge_summary = read_json(cwd / "bridge-summary.json")
        bridge_pin = digest(bridge) if inputs["bridge"] == "ok" else None
        claims_args = [str(binary), "claims", relative, "--format", "json"]
        if inputs["original"] == "ok":
            claims_args.extend(("--cert", str(original)))
        claims_args.extend(("--require-dual-checker", str(bridge), bridge_pin or "0" * 64))
        if inputs["original"] != "malformed":
            phases["claims"] = command(claims_args, cwd, env)
        artifact = cwd / "claimbook.json"
        book_state, book = read_json(artifact)
        report = None
        if book_state == "ok":
            try:
                report = valid_report(book)
            except (KeyError, TypeError, ValueError):
                book_state = "malformed"
        if report is not None:
            count, count_source = len(report["atoms"]), "claimbook"
        else:
            # No parser result: retain declared atoms as an explicitly labelled
            # fallback, not as measured comparison outcomes.
            count = len(re.findall(r"(?m)^\s*(?:pub\s+)?atom\s+\w+",
                                   read_regular(contained(cwd, relative)).decode("utf-8")))
            count_source = "declaration_scan"
        execution = (bridge_summary or {}).get("execution")
        generated = (bridge_summary or {}).get("total_generated")
        build = execution.get("build_state") if isinstance(execution, dict) else None
        valid_generated = type(generated) is int and generated >= 0
        valid_build = isinstance(build, str)
        if bridge_summary is not None and not (valid_generated and valid_build):
            inputs["bridge_summary"] = "malformed"
        live = (valid_generated and generated > 0 and valid_build and
                build in {"success", "failed", "pending"} and
                phases["bridge"]["status"] in {"exited", "timeout"})
        produced = stat.S_ISREG(artifact.lstat().st_mode) if book_state != "missing" else False
        return {
            "phases": phases, "inputs": inputs, "claimbook_produced": produced,
            "claimbook_status": book_state, "dual_checker_release": report,
            "bridge_sha256": bridge_pin, "claimbook_sha256": digest(artifact) if produced else None,
            "atom_count": count, "atom_count_source": count_source,
            "lean_generated": generated if valid_generated else None,
            "lean_build_state": build if valid_build else None, "live_lean_reached": live,
            "outcome": classify(phases, book_state, report, inputs, bridge_completed(bridge_summary)),
            "total_elapsed_ms": (time.monotonic_ns() - start) // 1_000_000,
        }


def stats(values: list[int | float]) -> dict | None:
    if values:
        return {"median": statistics.median(values), "min": min(values), "max": max(values)}
    return None


def timings(runs: list[dict]) -> dict:
    return {
        **{phase: stats([run["phases"][phase]["elapsed_ms"] for run in runs
                         if run["phases"][phase]["elapsed_ms"] is not None]) for phase in PHASES},
        "total": stats([run["total_elapsed_ms"] for run in runs]),
        "verify_ratio": stats([run["total_elapsed_ms"] / run["phases"]["verify"]["elapsed_ms"]
                               for run in runs if run["phases"]["verify"]["elapsed_ms"]]),
    }


def aggregate(modules: list[dict]) -> dict:
    outcomes, blockers, reasons = Counter(), Counter(), Counter()
    accepted = count = agreement = disagreement = incomparable = unclassified_atoms = 0
    observed_agreement = observed_disagreement = 0
    stages = None
    for module in modules:
        run = module["runs"][0]
        outcomes[run["outcome"]] += 1
        accepted += all(trial["outcome"] == "accepted" for trial in module["runs"])
        count += run["atom_count"]
        report = run["dual_checker_release"]
        if report is not None:
            if stages is not None and stages != report["stages"]:
                raise ValueError("shared stage table drifted")
            stages = report["stages"]
            blockers.update(report["blockers"])
            reasons.update(a["reason"] for a in report["atoms"] if a["comparison"] == "incomparable")
            incomparable += report["incomparable"]
            observed_agreement += report["agreement"]
            observed_disagreement += report["comparable"] - report["agreement"]
        if report is not None and run["outcome"] in {"accepted", "rejected"}:
            agreement += report["agreement"]
            disagreement += report["comparable"] - report["agreement"]
        unclassified_atoms += run["atom_count"] - (
            report["incomparable"] + (report["comparable"] if run["outcome"] in {"accepted", "rejected"} else 0)
            if report is not None else 0
        )
    live = [module for module in modules if module["runs"][0]["live_lean_reached"]]
    return {
        "modules": len(modules), "accepted_modules": accepted,
        "module_acceptance_fraction": accepted / len(modules) if modules else None,
        "atoms": count, "agreement": agreement, "disagreement": disagreement,
        "observed_agreement": observed_agreement, "observed_disagreement": observed_disagreement,
        "comparable": agreement + disagreement,
        "atom_comparable_fraction": (agreement + disagreement) / count if count else None,
        "incomparable": incomparable, "unclassified_atoms": unclassified_atoms,
        "outcomes": dict(outcomes), "blockers": dict(blockers), "incomparable_reasons": dict(reasons),
        "stages": stages, "first_run_timing_ms": timings([m["runs"][0] for m in modules]),
        "live_modules": len(live),
        "live_module_median_total_ms": stats([m["timing"]["total"]["median"] for m in live]),
        "live_module_median_verify_ratio": stats([m["timing"]["verify_ratio"]["median"] for m in live
                                                 if m["timing"]["verify_ratio"] is not None]),
    }


def decision(representative: dict, anchors: dict, modules: list[dict]) -> dict:
    total, ratio = (representative[key] for key in
                    ("live_module_median_total_ms", "live_module_median_verify_ratio"))
    return {
        "coverage": (representative["module_acceptance_fraction"] or 0) >= COVERAGE_FLOOR
        and (representative["atom_comparable_fraction"] or 0) >= COVERAGE_FLOOR,
        "no_disagreements_or_unclassified_outcomes": all(
            run["outcome"] in {"accepted", "rejected"} and
            run["dual_checker_release"]["agreement"] == run["dual_checker_release"]["comparable"]
            for module in modules for run in module["runs"]
        ),
        "positive_anchors": anchors["accepted_modules"] == len(ANCHORS),
        "cost": bool(total and ratio and total["median"] <= COST_MS and ratio["median"] <= COST_RATIO),
    }


def probe(args: tuple, cwd: Path, env: dict) -> str:
    return subprocess.check_output(args, cwd=cwd, env=env, stderr=subprocess.DEVNULL,
                                   text=True, timeout=TIMEOUT_SECONDS).strip()


def probe_linked_z3(binary: Path, cwd: Path, env: dict) -> str:
    observation = json.loads(probe((str(binary), "native-bundle", "observe-toolchain", "--json"), cwd, env))
    try:
        z3 = observation["solvers"]["z3"]
        version = z3["version"]
        if (
            observation["schema_version"] == "mumei.native-toolchain-observation/v1"
            and z3["binding"] == "linked"
            and isinstance(version, str)
            and re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", version)
        ):
            return version
    except (KeyError, TypeError):
        pass
    raise ValueError("linked Z3 version unavailable")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lean-repo", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True, help="new JSON file")
    args = parser.parse_args()
    try:
        lean = args.lean_repo.resolve(strict=True)
        output_arg = args.output.absolute()
        output = contained(Path(output_arg.anchor), output_arg.relative_to(output_arg.anchor))
        if output.exists() or output.is_symlink():
            raise ValueError("output must not exist")
        binary = contained(ROOT, "target/release/mumei")
        if not binary.is_file() or not contained(lean, ".lake/packages").is_dir():
            raise ValueError("release binary and prepared Lean packages required")
        env = {key: os.environ[key] for key in ("PATH", "HOME", "ELAN_HOME", "LD_LIBRARY_PATH")
               if key in os.environ}
        env.update({"LC_ALL": "C", "RUST_TEST_THREADS": "4", "PYTHONHASHSEED": "0",
                    "PYTHONDONTWRITEBYTECODE": "1"})
        representative = sorted(source_files(ROOT, "std") + source_files(ROOT, "examples"))
        sources = sorted(representative + list(ANCHORS))
        metadata = {
            "commits": {name: probe(("git", "rev-parse", "HEAD"), repo, env)
                        for name, repo in (("mumei", ROOT), ("mumei_lean", lean))},
            "versions": {"mumei": probe((str(binary), "--version"), ROOT, env),
                         "z3": probe_linked_z3(binary, ROOT, env),
                         **{name: probe(cmd, lean, env) for name, cmd in TOOL_VERSIONS.items()}},
            "z3_version_source": Z3_VERSION_SOURCE,
            "binary_sha256": digest(binary),
            "script_sha256": digest(Path(__file__)),
            "platform": {"system": platform.system(), "machine": platform.machine(),
                         "cpu_count": os.cpu_count()},
            "timeout_seconds_per_phase": TIMEOUT_SECONDS,
            "repeat_count": REPEATS,
        }
        groups = {}
        with temporary_workspace("dual-checker-support-") as prep:
            lean_seed = prep / "lean"
            isolate_lean(lean, lean_seed)
            prep_result = command(["lake", "build", "MumeiLean"], lean_seed, env, LEAN_PREP_TIMEOUT_SECONDS)
            if not matches_exit(prep_result, 0):
                raise ValueError("Lean support build failed")
            metadata["lean_support_build"] = prep_result
            for group, cohort in (("positive_anchors", ANCHORS), ("representative", representative)):
                modules = []
                for relative in cohort:
                    runs = [run_module(ROOT, lean, lean_seed, binary, env, sources, relative)]
                    if group == "positive_anchors" or runs[0]["live_lean_reached"]:
                        runs.extend(run_module(ROOT, lean, lean_seed, binary, env, sources, relative)
                                    for _ in range(REPEATS - 1))
                    modules.append({"source": relative, "source_sha256": digest(contained(ROOT, relative)),
                                    "runs": runs, "timing": timings(runs)})
                    print(f"{relative}: {','.join(run['outcome'] for run in runs)}", flush=True)
                groups[group] = {"modules": modules, "summary": aggregate(modules)}
        checks = decision(groups["representative"]["summary"], groups["positive_anchors"]["summary"],
                          groups["representative"]["modules"] + groups["positive_anchors"]["modules"])
        result = {"schema": "mumei.dual-checker-release-measurement/v1", "metadata": metadata,
                  "criteria": {"coverage_floor": COVERAGE_FLOOR, "max_median_total_ms": COST_MS,
                               "max_median_verify_ratio": COST_RATIO},
                  **groups, "criteria_met": checks, "recommend_review": all(checks.values())}
        with open_new(output, "w", encoding="utf-8", newline="\n") as destination:
            json.dump(result, destination, indent=2, sort_keys=True, allow_nan=False)
            destination.write("\n")
        return 0
    except (OSError, ValueError, subprocess.SubprocessError):
        print("measurement failed: check workspace, toolchain, and output prerequisites", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
