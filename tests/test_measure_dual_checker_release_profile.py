import hashlib
import json
import os
import re
import tempfile
from pathlib import Path

import pytest

from scripts import measure_dual_checker_release_profile as measure


ROOT = Path(__file__).resolve().parents[1]
DATE = "2026-12-26-dual-checker-release-profile"
EVIDENCE = ROOT / "docs" / "evidence" / DATE
ANALYSIS = ROOT / "docs" / "analysis" / f"{DATE}.md"


def book(*atoms, blockers=()):
    agreement = sum(comparison == "agreement" for _, comparison, _ in atoms)
    disagreement = sum(comparison == "disagreement" for _, comparison, _ in atoms)
    return {
        "summary": {"total": len(atoms)},
        "dual_checker_release": {
            "profile": "closed-integer-contracts/v1",
            "accepted": not blockers and bool(atoms) and all(reason == "both_discharged" for _, _, reason in atoms),
            "agreement": agreement,
            "comparable": agreement + disagreement,
            "incomparable": len(atoms) - agreement - disagreement,
            "blockers": list(blockers),
            "atoms": [{"atom": name, "comparison": comparison, "reason": reason}
                      for name, comparison, reason in atoms],
            "stages": [
                {"stage": stage, "relationship": relationship, "guarantee": "guarantee",
                 "added_trust": "trust", "recheck": "recheck"}
                for stage, relationship in measure.STAGES.items()
            ],
        },
    }


def phase(code, ms=10, status="exited"):
    return {"status": status, "exit_code": code, "elapsed_ms": ms}


def trial(report, outcome, total=30, live=False, count=None):
    return {"dual_checker_release": report, "outcome": outcome,
            "atom_count": count if count is not None else len(report["atoms"]),
            "live_lean_reached": live, "total_elapsed_ms": total,
            "phases": {name: phase(0) for name in measure.PHASES}}


def module(*runs):
    return {"runs": runs, "timing": measure.timings(runs)}


def test_linked_z3_probe_ignores_different_path_z3(tmp_path, monkeypatch):
    binary = tmp_path / "mumei"
    env = {"PATH": "/path/to/z3-4.8.12", "LD_LIBRARY_PATH": "/path/to/libz3-4.14.1"}
    native = (str(binary), "native-bundle", "observe-toolchain", "--json")
    versions = {
        ("z3", "--version"): "Z3 version 4.8.12 - 64 bit",
        native: json.dumps({
            "schema_version": "mumei.native-toolchain-observation/v1",
            "solvers": {"z3": {"binding": "linked", "version": "4.14.1.0"}},
        }),
    }
    calls = []

    def probe(args, cwd, effective_env):
        assert cwd == tmp_path
        assert effective_env == env
        calls.append(args)
        return versions[args]

    monkeypatch.setattr(measure, "probe", probe)
    assert measure.probe_linked_z3(binary, tmp_path, env) == "4.14.1.0"
    assert calls == [native]


@pytest.mark.parametrize("solver", [{}, {"binding": "external", "version": "4.8.12.0"},
                                    {"binding": "linked", "version": "unknown"}])
def test_linked_z3_probe_rejects_unusable_observation(solver, tmp_path, monkeypatch):
    monkeypatch.setattr(measure, "probe", lambda *_: json.dumps({
        "schema_version": "mumei.native-toolchain-observation/v1", "solvers": {"z3": solver},
    }))
    with pytest.raises(ValueError, match="linked Z3 version unavailable"):
        measure.probe_linked_z3(tmp_path / "mumei", tmp_path, {})


def test_first_runs_count_once_and_repeats_bound_cost():
    positive = measure.valid_report(book(("a", "agreement", "both_discharged")))
    blocked = measure.valid_report(book(("b", "incomparable", "unbound_evidence"),
                                        blockers=["unsupported_source"]))
    mixed = measure.valid_report(book(("c", "disagreement", "opposite_decisions"),
                                      ("d", "incomparable", "timeout")))
    representative = [
        module(*(trial(positive, "accepted", total=t, live=True) for t in (20, 40, 30))),
        module(trial(blocked, "rejected")),
        module(trial(mixed, "rejected")),
        module(trial(None, "claimbook_missing", count=2)),
    ]
    anchors = [module(*(trial(positive, "accepted", live=True) for _ in range(3)))
               for _ in measure.ANCHORS]
    rep = measure.aggregate(representative)
    anchor = measure.aggregate(anchors)
    assert (rep["modules"], rep["accepted_modules"], rep["module_acceptance_fraction"]) == (4, 1, 0.25)
    assert (rep["atoms"], rep["agreement"], rep["disagreement"], rep["comparable"]) == (6, 1, 1, 2)
    assert rep["atom_comparable_fraction"] == 2 / 6
    assert (rep["incomparable"], rep["unclassified_atoms"]) == (2, 2)
    assert rep["incomparable_reasons"] == {"timeout": 1, "unbound_evidence": 1}
    assert rep["blockers"] == {"unsupported_source": 1}
    assert rep["stages"] == positive["stages"]
    assert rep["live_modules"] == 1
    assert rep["live_module_median_total_ms"] == {"median": 30, "min": 30, "max": 30}
    assert representative[0]["timing"]["total"] == {"median": 30, "min": 20, "max": 40}
    assert representative[0]["timing"]["verify_ratio"] == {"median": 3, "min": 2, "max": 4}
    assert (anchor["accepted_modules"], anchor["agreement"]) == (2, 2)
    assert measure.decision(rep, anchor, representative + anchors) == {
        "coverage": False, "no_disagreements_or_unclassified_outcomes": False,
        "positive_anchors": True, "cost": True,
    }


def test_empty_cohort_and_empty_scope_cannot_pass():
    empty = measure.aggregate([])
    assert empty["module_acceptance_fraction"] is None
    assert empty["atom_comparable_fraction"] is None
    assert empty["first_run_timing_ms"]["total"] is None
    assert not measure.decision(empty, empty, [])["cost"]
    report = measure.valid_report(book(blockers=["empty_scope"]))
    assert not report["accepted"]


def test_explicit_outcomes_do_not_promote_refuted_obligations():
    payload = book(("a", "agreement", "both_refuted"))
    atom = payload["dual_checker_release"]["atoms"][0]
    atom.update(second_checker_outcome="refuted", obligation_bound=True)
    atom["refutation"] = {"assignments": {"x": "fake-dual-checker-witness-sentinel"}}
    report = measure.valid_report(payload)
    assert report["agreement"] == report["comparable"] == 1
    assert not report["accepted"]
    assert report["atoms"][0]["second_checker_outcome"] == "refuted"
    assert report["atoms"][0]["obligation_bound"] is True
    assert "fake-dual-checker-witness-sentinel" not in json.dumps(report)
    payload["dual_checker_release"]["accepted"] = True
    with pytest.raises(ValueError, match="inconsistent acceptance"):
        measure.valid_report(payload)


@pytest.mark.parametrize("reason", [
    "second_checker_nondecision", "obligation_binding_mismatch", "uncheckable_refutation",
])
def test_explicit_incomparable_reasons_are_recognized(reason):
    report = measure.valid_report(book(("a", "incomparable", reason)))
    assert report["atoms"][0]["reason"] == reason
    assert not report["accepted"]


@pytest.mark.parametrize(("comparison", "reason", "fields"), [
    ("agreement", "both_discharged", {"second_checker_outcome": "nondecision"}),
    ("disagreement", "opposite_decisions", {"second_checker_outcome": "refuted", "obligation_bound": False}),
    ("agreement", "both_discharged", {"second_checker_outcome": "refuted", "obligation_bound": True}),
    ("agreement", "both_refuted", {}),
    ("incomparable", "obligation_binding_mismatch", {"obligation_bound": True}),
    ("incomparable", "timeout", {"second_checker_outcome": "unknown"}),
    ("incomparable", "timeout", {"obligation_bound": "true"}),
])
def test_measurement_rejects_invalid_or_inconsistent_explicit_atom_fields(comparison, reason, fields):
    payload = book(("a", comparison, reason))
    payload["dual_checker_release"]["atoms"][0].update(fields)
    with pytest.raises(ValueError, match="invalid dual-checker report"):
        measure.valid_report(payload)


def test_repeat_failures_and_stage_drift_are_not_ignored():
    positive = measure.valid_report(book(("a", "agreement", "both_discharged")))
    unstable = module(trial(positive, "accepted", live=True), trial(positive, "bridge_error"))
    assert measure.aggregate([unstable])["accepted_modules"] == 0
    changed = measure.valid_report(book(("a", "agreement", "both_discharged")))
    changed["stages"][0]["guarantee"] = "different"
    with pytest.raises(ValueError, match="stage table"):
        measure.aggregate([unstable, module(trial(changed, "accepted"))])


@pytest.mark.parametrize(("payload", "status"), [
    (None, "missing"), (b"{", "malformed"), (b"[]", "malformed"),
    (b'{"a":1,"a":2}', "malformed"), (b'{"a":NaN}', "malformed"), (b"{}", "ok"),
])
def test_json_input(payload, status, tmp_path):
    path = tmp_path / "data.json"
    if payload is not None:
        path.write_bytes(payload)
    assert measure.read_json(path)[0] == status


def test_invalid_report_is_never_accepted():
    good = book(("a", "agreement", "both_discharged"))
    good["dual_checker_release"]["incomparable"] = 1
    with pytest.raises(ValueError, match="counts"):
        measure.valid_report(good)
    with pytest.raises(KeyError):
        measure.valid_report({})


@pytest.mark.parametrize(("phase_name", "code", "status", "book_state", "expected"), [
    ("verify", 4, "exited", "ok", "verify_error"),
    ("verify", 1, "exited", "ok", "verify_rejected"),
    ("verify", 3, "exited", "ok", "verify_inconclusive"),
    ("bridge", 1, "exited", "ok", "bridge_error"),
    ("bridge", None, "timeout", "ok", "bridge_timeout"),
    ("claims", 1, "exited", "ok", "claims_exit_mismatch"),
    ("claims", 0, "exited", "missing", "claimbook_missing"),
    ("claims", 0, "exited", "malformed", "claimbook_malformed"),
    ("claims", 0, "exited", "ok", "accepted"),
])
def test_phase_failures_cannot_pass(phase_name, code, status, book_state, expected):
    phases = {name: phase(0) for name in measure.PHASES}
    phases[phase_name] = phase(code, status=status)
    inputs = dict.fromkeys(("original", "bridge", "bridge_summary"), "ok")
    assert measure.classify(phases, book_state, {"accepted": True}, inputs, True) == expected


def test_gate_rejection_is_valid_only_with_expected_exit():
    phases = {name: phase(0) for name in measure.PHASES}
    phases["claims"] = phase(1)
    inputs = dict.fromkeys(("original", "bridge", "bridge_summary"), "ok")
    assert measure.classify(phases, "ok", {"accepted": False}, inputs, True) == "rejected"
    inputs["bridge"] = "malformed"
    assert measure.classify(phases, "ok", {"accepted": False}, inputs, True) == "bridge_malformed"


@pytest.mark.parametrize(("execution", "expected"), [
    ({"operational_state": "completed", "build_state": "success",
      "certificate_output_state": "written"}, "accepted"),
    ({"operational_state": "completed", "build_state": "success",
      "certificate_output_state": "pending"}, "bridge_incomplete"),
    ({"operational_state": "degraded", "build_state": "failed",
      "certificate_output_state": "written"}, "bridge_incomplete"),
    (None, "bridge_incomplete"),
])
def test_bridge_exit_zero_cannot_replace_completed_build_evidence(execution, expected):
    phases = {name: phase(0) for name in measure.PHASES}
    inputs = dict.fromkeys(("original", "bridge", "bridge_summary"), "ok")
    completed = measure.bridge_completed({"execution": execution})
    assert measure.classify(phases, "ok", {"accepted": True}, inputs, completed) == expected


def test_containment_and_sorted_discovery(tmp_path):
    root = tmp_path / "source"
    tree = root / "std"
    tree.mkdir(parents=True)
    (tree / "z.mm").touch()
    (tree / "a.mm").touch()
    assert measure.source_files(root, "std") == ["std/a.mm", "std/z.mm"]
    for path in ("../outside", tmp_path / "outside"):
        with pytest.raises(ValueError, match="contained"):
            measure.contained(root, path)
    (tree / "escaped.mm").symlink_to(tmp_path / "outside")
    with pytest.raises(ValueError, match="symlinks"):
        measure.source_files(root, "std")


@pytest.fixture
def symlinked_tmpdir(tmp_path, monkeypatch):
    parent = tmp_path.resolve() / "real-temp"
    parent.mkdir()
    alias = tmp_path / "tmp-alias"
    alias.symlink_to(parent, target_is_directory=True)
    monkeypatch.setenv("TMPDIR", str(alias))
    monkeypatch.setattr(tempfile, "tempdir", None)
    return alias, parent


def test_workspace_in_symlinked_tmpdir_supports_regular_io(symlinked_tmpdir):
    alias, parent = symlinked_tmpdir
    with measure.temporary_workspace("dual-checker-support-") as workspace:
        assert workspace.parent == parent
        assert (alias / workspace.name).is_dir()
        original = measure.contained(alias / workspace.name, "original")
        assert original == workspace / "original"
        with measure.open_new(original, "wb") as stream:
            stream.write(b"support")
        copy = measure.contained(workspace, "copy")
        measure.copy_regular(original, copy)
        assert measure.read_regular(copy) == b"support"
    assert not workspace.exists()


def test_workspace_in_symlinked_tmpdir_rejects_internal_aliases_and_special_files(symlinked_tmpdir):
    alias, _ = symlinked_tmpdir
    with measure.temporary_workspace("dual-checker-") as workspace:
        real = workspace / "real"
        real.mkdir()
        (real / "file").touch()
        (workspace / "dir-link").symlink_to(real, target_is_directory=True)
        (workspace / "file-link").symlink_to(real / "file")
        os.mkfifo(workspace / "fifo")
        for relative in ("dir-link/file", "file-link"):
            with pytest.raises(ValueError, match="symlinks"):
                measure.contained(alias / workspace.name, relative)
            with pytest.raises((OSError, ValueError)):
                measure.read_regular(workspace / relative)
        with pytest.raises(ValueError, match="regular files"):
            measure.contained(workspace, "fifo")


def test_artifact_io_rejects_fifo_and_symlinks(tmp_path):
    clean = tmp_path / "clean"
    clean.mkdir()
    measure.copy_regular(Path(__file__), clean / "copy")
    assert measure.digest(clean / "copy") == measure.digest(Path(__file__))
    (tmp_path / "symlink").symlink_to(clean, target_is_directory=True)
    (tmp_path / "alias").symlink_to(clean / "copy")
    os.mkfifo(tmp_path / "fifo")
    for path in ("symlink/copy", "alias", "fifo", "clean"):
        assert measure.read_json(tmp_path / path) == ("malformed", None)
        with pytest.raises((OSError, ValueError)):
            measure.digest(tmp_path / path)
    for path in ("symlink/target", "alias", "fifo", "clean/../target"):
        with pytest.raises((OSError, ValueError)):
            measure.open_new(tmp_path / path, "wb")
    assert not (clean / "target").exists()


def test_nonregular_original_never_reaches_bridge_or_claims(tmp_path, monkeypatch):
    path = "source.mm"
    (tmp_path / path).write_text("atom sample", encoding="utf-8")

    def verify(command, cwd, _env):
        assert command[1] == "verify"
        os.mkfifo(cwd / "source.proof.json")
        return phase(0)

    monkeypatch.setattr(measure, "command", verify)
    trial = measure.run_module(tmp_path, tmp_path, tmp_path, tmp_path / "mumei", {}, [path], path)
    assert trial["outcome"] == "original_malformed"
    assert trial["atom_count"] == 1
    assert trial["phases"]["bridge"]["status"] == "skipped"
    assert trial["phases"]["claims"]["status"] == "skipped"


def test_evidence_sha256_bytes_and_complete_cohorts():
    files = {path.name for path in EVIDENCE.iterdir() if path.is_file()}
    assert files == {path.name for path in EVIDENCE.iterdir()}
    lines = measure.read_regular(EVIDENCE / "SHA256SUMS").decode("ascii").splitlines()
    manifest = {name: pin for pin, name in (line.split("  ") for line in lines)}
    assert len(lines) == len(manifest)
    assert manifest.keys() == files - {"SHA256SUMS"}
    entries = re.findall(
        r"^\| `([^\x60]+)` \| `([0-9a-f]{64})` \| ([0-9]+) \|$",
        measure.read_regular(ANALYSIS).decode("utf-8"), re.M,
    )
    report_pins = {name: (pin, int(size)) for name, pin, size in entries}
    assert len(entries) == len(report_pins)
    assert report_pins.keys() == files
    for name, (pin, size) in report_pins.items():
        data = measure.read_regular(measure.contained(EVIDENCE, name))
        assert (hashlib.sha256(data).hexdigest(), len(data)) == (pin, size)
        if name in manifest:
            assert manifest[name] == pin
    state, data = measure.read_json(EVIDENCE / "measurement.json")
    assert state == "ok"
    assert re.fullmatch(r"[0-9a-f]{64}", data["metadata"]["script_sha256"])
    for cohort in ("representative", "positive_anchors"):
        modules = data[cohort]["modules"]
        paths = [item["source"] for item in modules]
        if cohort == "positive_anchors":
            assert paths == list(measure.ANCHORS)
        else:
            assert paths == sorted(set(paths))
            assert all(path.startswith(("std/", "examples/")) and path.endswith(".mm") for path in paths)
        assert measure.aggregate(modules) == data[cohort]["summary"]
        for item in modules:
            assert re.fullmatch(r"[0-9a-f]{64}", item["source_sha256"])
            repeated = cohort == "positive_anchors" or item["runs"][0]["live_lean_reached"]
            assert len(item["runs"]) == (measure.REPEATS if repeated else 1)
            assert measure.timings(item["runs"]) == item["timing"]
