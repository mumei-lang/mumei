"""Tests for the Machine-TV canonicalization cohort scan machinery.

Everything is offline over the pinned committed evidence set. Mutation tests
copy the pinned artifacts into tmp directories and tamper with the copies;
the committed evidence bytes are never modified.
"""

import copy
import gzip
import hashlib
import importlib
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import scripts.machine_tv_canonicalization_scan as scan_mod
from scripts.machine_tv_canonicalization_scan import (
    BOUNDARY_STATEMENTS,
    COUNT_KEYS,
    DEFAULT_EVIDENCE_DIR,
    DEFAULT_OUTPUT,
    DEFAULT_PREDECESSOR_DIR,
    EXPECTED_FALLBACK_PROVENANCE,
    SCAN_SCHEMA,
    ScanError,
    _load_pinned_artifacts,
    aggregate_cohort,
    build_scan,
    canonical_json,
    compare_predecessor,
    derive_population,
    scan_independent_semantics,
    scan_objdump_lines,
    strict_json_loads,
    validate_scan_artifact,
)

REPO_ROOT = Path(__file__).resolve().parent.parent
EVIDENCE = REPO_ROOT / DEFAULT_EVIDENCE_DIR
PREDECESSOR = REPO_ROOT / DEFAULT_PREDECESSOR_DIR
ARTIFACT = REPO_ROOT / DEFAULT_OUTPUT
CLI = REPO_ROOT / "scripts" / "machine_tv_canonicalization_scan.py"
FIXTURE_OBJDUMP = REPO_ROOT / "tests" / "fixtures" / "machine-tv" / "synthetic_positive_f0a0.objdump.txt"
_STAGE3_MANIFEST = (
    REPO_ROOT / "docs/evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json"
)
_STAGE4_MANIFEST = (
    REPO_ROOT / "docs/evidence/machine-tv/2026-12-13-stage4-re-decision/manifest.json"
)
_STAGE4_RERUN_MANIFEST = (
    REPO_ROOT / "docs/evidence/machine-tv/2026-12-13-stage4-re-decision-2/manifest.json"
)
_STAGE4_EVIDENCE = (
    (_STAGE4_MANIFEST, "--stage4"),
    (_STAGE4_RERUN_MANIFEST, "--stage4-rerun"),
)


def _run_stage3_verifier(manifest, *options):
    return subprocess.run(
        [sys.executable, REPO_ROOT / "scripts/verify_machine_tv_stage3_measurement.py",
         *options, manifest],
        capture_output=True,
        text=True,
        check=False,
    )


def test_stage3_head_measurement_recomputes_pinned_coverage():
    result = _run_stage3_verifier(_STAGE3_MANIFEST)
    assert result.returncode == 0, result.stderr
    summary, message = result.stdout.splitlines()
    assert message == "Stage-3 measurement evidence verified"
    coverage = json.loads(summary)
    assert coverage["false_acceptance"] == {"buggy": 0, "fixed": 0}
    assert coverage["default"]["buggy"] == {"source_outside_profile": 2, "source_refuted": 69}
    for mode in ("advisory", "required"):
        assert coverage["read_only_sib"][mode] == {"PY02-D04": {"parse_row": 1}}
        stats = coverage["opt_in"][mode]
        assert stats["cases_passing"] == stats["cases_total"] == 58
        assert stats["functions_checked_all"] == stats["functions_total"] == 183
        assert stats["checked_instructions"] == sum(stats["family_counts"].values()) == 1173
        assert stats["unchecked_instructions"] == stats["mismatches"] == 0


def test_stage3_head_measurement_report_pins_every_artifact():
    report = REPO_ROOT / "docs/analysis/2026-12-13-machine-tv-stage3-head-coverage.md"
    _, pins = report.read_text().split("## Digest pins\n", maxsplit=1)
    rows = re.findall(r"^\| `([^`]+)` \| (\d+) \| `([0-9a-f]{64})` \|$", pins, re.MULTILINE)
    artifacts = {*json.loads(_STAGE3_MANIFEST.read_bytes())["artifacts"], _STAGE3_MANIFEST.name}
    assert len(rows) == len(artifacts)
    assert {name for name, _, _ in rows} == artifacts
    for name, size, digest in rows:
        data = (_STAGE3_MANIFEST.parent / name).read_bytes()
        assert (int(size), digest) == (len(data), hashlib.sha256(data).hexdigest())


@pytest.mark.parametrize(("manifest", "option"), _STAGE4_EVIDENCE)
def test_stage4_redecision_recomputes_pinned_evidence(manifest, option):
    result = _run_stage3_verifier(manifest, option)
    assert result.returncode == 0, result.stderr
    summary, message = result.stdout.splitlines()
    assert message == "Stage-4 measurement evidence verified"
    coverage = json.loads(summary)
    assert coverage["default"] == {
        "fixed": {"accepted": 58, "inconclusive": 1, "source_outside_profile": 2,
                  "source_recheck_refuted": 10},
        "buggy": {"source_outside_profile": 2, "source_refuted": 69},
    }
    assert coverage["false_acceptance"] == {"buggy": 0, "fixed": 0}
    for mode in ("advisory", "required"):
        stats = coverage["opt_in"][mode]
        assert stats["cases_passing"] == stats["cases_total"] == 58
        assert stats["functions_checked_all"] == stats["functions_total"] == 183
        assert stats["checked_instructions"] == 1173
        assert stats["unchecked_instructions"] == stats["mismatches"] == 0
    baseline_coverage = json.loads(_STAGE3_MANIFEST.read_bytes())["expected"]
    assert coverage == baseline_coverage

    inventories = []
    for evidence in (_STAGE3_MANIFEST, manifest):
        records = json.loads(gzip.decompress(
            (evidence.parent / "retained-observations.json.gz").read_bytes()
        ))["records"]
        inventories.append({(r["id"], r["variant"]): (r["object_sha256"], set(r["modes"]))
                            for r in records})
    assert len(inventories[1]) == 69
    assert inventories[0] == inventories[1]

    bench = json.loads((manifest.parent / "machine_tv_bench.json").read_bytes())
    py02_d05 = next(case for case in bench["cases"] if case["id"] == "PY02-D05")
    for variant in ("fixed", "buggy"):
        assert py02_d05[variant]["native"]["outcome"] == "source_outside_profile"
        assert "build_id" not in py02_d05[variant]["native"]


@pytest.mark.parametrize("manifest", [_STAGE4_MANIFEST, _STAGE4_RERUN_MANIFEST])
def test_stage4_report_pins_every_artifact(manifest):
    report_name = manifest.parent.name.replace("stage4", "machine-tv-stage4")
    report = REPO_ROOT / "docs/analysis" / f"{report_name}.md"
    _, pins = report.read_text().split("## Digest pins\n", maxsplit=1)
    rows = re.findall(r"^\| `([^`]+)` \| (\d+) \| `([0-9a-f]{64})` \|$", pins, re.MULTILINE)
    artifacts = {*json.loads(manifest.read_bytes())["artifacts"], manifest.name}
    assert len(rows) == len(artifacts)
    assert {name for name, _, _ in rows} == artifacts
    for name, size, digest in rows:
        data = (manifest.parent / name).read_bytes()
        assert (int(size), digest) == (len(data), hashlib.sha256(data).hexdigest())


@pytest.mark.parametrize(("manifest", "option"), _STAGE4_EVIDENCE)
def test_stage4_redecision_rejects_missing_oracle_even_with_new_digest(tmp_path, manifest, option):
    shutil.copytree(manifest.parent, tmp_path, dirs_exist_ok=True)
    name = "machine-tv-controls.log.gz"
    original = gzip.decompress((tmp_path / name).read_bytes())
    changed, count = re.subn(
        rb"^test [\w:]+::pinned_f0_adapter_raw_controls_and_object_lease \.\.\. ok\n",
        b"", original, flags=re.MULTILINE,
    )
    assert count == 1
    (tmp_path / name).write_bytes(gzip.compress(changed, mtime=0))
    result = _run_stage3_verifier(tmp_path / "manifest.json", option)
    assert result.returncode == 1
    assert "digest/size mismatch" in result.stderr
    manifest = _repin_stage3_artifact(tmp_path, name, gzip.compress(changed, mtime=0))
    result = _run_stage3_verifier(manifest, option)
    assert result.returncode == 1
    assert ("Stage 4 oracle missing, duplicate or failed: "
            "pinned_f0_adapter_raw_controls_and_object_lease") in result.stderr


def test_stage4_rerun_rejects_previous_revision_and_control_log(tmp_path):
    result = _run_stage3_verifier(_STAGE4_MANIFEST, "--stage4-rerun")
    assert result.returncode == 1
    assert "wrong Stage 4 measured revision" in result.stderr

    shutil.copytree(_STAGE4_RERUN_MANIFEST.parent, tmp_path, dirs_exist_ok=True)
    name = "machine-tv-controls.log.gz"
    old_log = (_STAGE4_MANIFEST.parent / name).read_bytes()
    manifest = _repin_stage3_artifact(tmp_path, name, old_log)
    result = _run_stage3_verifier(manifest, "--stage4-rerun")
    assert result.returncode == 1
    assert ("Stage 4 oracle missing, duplicate or failed: "
            "py02_d05_compiled_ports_match_bounded_body_and_check_original_sum") in result.stderr


def test_stage3_head_measurement_rejects_unpinned_bytes_and_changed_summary(tmp_path):
    manifest = tmp_path / "manifest.json"
    shutil.copytree(_STAGE3_MANIFEST.parent, tmp_path, dirs_exist_ok=True)
    doc = json.loads(manifest.read_bytes())
    doc["expected"]["read_only_sib"]["required"] = {}
    manifest.write_text(json.dumps(doc))
    changed_summary = _run_stage3_verifier(manifest)
    assert changed_summary.returncode == 1
    assert "recomputed coverage differs from manifest" in changed_summary.stderr

    (tmp_path / "machine-tv-controls.log.gz").write_bytes(b"replaced")
    tampered = _run_stage3_verifier(manifest)
    assert tampered.returncode == 1
    assert "machine-tv-controls.log.gz: digest/size mismatch" in tampered.stderr


def test_stage3_head_measurement_rejects_repinned_object_mismatch(tmp_path):
    shutil.copytree(_STAGE3_MANIFEST.parent, tmp_path, dirs_exist_ok=True)
    archive = tmp_path / "retained-observations.json.gz"
    observations = json.loads(gzip.decompress(archive.read_bytes()))
    observations["records"][0]["object_sha256"] = "0" * 64
    updated = gzip.compress(json.dumps(observations).encode(), mtime=0)
    archive.write_bytes(updated)

    manifest = tmp_path / "manifest.json"
    doc = json.loads(manifest.read_bytes())
    doc["artifacts"][archive.name] = {
        "bytes": len(updated),
        "sha256": hashlib.sha256(updated).hexdigest(),
    }
    manifest.write_text(json.dumps(doc))
    result = _run_stage3_verifier(manifest)
    assert result.returncode == 1
    assert "object digest mismatch" in result.stderr


@pytest.mark.parametrize(
    ("mutation", "error"),
    [
        ("report_total", "report counters disagree with function totals"),
        ("family_count_bool", "invalid checked family counts"),
        ("unknown_report_field", "independent report: unexpected shape"),
        ("duplicate_descriptor_key", "duplicate JSON object key"),
        ("check_overlap", "recheck check lists disagree"),
    ],
)
def test_stage3_head_measurement_rejects_repinned_descriptor(tmp_path, mutation, error):
    shutil.copytree(_STAGE3_MANIFEST.parent, tmp_path, dirs_exist_ok=True)
    archive = tmp_path / "retained-observations.json.gz"
    observations = json.loads(gzip.decompress(archive.read_bytes()))
    run = next(r["modes"]["required"] for r in observations["records"] if r["modes"])
    descriptor = json.loads(run["stdout"])
    report = descriptor["independent_semantics"]
    if mutation == "report_total":
        report["checked_instruction_count"] += 1
    elif mutation == "family_count_bool":
        forms = next(iter(report["functions"].values()))["checked_forms"]
        forms[next(iter(forms))] = True
    elif mutation == "unknown_report_field":
        report["unexpected"] = None
    elif mutation == "check_overlap":
        descriptor["checks_performed"].append(descriptor["checks_not_performed"][0])
    run["stdout"] = json.dumps(descriptor)
    if mutation == "duplicate_descriptor_key":
        run["stdout"] = '{"independent_semantics": null, ' + run["stdout"][1:]
    manifest = _repin_stage3_artifact(
        tmp_path, archive.name, gzip.compress(json.dumps(observations).encode(), mtime=0)
    )
    result = _run_stage3_verifier(manifest)
    assert result.returncode == 1
    assert error in result.stderr


def _repin_stage3_artifact(directory, name, data):
    (directory / name).write_bytes(data)
    manifest = directory / "manifest.json"
    doc = json.loads(manifest.read_bytes())
    doc["artifacts"][name] = {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
    manifest.write_text(json.dumps(doc))
    return manifest


def test_stage3_head_measurement_rejects_duplicate_control_result(tmp_path):
    shutil.copytree(_STAGE3_MANIFEST.parent, tmp_path, dirs_exist_ok=True)
    name = "machine-tv-controls.log.gz"
    log = gzip.decompress((tmp_path / name).read_bytes())
    control = next(line for line in log.splitlines()
                   if b"::sib_rsp_index_and_unencodable_scale_are_fail_closed ... ok" in line)
    manifest = _repin_stage3_artifact(
        tmp_path, name, gzip.compress(log + control.replace(b"... ok", b"... FAILED") + b"\n", mtime=0)
    )
    result = _run_stage3_verifier(manifest)
    assert result.returncode == 1
    assert "control missing, duplicate or failed:" in result.stderr


def _copy_evidence(tmp_path, src=EVIDENCE, name="evidence"):
    dest = tmp_path / name
    shutil.copytree(src, dest)
    return dest


def _rewrite_json(evidence_dir, logical_filename, mutate):
    """Load a JSON artifact inside a copied evidence dir, mutate it, write it back.

    Returns nothing; the manifest digest pin intentionally still references the
    original bytes, so tampering must be caught by the digest check unless the
    manifest itself is regenerated by the test.
    """
    path = evidence_dir / logical_filename
    doc = json.loads(path.read_text(encoding="utf-8"))
    mutate(doc)
    path.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")


def _repin_manifest(evidence_dir):
    """Recompute manifest sha256 pins inside a copied evidence dir after mutation."""
    import hashlib

    manifest_path = evidence_dir / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    for entry in manifest["artifacts"].values():
        data = (evidence_dir / entry["path"]).read_bytes()
        entry["sha256"] = hashlib.sha256(data).hexdigest()
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")


# ---------------------------------------------------------------------------
# Committed-artifact determinism and validation
# ---------------------------------------------------------------------------


def test_committed_artifact_exists_and_validates():
    assert ARTIFACT.is_file()
    problems = validate_scan_artifact(ARTIFACT.read_bytes(), EVIDENCE, PREDECESSOR)
    assert problems == []


def test_committed_artifact_is_byte_identical_to_recomputation():
    recomputed = canonical_json(build_scan(EVIDENCE, PREDECESSOR))
    assert ARTIFACT.read_bytes() == recomputed


def test_scan_is_deterministic_across_runs():
    first = canonical_json(build_scan(EVIDENCE, PREDECESSOR))
    second = canonical_json(build_scan(EVIDENCE, PREDECESSOR))
    assert first == second


def test_artifact_has_no_machine_local_paths_or_timestamps():
    text = ARTIFACT.read_text(encoding="utf-8")
    assert "/home/" not in text
    assert "/tmp/" not in text


def test_artifact_top_level_keyset_exact():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    assert set(artifact) == {
        "schema_version",
        "inputs",
        "population",
        "per_case",
        "cohort",
        "boundary",
        "synthetic_positive_control",
        "predecessor_invariance",
    }
    assert artifact["schema_version"] == SCAN_SCHEMA


def test_artifact_boundary_statements_exact():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    assert artifact["boundary"] == BOUNDARY_STATEMENTS
    assert any("never_post_outcome" in item for item in artifact["boundary"])
    assert any("no_correctness_claim" in item for item in artifact["boundary"])


# ---------------------------------------------------------------------------
# Population derivation honesty
# ---------------------------------------------------------------------------


def test_population_is_58_fixed_accepted_cases():
    docs, _, _ = _load_pinned_artifacts(EVIDENCE)
    population = derive_population(docs["machine_tv_bench"])
    assert len(population) == 58
    assert population == sorted(population)
    assert len(set(population)) == 58


def test_population_matches_independent_semantics_case_set():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    per_case_ids = sorted(row["id"] for row in artifact["per_case"])
    assert per_case_ids == artifact["population"]["case_ids"]
    assert artifact["population"]["case_count"] == 58


def test_population_derivation_statement_present():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    assert "never selected after outcomes" in artifact["population"]["derivation"]


# ---------------------------------------------------------------------------
# Cohort numbers reproduce the pinned measurement report
# ---------------------------------------------------------------------------


def test_cohort_zero_canonicalization_firing():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    cohort = artifact["cohort"]
    assert cohort["case_count"] == 58
    assert cohort["canonicalized_firing_case_count"] == 0
    assert cohort["canonicalized_firing_case_ids"] == []
    totals = cohort["totals"]
    assert totals["f0a0_canonicalized_exact_right_zero_store_count"] == 0
    assert totals["zero_right_rewrite_count"] == 0
    assert totals["bvadd_zero_right_rewrite_count"] == 0
    assert totals["bvsub_zero_right_rewrite_count"] == 0


def test_cohort_direct_rows_match_measurement_report():
    # the F0-A0 measurement report section 4 pins 8 direct rows, 8 distinct
    # static sites and 40 completed-path admissions in both modes
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    totals = artifact["cohort"]["totals"]
    assert totals["direct_exact_ast_store_count"] == 8
    assert totals["distinct_static_store_site_count"] == 8
    assert totals["path_occurrence_count"] == 40
    assert totals["store_count"] == 8


def test_every_case_modes_agree():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    for row in artifact["per_case"]:
        assert row["modes_agree"] is True
        assert set(row["counts"]) == set(COUNT_KEYS)


def test_synthetic_positive_control_fires():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    control = artifact["synthetic_positive_control"]
    assert control["fires_canonicalization"] is True
    assert control["canonicalized_rows"] == 4
    assert control["bvadd_zero_right_rewrites"] == 4
    assert control["bvsub_zero_right_rewrites"] == 0


# ---------------------------------------------------------------------------
# Conservative-fallback negative evidence (predecessor invariance)
# ---------------------------------------------------------------------------


def test_predecessor_invariance_holds_on_pinned_measurements():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    invariance = artifact["predecessor_invariance"]
    assert invariance["invariant_holds"] is True
    assert invariance["problems"] == []
    assert invariance["case_set_equal"] is True
    assert invariance["per_case_exit_equal"] is True
    assert invariance["mismatches_equal"] is True
    assert all(invariance["summary_fields_equal"].values())


def test_predecessor_invariance_scope_is_explicit():
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    invariance = artifact["predecessor_invariance"]
    assert invariance["scope"] == "shared_measurement_surface_only"
    assert invariance["not_compared"] == ["production_admission (absent from the predecessor schema)"]


def test_compare_predecessor_detects_summary_divergence():
    cur_docs, _, _ = _load_pinned_artifacts(EVIDENCE)
    pre_docs, _, _ = _load_pinned_artifacts(PREDECESSOR)
    mutated = copy.deepcopy(pre_docs["independent_semantics"])
    mutated["summary"]["advisory"]["checked_instructions"] += 1
    result = compare_predecessor(cur_docs["independent_semantics"], mutated)
    assert result["invariant_holds"] is False
    assert any("checked_instructions" in problem for problem in result["problems"])


def test_compare_predecessor_detects_case_drop():
    cur_docs, _, _ = _load_pinned_artifacts(EVIDENCE)
    pre_docs, _, _ = _load_pinned_artifacts(PREDECESSOR)
    mutated = copy.deepcopy(pre_docs["independent_semantics"])
    mutated["cases"] = mutated["cases"][1:]
    result = compare_predecessor(cur_docs["independent_semantics"], mutated)
    assert result["invariant_holds"] is False
    assert result["case_set_equal"] is False


def test_compare_predecessor_detects_exit_flip():
    cur_docs, _, _ = _load_pinned_artifacts(EVIDENCE)
    pre_docs, _, _ = _load_pinned_artifacts(PREDECESSOR)
    mutated = copy.deepcopy(pre_docs["independent_semantics"])
    mutated["cases"][0]["advisory"]["exit"] = 1
    result = compare_predecessor(cur_docs["independent_semantics"], mutated)
    assert result["invariant_holds"] is False
    assert result["per_case_exit_equal"] is False


# ---------------------------------------------------------------------------
# Fallback provenance pins (negative evidence mechanization, per-case)
# ---------------------------------------------------------------------------


def test_fallback_provenance_pinned_in_artifact_scan():
    docs, _, _ = _load_pinned_artifacts(EVIDENCE)
    population = derive_population(docs["machine_tv_bench"])
    per_case = scan_independent_semantics(docs["independent_semantics"], population, "test")
    assert len(per_case) == 58


@pytest.mark.parametrize("field,value", sorted(EXPECTED_FALLBACK_PROVENANCE.items()))
def test_fallback_provenance_field_values(field, value):
    raw = json.loads((EVIDENCE / "f0a0_independent_semantics.json").read_text(encoding="utf-8"))
    for case in raw["cases"]:
        for mode in ("advisory", "required"):
            provenance = case[mode]["stdout_json"]["production_admission"]["fallback_provenance"]
            assert provenance[field] == value


# ---------------------------------------------------------------------------
# Tamper detection (copies in tmp dirs; committed bytes never touched)
# ---------------------------------------------------------------------------


def test_digest_mismatch_detected_on_tampered_artifact(tmp_path):
    evidence = _copy_evidence(tmp_path)
    target = evidence / "f0a0_independent_semantics.json"
    data = bytearray(target.read_bytes())
    data[100] ^= 0x01
    target.write_bytes(bytes(data))
    with pytest.raises(ScanError, match="digest mismatch"):
        _load_pinned_artifacts(evidence)


def test_missing_pinned_artifact_detected(tmp_path):
    evidence = _copy_evidence(tmp_path)
    (evidence / "machine_tv_bench.json").unlink()
    with pytest.raises(ScanError, match="symlink"):
        _load_pinned_artifacts(evidence)


def test_symlinked_pinned_artifact_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)
    target = evidence / "machine_tv_bench.json"
    original = target.read_bytes()
    target.unlink()
    other = tmp_path / "elsewhere.json"
    other.write_bytes(original)
    target.symlink_to(other)
    with pytest.raises(ScanError, match="symlink"):
        _load_pinned_artifacts(evidence)


def test_manifest_keyset_violation_detected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        doc["artifacts"]["machine_tv_bench"]["extra"] = 1

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="exact keys"):
        _load_pinned_artifacts(evidence)


def test_manifest_path_traversal_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        doc["artifacts"]["machine_tv_bench"]["path"] = "../escape.json"

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="unsafe path"):
        _load_pinned_artifacts(evidence)


def test_strict_json_rejects_duplicate_keys():
    with pytest.raises(ScanError, match="duplicate"):
        strict_json_loads(b'{"a": 1, "a": 2}', "test")


@pytest.mark.parametrize("constant", [b"NaN", b"Infinity", b"-Infinity"])
def test_strict_json_rejects_nonfinite(constant):
    with pytest.raises(ScanError, match="non-finite"):
        strict_json_loads(b'{"a": ' + constant + b"}", "test")


def test_strict_json_rejects_malformed():
    with pytest.raises(ScanError, match="invalid JSON"):
        strict_json_loads(b"{not json", "test")


def test_population_mismatch_detected_when_case_dropped(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        doc["cases"] = doc["cases"][1:]
        doc["accepted_cases"] = len(doc["cases"])

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="does not equal the derived population"):
        build_scan(evidence, PREDECESSOR)


def test_extra_case_detected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        extra = copy.deepcopy(doc["cases"][0])
        extra["id"] = "ZZ99-INJECTED"
        doc["cases"].append(extra)
        doc["accepted_cases"] = len(doc["cases"])

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="does not equal the derived population"):
        build_scan(evidence, PREDECESSOR)


def test_mode_divergence_detected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        case = next(
            item for item in doc["cases"]
            if item["advisory"]["stdout_json"]["production_admission"]["counts"]["store_count"] > 0
        )
        pa = case["advisory"]["stdout_json"]["production_admission"]
        # keep advisory internally consistent (zero everything) but divergent from required
        pa["stores"] = []
        for key in COUNT_KEYS:
            pa["counts"][key] = 0

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="diverge"):
        build_scan(evidence, PREDECESSOR)


def test_fallback_provenance_mutation_detected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        pa = doc["cases"][0]["advisory"]["stdout_json"]["production_admission"]
        pa["fallback_provenance"]["memory_source_arithmetic"] = "canonicalized"

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="fallback provenance deviates"):
        build_scan(evidence, PREDECESSOR)


def test_schema_version_mutation_detected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        pa = doc["cases"][0]["advisory"]["stdout_json"]["production_admission"]
        pa["schema_version"] = "mumei.machine-tv-production-admission/v2"

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="unexpected production_admission schema"):
        build_scan(evidence, PREDECESSOR)


def test_counts_recount_crosscheck_detects_inconsistent_counts(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        case = next(
            item for item in doc["cases"]
            if item["advisory"]["stdout_json"]["production_admission"]["counts"]["store_count"] > 0
        )
        for mode in ("advisory", "required"):
            pa = case[mode]["stdout_json"]["production_admission"]
            # inflate the count without adding rows: internally inconsistent
            pa["counts"]["store_count"] += 1

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="recount disagrees|grouped row count disagrees"):
        build_scan(evidence, PREDECESSOR)


def test_canonicalized_firing_would_be_counted(tmp_path):
    """Positive control for the aggregation itself: injected canonical rows must surface."""
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        case = doc["cases"][0]
        for mode in ("advisory", "required"):
            pa = case[mode]["stdout_json"]["production_admission"]
            row = {
                "recognition": "f0a0_canonicalized_exact_right_zero",
                "rewrite_operations": ["bvadd"],
                "instruction_offset": 7,
                "instruction": "movq %rsi, (%rdi)",
                "displacement": 0,
                "path_occurrences": 1,
                "function": "transfer",
            }
            pa["stores"] = [row]
            for key in COUNT_KEYS:
                pa["counts"][key] = 0
            pa["counts"]["store_count"] = 1
            pa["counts"]["distinct_static_store_site_count"] = 1
            pa["counts"]["f0a0_canonicalized_exact_right_zero_store_count"] = 1
            pa["counts"]["zero_right_rewrite_count"] = 1
            pa["counts"]["bvadd_zero_right_rewrite_count"] = 1
            pa["counts"]["path_occurrence_count"] = 1

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    artifact = build_scan(evidence, PREDECESSOR)
    cohort = artifact["cohort"]
    assert cohort["canonicalized_firing_case_count"] == 1
    assert cohort["canonicalized_firing_case_ids"] == [artifact["per_case"][0]["id"]]
    assert cohort["totals"]["f0a0_canonicalized_exact_right_zero_store_count"] == 1
    assert cohort["totals"]["bvadd_zero_right_rewrite_count"] == 1


# ---------------------------------------------------------------------------
# Validator behavior
# ---------------------------------------------------------------------------


def test_validate_rejects_tampered_committed_bytes(tmp_path):
    tampered = bytearray(ARTIFACT.read_bytes())
    # flip a digit inside the cohort totals without breaking JSON
    text = tampered.decode("utf-8").replace('"case_count": 58', '"case_count": 57', 1)
    problems = validate_scan_artifact(text.encode("utf-8"), EVIDENCE, PREDECESSOR)
    assert problems
    assert any("differ" in problem or "recomputation" in problem for problem in problems)


def test_validate_rejects_nonfinite_artifact():
    problems = validate_scan_artifact(b'{"schema_version": NaN}', EVIDENCE, PREDECESSOR)
    assert problems


def test_validate_rejects_duplicate_keys_artifact():
    problems = validate_scan_artifact(b'{"schema_version": 1, "schema_version": 2}', EVIDENCE, PREDECESSOR)
    assert problems


# ---------------------------------------------------------------------------
# Lexical zero-immediate scanner
# ---------------------------------------------------------------------------


def test_lexical_scan_positive_control_fires_exactly():
    rows = scan_objdump_lines(FIXTURE_OBJDUMP.read_text(encoding="utf-8").splitlines(), "synthetic-positive")
    assert len(rows) == 1
    row = rows[0]
    assert row["instruction_offset"] == 3
    assert row["mnemonic"] == "add"
    assert row["operands"] == "$0x0,%rdi"
    assert row["source"] == "synthetic-positive"


def test_lexical_fixture_disassembly_matches_fixture_bytes():
    """Pin the disassembly fixture against the committed machine-code bytes.

    The objdump text fixture is a derived convenience artifact; this test fails
    if the synthetic positive fixture bytes change without regenerating it.
    """
    fixture = json.loads(
        (EVIDENCE / "synthetic_positive_f0a0.json").read_text(encoding="utf-8")
    )
    raw = bytes.fromhex(fixture["machine_code_hex"])
    # bytes at offsets 3..6 must be 48 83 c7 00 (addq $0, %rdi in raw encoding)
    assert raw[3:7] == bytes([0x48, 0x83, 0xC7, 0x00])
    assert len(raw) == 23


@pytest.mark.parametrize(
    "line,expected_mnemonic",
    [
        ("   3:\t48 83 c7 00          \tadd    $0x0,%rdi", "add"),
        ("   3:\t48 83 ef 00          \tsub    $0x0,%rdi", "sub"),
        ("   3:\t48 83 c7 00          \tadd    $0x00,%rdi", "add"),
        ("   a:\t48 83 c0 00          \tadd    $0x0,%rax", "add"),
        ("   a:\t83 c0 00             \tadd    $0x0,%eax", "add"),
    ],
)
def test_lexical_scan_detects_zero_literals(line, expected_mnemonic):
    rows = scan_objdump_lines([line], "unit")
    assert len(rows) == 1
    assert rows[0]["mnemonic"] == expected_mnemonic


@pytest.mark.parametrize(
    "line",
    [
        "   3:\t48 83 c7 01          \tadd    $0x1,%rdi",  # nonzero immediate
        "   3:\t48 83 c7 ff          \tadd    $0xffffffff,%rdi",  # negative nonzero
        "   3:\t48 8d 3f             \tlea    (%rdi),%rdi",  # identity lea, not add/sub
        "   3:\t48 89 f8             \tmov    %rdi,%rax",  # copy
        "   3:\t48 09 c0             \tor     %rax,%rax",  # bitwise identity
        "   3:\t48 21 c0             \tand    %rax,%rax",
        "   3:\t48 31 db             \txor    %rbx,%rbx",
        "   3:\t48 03 3f             \tadd    (%rdi),%rdi",  # memory-source arithmetic, no literal
        "   3:\t48 01 c7             \tadd    %rax,%rdi",  # register-source add
        "garbage line",
        "",
        "0000000000000000 <.data>:",
    ],
)
def test_lexical_scan_negative_matrix(line):
    rows = scan_objdump_lines([line], "unit")
    assert rows == []


def test_lexical_scan_multiple_rows_independent_offsets():
    text = (
        "   3:\t48 83 c7 00          \tadd    $0x0,%rdi\n"
        "   7:\t48 89 37             \tmov    %rsi,(%rdi)\n"
        "   a:\t48 83 ef 00          \tsub    $0x0,%rdi\n"
    )
    rows = scan_objdump_lines(text.splitlines(), "unit")
    assert len(rows) == 2
    assert [row["instruction_offset"] for row in rows] == [3, 10]
    assert [row["mnemonic"] for row in rows] == ["add", "sub"]


def test_lexical_scan_source_label_propagates():
    rows = scan_objdump_lines(["   0:\t48 83 c7 00          \tadd    $0x0,%rdi"], "custom-label")
    assert rows[0]["source"] == "custom-label"


# ---------------------------------------------------------------------------
# CLI surface
# ---------------------------------------------------------------------------


def _run_cli(*args, stdin=None):
    return subprocess.run(
        [sys.executable, str(CLI), *args],
        capture_output=True,
        text=True,
        check=False,
        input=stdin,
        cwd=REPO_ROOT,
    )


def test_cli_scan_rerun_is_identical():
    result = _run_cli("scan")
    assert result.returncode == 0
    summary = json.loads(result.stdout)
    assert summary["outcome"] == "identical"
    assert summary["cohort_cases"] == 58
    assert summary["canonicalized_firing_cases"] == 0


def test_cli_scan_writes_to_fresh_output(tmp_path):
    output = tmp_path / "fresh" / "scan.json"
    result = _run_cli("scan", "--output", str(output))
    assert result.returncode == 0
    assert output.read_bytes() == ARTIFACT.read_bytes()


def test_cli_scan_refuses_differing_overwrite(tmp_path):
    output = tmp_path / "scan.json"
    output.write_text("different", encoding="utf-8")
    result = _run_cli("scan", "--output", str(output))
    assert result.returncode == 2
    assert "refusing to overwrite" in result.stderr
    assert output.read_text(encoding="utf-8") == "different"


def test_cli_scan_refuses_symlink_output(tmp_path):
    output = tmp_path / "scan.json"
    target = tmp_path / "target.json"
    target.write_text("x", encoding="utf-8")
    output.symlink_to(target)
    result = _run_cli("scan", "--output", str(output))
    assert result.returncode == 2
    assert "symlink" in result.stderr


def test_cli_validate_passes_committed():
    result = _run_cli("validate", str(ARTIFACT))
    assert result.returncode == 0
    assert "verified" in result.stdout


def test_cli_validate_fails_on_tampered_copy(tmp_path):
    copy_artifact = tmp_path / "scan.json"
    copy_artifact.write_text(
        ARTIFACT.read_text(encoding="utf-8").replace('"case_count": 58', '"case_count": 57', 1),
        encoding="utf-8",
    )
    result = _run_cli("validate", str(copy_artifact))
    assert result.returncode == 1
    assert "invalid" in result.stderr


def test_cli_validate_missing_artifact(tmp_path):
    result = _run_cli("validate", str(tmp_path / "absent.json"))
    assert result.returncode == 1


def test_cli_scan_objdump_stdin():
    text = FIXTURE_OBJDUMP.read_text(encoding="utf-8")
    result = _run_cli("scan-objdump", "--source-label", "cli-test", stdin=text)
    assert result.returncode == 0
    output = json.loads(result.stdout)
    assert output["zero_immediate_row_count"] == 1
    assert output["rows"][0]["source"] == "cli-test"


def test_cli_scan_objdump_empty_input():
    result = _run_cli("scan-objdump", stdin="")
    assert result.returncode == 0
    assert json.loads(result.stdout)["zero_immediate_row_count"] == 0


def test_cli_no_command_fails():
    result = _run_cli()
    assert result.returncode != 0


# ---------------------------------------------------------------------------
# Evidence immutability guard: committed measurement inputs unchanged
# ---------------------------------------------------------------------------


def test_pinned_input_digests_match_live_evidence_bytes():
    """The scan artifact's digest pins must match the actual committed bytes."""
    artifact = json.loads(ARTIFACT.read_text(encoding="utf-8"))
    import hashlib

    for name, pin in artifact["inputs"]["artifact_digests"].items():
        if name == "non_input_metadata":
            for filename, meta_pin in pin.items():
                data = (EVIDENCE / filename).read_bytes()
                assert len(data) == meta_pin["bytes"], filename
                assert hashlib.sha256(data).hexdigest() == meta_pin["sha256"], filename
            continue
        target = EVIDENCE / pin["path"]
        data = target.read_bytes()
        assert len(data) == pin["bytes"], name
        assert hashlib.sha256(data).hexdigest() == pin["sha256"], name
    for name, pin in artifact["inputs"]["predecessor_artifact_digests"].items():
        if name == "non_input_metadata":
            for filename, meta_pin in pin.items():
                data = (PREDECESSOR / filename).read_bytes()
                assert len(data) == meta_pin["bytes"], filename
                assert hashlib.sha256(data).hexdigest() == meta_pin["sha256"], filename
            continue
        target = PREDECESSOR / pin["path"]
        data = target.read_bytes()
        assert len(data) == pin["bytes"], name
        assert hashlib.sha256(data).hexdigest() == pin["sha256"], name


def test_aggregate_cohort_is_pure_over_per_case():
    docs, _, _ = _load_pinned_artifacts(EVIDENCE)
    population = derive_population(docs["machine_tv_bench"])
    per_case = scan_independent_semantics(docs["independent_semantics"], population, "test")
    cohort = aggregate_cohort(per_case)
    assert cohort["case_count"] == 58
    # sum sanity: store_count total equals direct + canonical rows in this cohort
    totals = cohort["totals"]
    assert totals["store_count"] == totals["direct_exact_ast_store_count"] + totals["f0a0_canonicalized_exact_right_zero_store_count"]


def test_measurement_doc_digest_pins_match_live_bytes():
    """The analysis doc's sha256+bytes pin table must match the committed artifacts."""
    import hashlib
    import re

    doc = (REPO_ROOT / "docs/analysis/2026-12-12-machine-tv-canonicalization-cohort-scan.md").read_text(encoding="utf-8")
    rows = re.findall(r"\| `([^`]+)` \| (\d+) \| `([0-9a-f]{64})` \|", doc)
    assert len(rows) >= 9, f"expected the full pin table, got {len(rows)} rows"
    for rel, size, digest in rows:
        target = REPO_ROOT / rel
        assert target.is_file(), rel
        data = target.read_bytes()
        assert len(data) == int(size), rel
        assert hashlib.sha256(data).hexdigest() == digest, rel


# ---------------------------------------------------------------------------
# Output containment regressions (closed evidence roots must stay untouched)
# ---------------------------------------------------------------------------


def _copy_roots(tmp_path):
    evidence = tmp_path / "evidence"
    predecessor = tmp_path / "predecessor"
    shutil.copytree(EVIDENCE, evidence)
    shutil.copytree(PREDECESSOR, predecessor)
    return evidence, predecessor


def _tree_listing(root):
    return sorted(str(p.relative_to(root)) for p in root.rglob("*"))


def _run_scan(evidence, predecessor, output):
    return subprocess.run(
        [
            sys.executable, str(CLI), "scan",
            "--evidence-dir", str(evidence),
            "--predecessor-dir", str(predecessor),
            "--output", str(output),
        ],
        capture_output=True, text=True, check=False,
    )


def test_output_inside_evidence_root_rejected(tmp_path):
    """Review blocking repro: output inside the evidence root must fail closed."""
    evidence, predecessor = _copy_roots(tmp_path)
    before = _tree_listing(evidence)
    result = _run_scan(evidence, predecessor, evidence / "injected-scan.json")
    assert result.returncode != 0
    assert "containment" in result.stderr or "containment" in result.stdout
    assert _tree_listing(evidence) == before


def test_output_inside_predecessor_root_rejected(tmp_path):
    evidence, predecessor = _copy_roots(tmp_path)
    before = _tree_listing(predecessor)
    result = _run_scan(evidence, predecessor, predecessor / "injected-scan.json")
    assert result.returncode != 0
    assert _tree_listing(predecessor) == before


def test_output_equal_to_evidence_root_rejected(tmp_path):
    evidence, predecessor = _copy_roots(tmp_path)
    result = _run_scan(evidence, predecessor, evidence)
    assert result.returncode != 0


def test_output_containing_evidence_root_rejected(tmp_path):
    evidence, predecessor = _copy_roots(tmp_path)
    result = _run_scan(evidence, predecessor, evidence.parent)
    assert result.returncode != 0


def test_output_symlink_component_rejected(tmp_path):
    evidence, predecessor = _copy_roots(tmp_path)
    alias = tmp_path / "alias"
    alias.symlink_to(tmp_path)
    result = _run_scan(evidence, predecessor, alias / "outside" / "scan.json")
    assert result.returncode != 0
    assert not (tmp_path / "outside").exists()


def test_output_through_symlinked_evidence_root_rejected(tmp_path):
    """Containment holds when the evidence root itself is reached via symlink."""
    evidence, predecessor = _copy_roots(tmp_path)
    link_root = tmp_path / "linked"
    link_root.mkdir()
    ev_link = link_root / "evidence"
    ev_link.symlink_to(evidence)
    before = _tree_listing(evidence)
    result = _run_scan(ev_link, predecessor, ev_link / "injected.json")
    assert result.returncode != 0
    assert _tree_listing(evidence) == before


def test_sibling_output_accepted(tmp_path):
    evidence, predecessor = _copy_roots(tmp_path)
    output = tmp_path / "scan-out" / "scan.json"
    result = _run_scan(evidence, predecessor, output)
    assert result.returncode == 0, result.stderr + result.stdout
    assert output.is_file()


def test_containment_problems_matrix(tmp_path):
    evidence, _predecessor = _copy_roots(tmp_path)
    inside = scan_mod.output_containment_problems(evidence / "x.json", [evidence])
    assert inside
    sibling = scan_mod.output_containment_problems(tmp_path / "outside" / "x.json", [evidence])
    assert not sibling


def test_committed_artifact_location_outside_roots():
    """The committed scan artifact must itself satisfy containment."""
    assert not scan_mod.output_containment_problems(
        REPO_ROOT / scan_mod.DEFAULT_OUTPUT, [scan_mod.DEFAULT_EVIDENCE_DIR, scan_mod.DEFAULT_PREDECESSOR_DIR]
    )


# ---------------------------------------------------------------------------
# Review-fix regressions: non-vacuous predecessor comparison, deep count
# recompilation, fragment exactness, symlink components, finite JSON numbers
# ---------------------------------------------------------------------------


def _build_with_mutated_predecessor(tmp_path, mutate):
    evidence = _copy_evidence(tmp_path)
    predecessor = _copy_evidence(tmp_path, src=PREDECESSOR, name="predecessor")
    _rewrite_json(predecessor, "f0_independent_semantics.json", mutate)
    _repin_manifest(predecessor)
    return evidence, predecessor


def test_predecessor_mismatch_count_mutation_detected(tmp_path):
    """Blocking repro: predecessor mismatch_count 0->1 must break the invariance."""
    def mutate(doc):
        case = doc["cases"][0]
        before = case["advisory"]["stdout_json"]["independent_semantics"]["mismatch_count"]
        case["advisory"]["stdout_json"]["independent_semantics"]["mismatch_count"] = before + 1

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    artifact = build_scan(evidence, predecessor)
    comparison = artifact["predecessor_invariance"]
    assert comparison["invariant_holds"] is False
    assert any("mismatch count differs" in problem for problem in comparison["problems"])


def test_predecessor_unmutated_invariance_holds(tmp_path):
    """Non-vacuity control: unmutated comparison still holds."""
    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, lambda doc: None)
    artifact = build_scan(evidence, predecessor)
    assert artifact["predecessor_invariance"]["invariant_holds"] is True
    assert artifact["predecessor_invariance"]["problems"] == []


def test_predecessor_mismatch_comparison_not_vacuous_when_key_missing(tmp_path):
    """A missing mismatch_count is malformed input: validation failure, never a vacuous comparison."""
    def mutate(doc):
        case = doc["cases"][0]
        del case["advisory"]["stdout_json"]["independent_semantics"]["mismatch_count"]

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="independent_semantics"):
        build_scan(evidence, predecessor)


def test_predecessor_duplicate_case_id_rejected(tmp_path):
    def mutate(doc):
        doc["cases"].append(copy.deepcopy(doc["cases"][0]))

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    artifact = build_scan(evidence, predecessor)
    comparison = artifact["predecessor_invariance"]
    assert comparison["invariant_holds"] is False
    assert any("duplicate case id" in problem for problem in comparison["problems"])


def test_predecessor_schema_violation_detected(tmp_path):
    def mutate(doc):
        doc["schema_version"] = "mumei.machine-tv-f0-independent-semantics/v0"

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="schema_version"):
        build_scan(evidence, predecessor)


def test_predecessor_extra_top_key_detected(tmp_path):
    def mutate(doc):
        doc["invented_key"] = 1

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="top-level keys"):
        build_scan(evidence, predecessor)


def _build_with_mutated_pa(tmp_path, mutate):
    evidence = _copy_evidence(tmp_path)

    def apply(doc):
        for case in doc["cases"]:
            if case["advisory"]["stdout_json"]["production_admission"]["counts"]["store_count"] > 0:
                for mode in ("advisory", "required"):
                    mutate(case[mode]["stdout_json"]["production_admission"])
                return

    _rewrite_json(evidence, "f0a0_independent_semantics.json", apply)
    _repin_manifest(evidence)
    return evidence


@pytest.mark.parametrize(
    "count_key",
    [
        "path_occurrence_count",
        "distinct_static_store_site_count",
        "zero_right_rewrite_count",
        "bvadd_zero_right_rewrite_count",
        "bvsub_zero_right_rewrite_count",
    ],
)
def test_inflated_count_detected(tmp_path, count_key):
    """Blocking repro: inflating any recomputable count must fail closed."""
    def mutate(pa):
        pa["counts"][count_key] += 1

    evidence = _build_with_mutated_pa(tmp_path, mutate)
    with pytest.raises(ScanError, match="recount disagrees"):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize("fragment", ["different_fragment", None, {}, "semantic_exact_right_zero_qword_add_sub_v2"])
def test_canonicalization_fragment_exact_pin(tmp_path, fragment):
    def mutate(pa):
        pa["canonicalization_fragment"] = fragment

    evidence = _build_with_mutated_pa(tmp_path, mutate)
    with pytest.raises(ScanError, match="canonicalization_fragment"):
        build_scan(evidence, PREDECESSOR)


def test_canonicalization_fragment_unmutated_accepted():
    scan_independent_semantics(
        scan_mod.strict_json_loads((EVIDENCE / "f0a0_independent_semantics.json").read_bytes(), "x"),
        derive_population(scan_mod.strict_json_loads((EVIDENCE / "machine_tv_bench.json").read_bytes(), "x")),
        "x",
    )


@pytest.mark.parametrize(
    "row_mutation,match",
    [
        (lambda row: row.update(extra_key=1), "exact keys"),
        (lambda row: row.update(recognition="invented_recognition"), "unknown recognition"),
        (lambda row: row.update(rewrite_operations=["invented_op"]), "rewrite_operations"),
        (lambda row: row.update(path_occurrences=-1), "non-negative"),
        (lambda row: row.update(instruction_offset="7"), "must be an integer"),
        (lambda row: row.update(function=None), "must be strings"),
    ],
)
def test_store_row_shape_enforced(tmp_path, row_mutation, match):
    def mutate(pa):
        if pa["stores"]:
            row_mutation(pa["stores"][0])

    evidence = _build_with_mutated_pa(tmp_path, mutate)
    with pytest.raises(ScanError, match=match):
        build_scan(evidence, PREDECESSOR)


def test_intermediate_directory_symlink_rejected(tmp_path):
    """Blocking repro: a symlinked intermediate directory component must fail closed."""
    evidence = _copy_evidence(tmp_path)
    outside = tmp_path / "outside"
    outside.mkdir()
    original = (evidence / "machine_tv_bench.json").read_bytes()
    (outside / "bench_copy.json").write_bytes(original)
    sub = evidence / "sub"
    sub.symlink_to(outside)

    def mutate(manifest):
        entry = manifest["artifacts"]["machine_tv_bench"]
        entry["path"] = "sub/bench_copy.json"

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="symlink component"):
        scan_mod._load_pinned_artifacts(evidence)


def test_intermediate_real_directory_accepted(tmp_path):
    """Non-vacuity: the same repin through a real directory passes digest verification."""
    evidence = _copy_evidence(tmp_path)
    sub = evidence / "sub"
    sub.mkdir()
    (sub / "bench_copy.json").write_bytes((evidence / "machine_tv_bench.json").read_bytes())
    (evidence / "machine_tv_bench.json").unlink()

    def mutate(manifest):
        manifest["artifacts"]["machine_tv_bench"]["path"] = "sub/bench_copy.json"

    _rewrite_json(evidence, "manifest.json", mutate)
    _repin_manifest(evidence)
    docs, _pins, _manifest = scan_mod._load_pinned_artifacts(evidence)
    assert "machine_tv_bench" in docs


@pytest.mark.parametrize("literal", ["1e999", "-1e999", "1e309"])
def test_json_number_overflow_rejected(literal):
    with pytest.raises(ScanError, match="non-finite"):
        strict_json_loads(('{"x": ' + literal + '}').encode(), "t")


def test_json_finite_floats_accepted():
    doc = strict_json_loads(b'{"x": 1e10, "y": 0.5, "z": -2.25}', "t")
    assert doc == {"x": 1e10, "y": 0.5, "z": -2.25}


# ---------------------------------------------------------------------------
# Delta-review regressions: recognition/rewrite semantic relation, input
# artifact schema exact pins on every path
# ---------------------------------------------------------------------------


def test_direct_row_with_rewrite_operations_rejected(tmp_path):
    """Blocking repro: direct_exact_ast rows never carry rewrite operations."""
    def mutate(pa):
        if pa["stores"]:
            row = pa["stores"][0]
            assert row["recognition"] == "direct_exact_ast"
            row["rewrite_operations"] = ["bvadd"]
            pa["counts"]["bvadd_zero_right_rewrite_count"] += 1
            pa["counts"]["zero_right_rewrite_count"] += 1

    evidence = _build_with_mutated_pa(tmp_path, mutate)
    with pytest.raises(ScanError, match="direct_exact_ast rows never carry rewrite operations"):
        build_scan(evidence, PREDECESSOR)


def test_canonical_row_with_empty_rewrite_operations_rejected(tmp_path):
    """Blocking repro: canonicalized rows must carry at least one rewrite operation."""
    def mutate(pa):
        if pa["stores"]:
            row = pa["stores"][0]
            row["recognition"] = "f0a0_canonicalized_exact_right_zero"
            row["rewrite_operations"] = []
            pa["counts"]["direct_exact_ast_store_count"] -= 1
            pa["counts"]["f0a0_canonicalized_exact_right_zero_store_count"] += 1

    evidence = _build_with_mutated_pa(tmp_path, mutate)
    with pytest.raises(ScanError, match="at least one rewrite operation"):
        build_scan(evidence, PREDECESSOR)


def test_zero_path_occurrences_rejected(tmp_path):
    """Blocking repro: path_occurrences=0 is not a completed-path admission."""
    def mutate(pa):
        if pa["stores"]:
            row = pa["stores"][0]
            pa["counts"]["path_occurrence_count"] -= row["path_occurrences"]
            row["path_occurrences"] = 0

    evidence = _build_with_mutated_pa(tmp_path, mutate)
    with pytest.raises(ScanError, match="at least 1"):
        build_scan(evidence, PREDECESSOR)


def test_positive_control_canonical_row_accepted(tmp_path):
    """Non-vacuity control: a well-formed canonical row (non-empty rewrites) passes."""
    evidence = _copy_evidence(tmp_path)

    def apply(doc):
        for case in doc["cases"]:
            pa_a = case["advisory"]["stdout_json"]["production_admission"]
            if pa_a["counts"]["store_count"] > 0:
                for mode in ("advisory", "required"):
                    pa = case[mode]["stdout_json"]["production_admission"]
                    row = dict(pa["stores"][0])
                    row["recognition"] = "f0a0_canonicalized_exact_right_zero"
                    row["rewrite_operations"] = ["bvadd"]
                    row["path_occurrences"] = 2
                    pa["stores"] = [row]
                    pa["counts"]["direct_exact_ast_store_count"] = 0
                    pa["counts"]["f0a0_canonicalized_exact_right_zero_store_count"] = 1
                    pa["counts"]["store_count"] = 1
                    pa["counts"]["distinct_static_store_site_count"] = 1
                    pa["counts"]["path_occurrence_count"] = 2
                    pa["counts"]["zero_right_rewrite_count"] = 1
                    pa["counts"]["bvadd_zero_right_rewrite_count"] = 1
                    pa["counts"]["bvsub_zero_right_rewrite_count"] = 0
                return

    _rewrite_json(evidence, "f0a0_independent_semantics.json", apply)
    _repin_manifest(evidence)
    artifact = build_scan(evidence, PREDECESSOR)
    assert artifact["cohort"]["canonicalized_firing_case_count"] == 1


def test_bench_wrong_schema_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        doc["schema_version"] = "mumei-demo.machine-tv-bench/v0"

    _rewrite_json(evidence, "machine_tv_bench.json", mutate)

    def sync_isem(isem):
        isem["machine_tv_bench_sha256"] = scan_mod.sha256_hex((evidence / "machine_tv_bench.json").read_bytes())

    _rewrite_json(evidence, "f0a0_independent_semantics.json", sync_isem)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="machine_tv_bench.json: unexpected schema_version"):
        build_scan(evidence, PREDECESSOR)


def test_independent_semantics_wrong_schema_rejected_with_predecessor(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        doc["schema_version"] = "mumei.machine-tv-f0-independent-semantics/v0"

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="unexpected schema_version"):
        build_scan(evidence, PREDECESSOR)


def test_independent_semantics_wrong_schema_rejected_without_predecessor(tmp_path):
    """The schema pin must hold on the --no-predecessor path too."""
    evidence = _copy_evidence(tmp_path)

    def mutate(doc):
        doc["schema_version"] = "mumei.machine-tv-f0-independent-semantics/v0"

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="unexpected schema_version"):
        build_scan(evidence, None)


def test_no_predecessor_path_scans_clean(tmp_path):
    evidence = _copy_evidence(tmp_path)
    artifact = build_scan(evidence, None)
    assert "predecessor_invariance" not in artifact
    assert artifact["cohort"]["case_count"] == 58


def test_current_manifest_wrong_schema_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(manifest):
        manifest["schema_version"] = "mumei.machine-tv-f0-measurement-manifest/v1"

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="manifest.json: unexpected schema_version"):
        build_scan(evidence, PREDECESSOR)


def test_predecessor_manifest_wrong_schema_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)
    predecessor = _copy_evidence(tmp_path, src=PREDECESSOR, name="predecessor")

    def mutate(manifest):
        manifest["schema_version"] = "mumei.machine-tv-f0a0-measurement-manifest/v1"

    _rewrite_json(predecessor, "manifest.json", mutate)
    with pytest.raises(ScanError, match="manifest.json: unexpected schema_version"):
        build_scan(evidence, predecessor)


def test_schema_pins_match_pinned_artifacts():
    """The exact schema constants must match the committed pinned artifacts."""
    assert scan_mod.BENCH_SCHEMA == "mumei-demo.machine-tv-bench/v1"
    assert scan_mod.F0A0_MANIFEST_SCHEMA == "mumei.machine-tv-f0a0-measurement-manifest/v1"
    assert scan_mod.F0_MANIFEST_SCHEMA == "mumei.machine-tv-f0-measurement-manifest/v1"
    assert scan_mod.F0_INDEPENDENT_SEMANTICS_SCHEMA == "mumei.machine-tv-f0-independent-semantics/v1"


# ---------------------------------------------------------------------------
# Delta-review 2 regressions: full production_admission mode equality,
# evidence-internal digest cross-links, measured_implementation shape
# ---------------------------------------------------------------------------


def test_advisory_only_row_mutation_rejected(tmp_path):
    """Blocking repro: mutating advisory stores[0].instruction with counts unchanged
    must break full production_admission equality even though counts still agree."""
    evidence = _copy_evidence(tmp_path)

    def apply(doc):
        for case in doc["cases"]:
            pa = case["advisory"]["stdout_json"]["production_admission"]
            if pa["counts"]["store_count"] > 0:
                pa["stores"][0]["instruction"] = "movq %rax, (%rdi)"
                return

    _rewrite_json(evidence, "f0a0_independent_semantics.json", apply)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="production_admission objects diverge"):
        build_scan(evidence, PREDECESSOR)


def test_full_mode_equality_holds_on_committed_evidence():
    """Positive equality control: all 58 committed cases satisfy full-object equality."""
    docs, _, _ = scan_mod._load_pinned_artifacts(EVIDENCE)
    bench = docs["machine_tv_bench"]
    population = derive_population(bench)
    per_case = scan_independent_semantics(docs["independent_semantics"], population, "independent_semantics")
    assert len(per_case) == 58
    assert all(entry["modes_agree"] for entry in per_case.values())


def test_bench_digest_crosslink_mismatch_rejected(tmp_path):
    """Blocking repro: isem.machine_tv_bench_sha256 must match the pinned bench bytes."""
    evidence = _copy_evidence(tmp_path)

    def mutate(isem):
        isem["machine_tv_bench_sha256"] = "0" * 64

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="machine_tv_bench_sha256 does not match"):
        build_scan(evidence, PREDECESSOR)


def test_binary_digest_crosslink_mismatch_rejected(tmp_path):
    """Blocking repro: isem.mumei_binary_sha256 must match measured_implementation."""
    evidence = _copy_evidence(tmp_path)

    def mutate(isem):
        isem["mumei_binary_sha256"] = "0" * 64

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    with pytest.raises(ScanError, match="mumei_binary_sha256 does not match"):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize("mutation", ["delete", "null", "empty"])
def test_measured_implementation_shape_enforced(tmp_path, mutation):
    """Blocking repro: deleting/nulling/emptying measured_implementation must fail closed."""
    evidence = _copy_evidence(tmp_path)

    def mutate(manifest):
        if mutation == "delete":
            del manifest["measured_implementation"]
        elif mutation == "null":
            manifest["measured_implementation"] = None
        else:
            manifest["measured_implementation"] = {}

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="measured_implementation"):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize(
    "field,value",
    [
        ("binary_sha256", "z" * 64),
        ("commit", "xyz"),
        ("dirty", True),
    ],
)
def test_measured_implementation_field_validation(tmp_path, field, value):
    evidence = _copy_evidence(tmp_path)

    def mutate(manifest):
        manifest["measured_implementation"][field] = value

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="measured_implementation"):
        build_scan(evidence, PREDECESSOR)


def test_measured_implementation_extra_key_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(manifest):
        manifest["measured_implementation"]["extra"] = 1

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="measured_implementation"):
        build_scan(evidence, PREDECESSOR)


def test_crosslinks_pass_on_no_predecessor_path(tmp_path):
    evidence = _copy_evidence(tmp_path)
    artifact = build_scan(evidence, None)
    assert artifact["cohort"]["case_count"] == 58


def test_predecessor_bench_crosslink_enforced(tmp_path):
    """The bench digest binding applies to the predecessor evidence set too."""
    evidence = _copy_evidence(tmp_path)
    predecessor = _copy_evidence(tmp_path, src=PREDECESSOR, name="predecessor")

    def mutate(isem):
        isem["machine_tv_bench_sha256"] = "0" * 64

    _rewrite_json(predecessor, "f0_independent_semantics.json", mutate)
    _repin_manifest(predecessor)
    with pytest.raises(ScanError, match="machine_tv_bench_sha256 does not match"):
        build_scan(evidence, predecessor)


# ---------------------------------------------------------------------------
# c91a blocking regressions: closed-shape validation of summary/mode entries,
# no-predecessor top-level shape, production_admission exact keyset
# ---------------------------------------------------------------------------


def _mutate_current_isem(tmp_path, mutate, name="evidence", use_predecessor=True):
    evidence = _copy_evidence(tmp_path, name=name)
    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate)
    _repin_manifest(evidence)
    return evidence, PREDECESSOR if use_predecessor else None


@pytest.mark.parametrize("summary_mutation", ["empty", "modes-empty", "none-summary", "none-modes"])
def test_vacuous_or_crashing_summary_rejected_scan_path(tmp_path, summary_mutation):
    def mutate(doc):
        if summary_mutation == "empty":
            doc["summary"] = {}
        elif summary_mutation == "modes-empty":
            doc["summary"] = {"advisory": {}, "required": {}}
        elif summary_mutation == "none-summary":
            doc["summary"] = None
        else:
            doc["summary"] = {"advisory": None, "required": None}

    evidence, _predecessor = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="summary"):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize("summary_mutation", ["empty", "modes-empty", "none-summary", "none-modes"])
def test_vacuous_or_crashing_summary_rejected_predecessor_path(tmp_path, summary_mutation):
    """The same malformed shapes in the predecessor doc must yield problems,
    never invariant_holds=True and never an AttributeError crash."""
    def mutate(doc):
        if summary_mutation == "empty":
            doc["summary"] = {}
        elif summary_mutation == "modes-empty":
            doc["summary"] = {"advisory": {}, "required": {}}
        elif summary_mutation == "none-summary":
            doc["summary"] = None
        else:
            doc["summary"] = {"advisory": None, "required": None}

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="summary"):
        build_scan(evidence, predecessor)


def test_committed_summaries_pass_positive_control():
    """Positive control: both pinned artifacts satisfy the closed summary shape."""
    cur_docs, _, _ = scan_mod._load_pinned_artifacts(EVIDENCE)
    pre_docs, _, _ = scan_mod._load_pinned_artifacts(PREDECESSOR)
    scan_mod.validate_summary_shape(cur_docs["independent_semantics"]["summary"], "cur")
    scan_mod.validate_summary_shape(pre_docs["independent_semantics"]["summary"], "pre")


@pytest.mark.parametrize(
    "field,value",
    [
        ("exit", "0"),
        ("seconds", "fast"),
        ("stderr", None),
        ("exit", True),
        ("seconds", -1.0),
        ("stdout_json", None),
    ],
)
def test_mode_entry_type_mutations_rejected_scan_path(tmp_path, field, value):
    """Blocking repro: exit/seconds/stderr/stdout_json type confusion must fail closed."""
    def mutate(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                case[mode][field] = value

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="exit|seconds|stderr|stdout_json"):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize(
    "field,value",
    [
        ("exit", "0"),
        ("seconds", "fast"),
        ("stderr", None),
    ],
)
def test_mode_entry_type_mutations_rejected_predecessor_path(tmp_path, field, value):
    def mutate(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                case[mode][field] = value

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="exit|seconds|stderr"):
        build_scan(evidence, predecessor)


@pytest.mark.parametrize(
    "mutate",
    [
        pytest.param(lambda doc: doc.pop("recorded_at"), id="recorded_at-removed"),
        pytest.param(lambda doc: doc.update(unknown_key=1), id="unknown-key-added"),
    ],
)
def test_no_predecessor_top_level_shape_enforced(tmp_path, mutate):
    """Blocking 3 repro: --no-predecessor must apply the same closed-shape validation."""
    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="top-level keys"):
        build_scan(evidence, None)


@pytest.mark.parametrize(
    "mutate",
    [
        pytest.param(lambda case: case["advisory"].update(unknown=1), id="mode-unknown-key"),
        pytest.param(lambda case: case["advisory"].pop("exit"), id="mode-exit-removed"),
    ],
)
def test_no_predecessor_mode_entry_shape_enforced(tmp_path, mutate):
    def apply(doc):
        for case in doc["cases"]:
            mutate(case)

    evidence, _ = _mutate_current_isem(tmp_path, apply)
    with pytest.raises(ScanError, match="mode entry|exact keys"):
        build_scan(evidence, None)


def test_production_admission_unknown_top_key_rejected(tmp_path):
    """Blocking 4 repro: adding the same unknown key to both modes must fail closed."""
    def mutate(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                case[mode]["stdout_json"]["production_admission"]["injected"] = {"anything": 1}

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="production_admission must have exact keys"):
        build_scan(evidence, PREDECESSOR)


def test_production_admission_missing_top_key_rejected(tmp_path):
    def mutate(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                del case[mode]["stdout_json"]["production_admission"]["fallback_provenance"]

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="production_admission must have exact keys"):
        build_scan(evidence, PREDECESSOR)


def test_production_admission_exact_keyset_positive_control():
    """Positive control: all 58 committed cases carry exactly the real key set."""
    docs, _, _ = scan_mod._load_pinned_artifacts(EVIDENCE)
    for case in docs["independent_semantics"]["cases"]:
        for mode in ("advisory", "required"):
            pa = case[mode]["stdout_json"]["production_admission"]
            assert set(pa) == scan_mod.PRODUCTION_ADMISSION_TOP_KEYS


@pytest.mark.parametrize(
    "field,value",
    [
        ("cases_passing", "58"),
        ("cases_passing", -1),
        ("cases_passing", True),
        ("mismatches", 1.5),
    ],
)
def test_summary_int_field_type_enforced(tmp_path, field, value):
    def mutate(doc):
        doc["summary"]["advisory"][field] = value

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="non-negative integer"):
        build_scan(evidence, PREDECESSOR)


def test_summary_family_counts_shape_enforced(tmp_path):
    def mutate(doc):
        doc["summary"]["advisory"]["family_counts"] = {}

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="family_counts"):
        build_scan(evidence, PREDECESSOR)


def test_summary_function_roles_shape_enforced(tmp_path):
    def mutate(doc):
        first_role = next(iter(doc["summary"]["advisory"]["function_roles"]))
        doc["summary"]["advisory"]["function_roles"][first_role] = {"checked": 1}

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="function_roles"):
        build_scan(evidence, PREDECESSOR)


def test_summary_reason_key_agreement_enforced(tmp_path):
    def mutate(doc):
        doc["summary"]["advisory"]["unchecked_reason_case_counts"]["invented_reason"] = 3

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="reason keys must agree"):
        build_scan(evidence, PREDECESSOR)


# ---------------------------------------------------------------------------
# Blocking 5-8 regressions: evidence dir closure, manifest keysets,
# case/top-level shape, embedded independent_semantics closed validation
# ---------------------------------------------------------------------------


def test_unpinned_extra_file_rejected(tmp_path):
    """Blocking 5 repro: evil-unpinned.json added to the evidence copy must fail closed."""
    evidence = _copy_evidence(tmp_path)
    (evidence / "evil-unpinned.json").write_text("{}")
    with pytest.raises(ScanError, match="unpinned artifact"):
        build_scan(evidence, PREDECESSOR)


def test_unpinned_extra_in_subdirectory_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)
    sub = evidence / "sub"
    sub.mkdir()
    (sub / "evil.json").write_text("{}")
    with pytest.raises(ScanError, match="unpinned artifact"):
        scan_mod._load_pinned_artifacts(evidence)


def test_unpinned_empty_directory_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)
    (evidence / "empty-dir").mkdir()
    with pytest.raises(ScanError, match="unpinned empty directory"):
        scan_mod._load_pinned_artifacts(evidence)


def test_allowlisted_metadata_accepted_positive_control():
    """Positive control: the committed evidence sets carry only allowlisted metadata."""
    for directory in (EVIDENCE, PREDECESSOR):
        _docs, pins, _ = scan_mod._load_pinned_artifacts(directory)
        extras = pins["non_input_metadata"]
        assert set(extras) <= set(scan_mod.NON_INPUT_METADATA_PINS)
        assert ".gitattributes" in extras


def test_metadata_rename_rejected(tmp_path):
    """A renamed metadata file is no longer allowlisted metadata."""
    evidence = _copy_evidence(tmp_path)
    (evidence / "evil-notes.md").write_text("notes")
    with pytest.raises(ScanError, match="unpinned artifact"):
        scan_mod._load_pinned_artifacts(evidence)


@pytest.mark.parametrize("key", ["unexpected", "extra_field"])
def test_manifest_unknown_top_key_rejected(tmp_path, key):
    """Blocking 6 repro: unknown manifest top-level keys must fail closed."""
    evidence = _copy_evidence(tmp_path)

    def mutate(manifest):
        manifest[key] = "anything"

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="top-level keys"):
        build_scan(evidence, PREDECESSOR)


def test_manifest_missing_measured_implementation_key_rejected(tmp_path):
    evidence = _copy_evidence(tmp_path)

    def mutate(manifest):
        del manifest["measured_implementation"]

    _rewrite_json(evidence, "manifest.json", mutate)
    with pytest.raises(ScanError, match="top-level keys|measured_implementation"):
        build_scan(evidence, PREDECESSOR)


def test_predecessor_manifest_commit_type_enforced(tmp_path):
    evidence = _copy_evidence(tmp_path)
    predecessor = _copy_evidence(tmp_path, src=PREDECESSOR, name="predecessor")

    def mutate(manifest):
        manifest["measured_implementation_commit"] = "not-a-commit"

    _rewrite_json(predecessor, "manifest.json", mutate)
    with pytest.raises(ScanError, match="measured_implementation_commit"):
        build_scan(evidence, predecessor)


@pytest.mark.parametrize(
    "mutate,pattern",
    [
        pytest.param(lambda case: case.update(unknown=1), "exact keys", id="case-unknown-key"),
        pytest.param(lambda case: case.pop("atom"), "exact keys", id="case-missing-atom"),
        pytest.param(lambda case: case.update(atom=7), "non-empty string", id="case-atom-type"),
        pytest.param(lambda case: case.update(build_id=None), "non-empty string", id="case-build-id-null"),
    ],
)
def test_case_shape_mutations_rejected(tmp_path, mutate, pattern):
    """Blocking 7 repro: case exact keyset/scalar types."""
    def apply(doc):
        for case in doc["cases"]:
            mutate(case)

    evidence, _ = _mutate_current_isem(tmp_path, apply)
    with pytest.raises(ScanError, match=pattern):
        build_scan(evidence, None)


@pytest.mark.parametrize(
    "mutate,pattern",
    [
        pytest.param(lambda doc: doc.update(accepted_cases="58"), "non-negative integer", id="accepted-str"),
        pytest.param(lambda doc: doc.update(accepted_cases=57), "does not match the case count", id="accepted-mismatch"),
        pytest.param(lambda doc: doc.update(recorded_at=None), "recorded_at", id="recorded-at-null"),
        pytest.param(lambda doc: doc.update(seconds="fast"), "seconds", id="seconds-str"),
        pytest.param(lambda doc: doc.update(seconds=-1.0), "seconds", id="seconds-negative"),
    ],
)
def test_top_level_scalar_mutations_rejected(tmp_path, mutate, pattern):
    """Blocking 7 repro: top-level scalar shape, no-predecessor path included."""
    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match=pattern):
        build_scan(evidence, None)


def test_top_level_scalars_positive_control():
    for directory, logical in ((EVIDENCE, "f0a0_independent_semantics.json"), (PREDECESSOR, "f0_independent_semantics.json")):
        docs, _, _ = scan_mod._load_pinned_artifacts(directory)
        scan_mod.validate_isem_top_level_scalars(docs["independent_semantics"], "control")
        isem = docs["independent_semantics"]
        assert isem["accepted_cases"] == len(isem["cases"]) == 58


@pytest.mark.parametrize(
    "mutate,pattern",
    [
        pytest.param(lambda sj: sj.update(unknown=1), "keysets", id="stdout-unknown-key"),
        pytest.param(lambda sj: sj.pop("checks_performed"), "keysets", id="stdout-missing-key"),
        pytest.param(lambda sj: sj.update(schema_version="wrong/v1"), "machine-code-tv", id="stdout-schema"),
    ],
)
def test_stdout_json_shape_mutations_rejected(tmp_path, mutate, pattern):
    """Blocking 8 repro: stdout_json exact keyset and schema label."""
    def apply(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                mutate(case[mode]["stdout_json"])

    evidence, _ = _mutate_current_isem(tmp_path, apply)
    with pytest.raises(ScanError, match=pattern):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize(
    "mutate,pattern",
    [
        pytest.param(lambda ise: ise.update(unknown=1), "exact keys", id="isem-unknown-key"),
        pytest.param(lambda ise: ise.pop("mode"), "exact keys", id="isem-missing-mode"),
        pytest.param(lambda ise: ise.update(mismatch_count=-1), "non-negative integer", id="mismatch-negative"),
        pytest.param(lambda ise: ise.update(mismatch_count="0"), "non-negative integer", id="mismatch-str"),
        pytest.param(lambda ise: ise.update(functions=[]), "functions must be an object", id="functions-list"),
        pytest.param(lambda ise: ise.update(unchecked_reasons="none"), "unchecked_reasons", id="reasons-str"),
        pytest.param(lambda ise: ise.update(status=None), "status", id="status-null"),
    ],
)
def test_embedded_semantics_mutations_rejected(tmp_path, mutate, pattern):
    """Blocking 8 repro: embedded independent_semantics closed validation."""
    def apply(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                mutate(case[mode]["stdout_json"]["independent_semantics"])

    evidence, _ = _mutate_current_isem(tmp_path, apply)
    with pytest.raises(ScanError, match=pattern):
        build_scan(evidence, PREDECESSOR)


def test_embedded_semantics_positive_control():
    docs, _, _ = scan_mod._load_pinned_artifacts(EVIDENCE)
    for case in docs["independent_semantics"]["cases"]:
        for mode in ("advisory", "required"):
            scan_mod.validate_stdout_json_shape(case[mode]["stdout_json"], "control")
    pre_docs, _, _ = scan_mod._load_pinned_artifacts(PREDECESSOR)
    for case in pre_docs["independent_semantics"]["cases"]:
        for mode in ("advisory", "required"):
            scan_mod.validate_stdout_json_shape(case[mode]["stdout_json"], "control")


def test_predecessor_case_shape_enforced(tmp_path):
    """Case shape validation applies on the predecessor comparison path too."""
    def mutate(doc):
        for case in doc["cases"]:
            case["atom"] = None

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="atom"):
        build_scan(evidence, predecessor)


# ---------------------------------------------------------------------------
# Blocking A/B regressions: evidence root ancestor symlinks, cohort binding
# ---------------------------------------------------------------------------


def test_evidence_root_ancestor_symlink_rejected(tmp_path):
    """Blocking A repro: linkroot/parent -> tmp must not expose the evidence tree."""
    _copy_evidence(tmp_path, name="real-evidence")
    linkroot = tmp_path / "linkroot"
    linkroot.symlink_to(tmp_path)
    escaped = linkroot / "real-evidence"
    with pytest.raises(ScanError, match="symlink"):
        scan_mod._load_pinned_artifacts(escaped)


def test_evidence_root_ancestor_symlink_build_scan_rejected(tmp_path):
    _copy_evidence(tmp_path, name="real-evidence")
    linkroot = tmp_path / "linkroot"
    linkroot.symlink_to(tmp_path)
    with pytest.raises(ScanError, match="symlink"):
        build_scan(linkroot / "real-evidence", PREDECESSOR)


def test_evidence_root_real_ancestors_positive_control(tmp_path):
    """Positive control: real ancestor components pass the containment check."""
    evidence = _copy_evidence(tmp_path)
    docs, __pins, _ = scan_mod._load_pinned_artifacts(evidence)
    assert "machine_tv_bench" in docs


def test_cohort_binding_atom_mutation_detected(tmp_path):
    """Blocking B repro: case atom mutation with repin must fail closed."""
    def mutate(doc):
        for case in doc["cases"]:
            case["atom"] = "wrong_atom"

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="atom does not match"):
        build_scan(evidence, PREDECESSOR)


def test_cohort_binding_build_id_mutation_detected(tmp_path):
    def mutate(doc):
        for case in doc["cases"]:
            case["build_id"] = "0" * 64

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="build_id does not match"):
        build_scan(evidence, PREDECESSOR)


def test_cohort_binding_manifest_sha_mutation_detected(tmp_path):
    def mutate(doc):
        for case in doc["cases"]:
            case["manifest_sha256"] = "0" * 64

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="manifest_sha256"):
        build_scan(evidence, PREDECESSOR)


def test_cohort_binding_stdout_build_id_mutation_detected(tmp_path):
    def mutate(doc):
        for case in doc["cases"]:
            for mode in ("advisory", "required"):
                case[mode]["stdout_json"]["build_id"] = "0" * 64

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="stdout_json build_id"):
        build_scan(evidence, PREDECESSOR)


def test_cohort_binding_applies_on_no_predecessor_path(tmp_path):
    def mutate(doc):
        for case in doc["cases"]:
            case["atom"] = "wrong_atom"

    evidence, _ = _mutate_current_isem(tmp_path, mutate)
    with pytest.raises(ScanError, match="atom does not match"):
        build_scan(evidence, None)


def test_cohort_binding_predecessor_enforced(tmp_path):
    def mutate(doc):
        for case in doc["cases"]:
            case["atom"] = "wrong_atom"

    evidence, predecessor = _build_with_mutated_predecessor(tmp_path, mutate)
    with pytest.raises(ScanError, match="atom does not match"):
        build_scan(evidence, predecessor)


def test_cohort_binding_positive_control():
    """Positive control: both pinned evidence sets satisfy the cohort binding."""
    for directory in (EVIDENCE, PREDECESSOR):
        docs, _, _ = scan_mod._load_pinned_artifacts(directory)
        scan_mod.validate_cohort_binding(
            docs["machine_tv_bench"], docs["independent_semantics"], "control"
        )


def _mutate_bench_and_isem_build_ids(tmp_path, new_value):
    """Rewrite every build identity to `new_value` in bench, isem cases and
    stdout, then repin the manifest — the uniform-nonhex acceptance repro."""
    evidence = _copy_evidence(tmp_path)

    def mutate_bench(doc):
        for case in doc["cases"]:
            native = case.get("fixed", {}).get("native")
            if isinstance(native, dict) and native.get("outcome") == "accepted":
                native["build_id"] = new_value

    bench_path = evidence / "machine_tv_bench.json"
    _rewrite_json(evidence, "machine_tv_bench.json", mutate_bench)
    mutated_bench_sha = hashlib.sha256(bench_path.read_bytes()).hexdigest()

    def mutate_isem(doc):
        doc["machine_tv_bench_sha256"] = mutated_bench_sha
        for case in doc["cases"]:
            case["build_id"] = new_value
            case["manifest_sha256"] = new_value
            for mode in ("advisory", "required"):
                case[mode]["stdout_json"]["build_id"] = new_value

    _rewrite_json(evidence, "f0a0_independent_semantics.json", mutate_isem)
    _repin_manifest(evidence)
    return evidence


def test_cohort_binding_nonhex_build_identity_rejected(tmp_path):
    """Uniform 'nothex' binding must not satisfy the cohort: hex64 format is required."""
    evidence = _mutate_bench_and_isem_build_ids(tmp_path, "nothex")
    with pytest.raises(ScanError, match="hex64"):
        build_scan(evidence, PREDECESSOR)


def test_cohort_binding_uppercase_hex_rejected(tmp_path):
    evidence = _mutate_bench_and_isem_build_ids(tmp_path, "A" * 64)
    with pytest.raises(ScanError, match="hex64"):
        build_scan(evidence, PREDECESSOR)


# ---------------------------------------------------------------------------
# Synthetic positive fixture closed-shape regressions
# ---------------------------------------------------------------------------


def _mutate_synthetic_fixture(tmp_path, mutate):
    evidence = _copy_evidence(tmp_path)
    _rewrite_json(evidence, "synthetic_positive_f0a0.json", mutate)
    _repin_manifest(evidence)
    return evidence


def test_synthetic_fixture_positive_control_validates():
    docs, _, _ = scan_mod._load_pinned_artifacts(EVIDENCE)
    result = scan_mod.scan_synthetic_positive_fixture(docs["synthetic_positive"])
    assert result["fires_canonicalization"] is True


@pytest.mark.parametrize(
    "mutation",
    ["empty-machine-hex", "wrong-outcome", "unknown-top-key", "source-atom-missing", "admission-row-malformed"],
)
def test_synthetic_fixture_shape_mutations_rejected(tmp_path, mutation):
    def mutate(doc):
        if mutation == "empty-machine-hex":
            doc["machine_code_hex"] = ""
        elif mutation == "wrong-outcome":
            doc["expected_outcome"] = "wrong"
        elif mutation == "unknown-top-key":
            doc["unexpected_key"] = True
        elif mutation == "source-atom-missing":
            doc["source"] = "fn main() {}"
        elif mutation == "admission-row-malformed":
            doc["expected_admissions"] = [{"recognition": "f0a0_canonicalized_exact_right_zero"}]

    evidence = _mutate_synthetic_fixture(tmp_path, mutate)
    with pytest.raises(ScanError, match="synthetic positive"):
        build_scan(evidence, PREDECESSOR)


@pytest.mark.parametrize(
    ("extra", "accepted"),
    [("exact_step_observation", True), ("profile_conformance", True), ("other_view", False)],
)
def test_stage3_report_check_admits_only_known_additive_views(extra, accepted, monkeypatch):
    monkeypatch.syspath_prepend(str(REPO_ROOT / "scripts"))
    stage3 = importlib.import_module("verify_machine_tv_stage3_measurement")
    counts = {"checked_instruction_count": 1, "unchecked_instruction_count": 0, "mismatch_count": 0}
    function = {
        **counts,
        "status": "checked_all",
        "checked_forms": {"return": 1},
        "unchecked_forms": [],
        "mismatches": [],
        extra: {},
    }
    report = {
        **counts,
        "mode": stage3.MODES["required"],
        "status": "checked_all",
        "unchecked_reasons": [],
        "functions": {"helper": function},
    }
    if accepted:
        stage3.verify_independent_report(report, "required")
    else:
        with pytest.raises(Exception, match="independent function"):
            stage3.verify_independent_report(report, "required")
