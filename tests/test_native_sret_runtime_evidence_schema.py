"""Representation and fail-closed gates for native `sret` runtime evidence."""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
from copy import deepcopy
from pathlib import Path

import jsonschema
import pytest

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = json.loads(
    (ROOT / "schema/native-sret-runtime-evidence.schema.json").read_text(encoding="utf-8")
)
FIXTURE = json.loads(
    (
        ROOT / "tests/fixtures/verification-evidence/native_sret_runtime_evidence_valid.json"
    ).read_text(encoding="utf-8")
)
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA)
SCRIPT = ROOT / "scripts/validate_sret_runtime_evidence.py"
FIXTURE_PATH = ROOT / "tests/fixtures/verification-evidence/native_sret_runtime_evidence_valid.json"


def record() -> dict:
    return deepcopy(FIXTURE)


def validator_module():
    import importlib.util

    module_spec = importlib.util.spec_from_file_location(
        "validate_sret_runtime_evidence", SCRIPT
    )
    assert module_spec is not None and module_spec.loader is not None
    module = importlib.util.module_from_spec(module_spec)
    module_spec.loader.exec_module(module)
    return module


def semantic_errors(doc: dict) -> list[str]:
    return validator_module().validate_semantics(doc)


def test_schema_is_valid_fixture_conforms_and_cli_accepts() -> None:
    VALIDATOR.check_schema(SCHEMA)
    VALIDATOR.validate(record())
    completed = subprocess.run(
        [sys.executable, str(SCRIPT), str(FIXTURE_PATH)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 0, completed.stderr
    assert "representation and internal consistency" in completed.stdout


@pytest.mark.parametrize("field", SCHEMA["required"])
def test_required_fields_cannot_disappear(field: str) -> None:
    doc = record()
    del doc[field]
    assert not VALIDATOR.is_valid(doc)


def test_unknown_top_level_field_is_rejected() -> None:
    doc = record()
    doc["extra"] = True
    assert not VALIDATOR.is_valid(doc)


@pytest.mark.parametrize("field", ["configuration_artifact_sha256", "raw_output_artifact_sha256"])
def test_invocation_artifact_pins_are_required(field: str) -> None:
    doc = record()
    del doc["invocations"][0][field]
    assert not VALIDATOR.is_valid(doc)


@pytest.mark.parametrize("field", ["configuration_artifact_sha256", "raw_output_artifact_sha256"])
def test_invocation_artifact_pins_must_be_sha256(field: str) -> None:
    doc = record()
    doc["invocations"][0][field] = "not-a-sha256"
    assert not VALIDATOR.is_valid(doc)


def test_declared_disjoint_memory_input_region_is_accepted() -> None:
    doc = record()
    doc["function"]["memory_input_region_count"] = 1
    doc["invocations"][0]["controlled_regions"].append(
        {
            "name": "input0",
            "role": "input_object",
            "base_address": "0x700000200000",
            "size_bytes": 16,
        }
    )
    VALIDATOR.validate(doc)
    assert semantic_errors(doc) == []


def test_cli_schema_error_does_not_echo_invalid_field_value(tmp_path: Path) -> None:
    sentinel = "SENTINEL_INVALID_VALUE_NOT_A_SECRET"
    doc = record()
    doc["artifact"]["object_sha256"] = sentinel
    invalid_path = tmp_path / "invalid.json"
    invalid_path.write_text(json.dumps(doc), encoding="utf-8")
    completed = subprocess.run(
        [sys.executable, str(SCRIPT), str(invalid_path)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert sentinel not in completed.stdout
    assert sentinel not in completed.stderr


@pytest.mark.parametrize(
    "mutator",
    [
        lambda d: d.__setitem__("schema_version", "mumei.native-sret-runtime-evidence/v0"),
        lambda d: d.__setitem__("scope", "general_runtime_abi_proof"),
        lambda d: d["artifact"].__setitem__("object_sha256", "A" * 64),
        lambda d: d["function"].__setitem__("result_leaf_count", 3),
        lambda d: d["function"]["result_leaf_doubles"].__setitem__(0, True),
        lambda d: d["function"].__setitem__("ordinary_input_leaf_count", 7),
        lambda d: d["function"].__setitem__("hidden_pointer_register", "rax"),
        lambda d: d["adapter"].__setitem__("boundary_mechanism", "uninspected_call"),
        lambda d: d["adapter"]["allocation"].__setitem__("mechanism", "caller_stack_frame"),
        lambda d: d["host"].__setitem__("arch", "aarch64"),
        lambda d: d["invocation_envelope"]["argv"].append("unexpected-argument"),
        lambda d: d["invocation_envelope"].pop("channel_cap_enforcement"),
        lambda d: d["invocations"][0].__setitem__("adapter_exit", "crashed"),
        lambda d: d["negative_controls"][0].__setitem__("observed_adapter_response", "accepted"),
    ],
)
def test_invalid_representations_are_rejected(mutator) -> None:
    doc = record()
    mutator(doc)
    assert not VALIDATOR.is_valid(doc)


@pytest.mark.parametrize(
    ("mutator", "message_part"),
    [
        (lambda d: d["function"].__setitem__("object_size_bytes", 40), "result_leaf_count * 8"),
        (lambda d: d["adapter"]["allocation"].__setitem__("alignment_bytes", 12), "power of two"),
        (lambda d: d["adapter"]["allocation"].__setitem__("initialization_pattern_byte_hex", "00"), "must be nonzero"),
        (lambda d: d["adapter"]["allocation"].__setitem__("guard_pattern_byte_hex", "a5"), "must be distinct"),
        (lambda d: d["adapter"]["allocation"].__setitem__("allocation_size_bytes", (1 << 64) - 1), "allocation end wraps"),
        (lambda d: d["adapter"]["allocation"].__setitem__("object_offset_bytes", 40), "exact contiguous v1 layout"),
        (lambda d: d["adapter"]["allocation"].__setitem__("allocation_size_bytes", 104), "exactly equal before-guard plus object plus after-guard"),
        (lambda d: d["invocations"][0]["ordinary_input_leaf_bit_patterns_hex"].pop(), "ordinary_input_leaf_count"),
        (lambda d: d["invocations"][0].__setitem__("object_base_address", "0x700000100041"), "declared alignment"),
        (lambda d: d["invocations"][0].__setitem__("pre_call_object_hex", "00" * 32), "initialization pattern"),
        (lambda d: d["invocations"][0]["post_return"].__setitem__("post_call_object_hex", "00" * 31), "exactly the result-object extent"),
        (lambda d: d["invocations"][0]["post_return"].__setitem__("guard_before_post_hex", "00" * 32), "before-guard"),
        (lambda d: d["invocations"][0]["post_return"].__setitem__("returned_pointer_address", "0x700000100080"), "must equal"),
        (lambda d: d["invocations"][0]["controlled_regions"][0].__setitem__("size_bytes", 40), "overlap"),
        (lambda d: d["function"].__setitem__("memory_input_region_count", 1), "input_object region count"),
        (lambda d: d["negative_controls"].pop(0), "missing required fault kinds"),
        (lambda d: d["negative_controls"][0].__setitem__("call_executed", True), "must not execute"),
        (lambda d: d["checks_not_performed"].remove("byte_content_semantic_equivalence"), "honesty boundary"),
        (lambda d: d["checks_performed"].append("general_sysv_abi_validation"), "exactly match"),
    ],
)
def test_fail_closed_semantic_validation(mutator, message_part: str) -> None:
    doc = record()
    mutator(doc)
    errors = semantic_errors(doc)
    assert any(message_part in error for error in errors), errors


@pytest.mark.parametrize(
    "raw_json",
    [
        '{"schema_version": 1, "schema_version": 1}',
        '{"schema_version": NaN}',
        '{"schema_version": Infinity}',
    ],
)
def test_strict_json_rejects_duplicate_keys_and_nonfinite_constants(raw_json: str) -> None:
    module = validator_module()
    with pytest.raises(ValueError):
        module.strict_json_loads(raw_json)


def test_strict_json_rejects_documents_over_byte_cap() -> None:
    module = validator_module()
    with pytest.raises(ValueError):
        module.strict_json_load_bytes(b'{"schema_version": 1}', max_bytes=8)


def test_validate_cli_rejects_non_strict_fixture_json(tmp_path: Path) -> None:
    text = FIXTURE_PATH.read_text(encoding="utf-8")
    needle = '"schema_version": "mumei.native-sret-runtime-evidence/v1"'
    duplicated = text.replace(needle, needle + ', "schema_version": "mumei.native-sret-runtime-evidence/v1"', 1)
    invalid_path = tmp_path / "duplicate-key.json"
    invalid_path.write_text(duplicated, encoding="utf-8")
    completed = subprocess.run(
        [sys.executable, str(SCRIPT), str(invalid_path)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert "invalid input" in completed.stderr


def test_f0_measurement_evidence_verifier_accepts_committed_bytes() -> None:
    completed = subprocess.run(
        [
            sys.executable,
            str(ROOT / "scripts/verify_machine_tv_f0_measurement.py"),
            str(ROOT / "docs/evidence/machine-tv/2026-12-10-f0-qword-store/manifest.json"),
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 0, completed.stderr
    assert "F0 measurement evidence verified" in completed.stdout


F0_EVIDENCE_DIR = ROOT / "docs/evidence/machine-tv/2026-12-10-f0-qword-store"
F0_VERIFIER = ROOT / "scripts/verify_machine_tv_f0_measurement.py"


def copy_f0_evidence(tmp_path: Path) -> None:
    for name in ("manifest.json", "machine_tv_bench.json", "f0_independent_semantics.json"):
        (tmp_path / name).write_bytes((F0_EVIDENCE_DIR / name).read_bytes())


def write_json_exact(path: Path, document: object) -> None:
    path.write_bytes((json.dumps(document, indent=2, sort_keys=True) + "\n").encode())


def update_f0_manifest_digests(tmp_path: Path) -> None:
    manifest_path = tmp_path / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    for artifact_key, filename in (
        ("machine_tv_bench", "machine_tv_bench.json"),
        ("independent_semantics", "f0_independent_semantics.json"),
    ):
        manifest["artifacts"][artifact_key]["sha256"] = hashlib.sha256(
            (tmp_path / filename).read_bytes()
        ).hexdigest()
    write_json_exact(manifest_path, manifest)


def mutate_f0_independent(tmp_path: Path, mutate) -> None:
    artifact_path = tmp_path / "f0_independent_semantics.json"
    artifact = json.loads(artifact_path.read_text(encoding="utf-8"))
    mutate(artifact)
    write_json_exact(artifact_path, artifact)
    update_f0_manifest_digests(tmp_path)


def run_f0_verifier(tmp_path: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(F0_VERIFIER), str(tmp_path / "manifest.json")],
        check=False,
        capture_output=True,
        text=True,
    )


def test_f0_measurement_evidence_verifier_rejects_byte_mutation(tmp_path: Path) -> None:
    copy_f0_evidence(tmp_path)
    mutated_path = tmp_path / "f0_independent_semantics.json"
    mutated = bytearray(mutated_path.read_bytes())
    mutated[-1] ^= 1
    mutated_path.write_bytes(mutated)
    completed = subprocess.run(
        [
            sys.executable,
            str(ROOT / "scripts/verify_machine_tv_f0_measurement.py"),
            str(tmp_path / "manifest.json"),
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert "F0 measurement evidence rejected" in completed.stderr
    assert "artifacts.independent_semantics.sha256" in completed.stderr


def test_f0_measurement_verifier_rejects_wrong_cohort_duplicate_replacement(
    tmp_path: Path,
) -> None:
    copy_f0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        cases = artifact["cases"]
        source = next(case for case in cases if case["id"] == "PY03-D01")
        target = next(index for index, case in enumerate(cases) if case["id"] == "PY03-D06")
        cases[target] = deepcopy(source)

    mutate_f0_independent(tmp_path, mutate)
    completed = run_f0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "duplicate independent case ID 'PY03-D01'" in completed.stderr
    assert "missing fixed-accepted case IDs ['PY03-D06']" in completed.stderr


def test_f0_measurement_verifier_rejects_duplicate_case_id(tmp_path: Path) -> None:
    copy_f0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        artifact["cases"].append(deepcopy(artifact["cases"][0]))

    mutate_f0_independent(tmp_path, mutate)
    completed = run_f0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "duplicate independent case ID" in completed.stderr


def test_f0_measurement_verifier_rejects_duplicate_benchmark_case_id(tmp_path: Path) -> None:
    copy_f0_evidence(tmp_path)
    bench_path = tmp_path / "machine_tv_bench.json"
    bench = json.loads(bench_path.read_text(encoding="utf-8"))
    bench["cases"].append(deepcopy(bench["cases"][0]))
    write_json_exact(bench_path, bench)
    bench_digest = hashlib.sha256(bench_path.read_bytes()).hexdigest()

    def mutate(artifact: dict) -> None:
        artifact["machine_tv_bench_sha256"] = bench_digest

    mutate_f0_independent(tmp_path, mutate)
    completed = run_f0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "duplicate benchmark case ID" in completed.stderr


def test_f0_measurement_verifier_rejects_case_outside_fixed_accepted_cohort(
    tmp_path: Path,
) -> None:
    copy_f0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        extra = deepcopy(artifact["cases"][0])
        extra["id"] = "ZZ99-D99"
        artifact["cases"].append(extra)

    mutate_f0_independent(tmp_path, mutate)
    completed = run_f0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "IDs outside the fixed-accepted cohort ['ZZ99-D99']" in completed.stderr


def test_f0_measurement_verifier_rejects_missing_fixed_accepted_case(tmp_path: Path) -> None:
    copy_f0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        artifact["cases"] = [
            case for case in artifact["cases"] if case["id"] != "PY03-D01"
        ]

    mutate_f0_independent(tmp_path, mutate)
    completed = run_f0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "missing fixed-accepted case IDs ['PY03-D01']" in completed.stderr


@pytest.mark.parametrize(
    ("mutate_field", "expected_error"),
    [
        ("case_build", ".build_id: expected"),
        ("case_manifest", ".manifest_sha256: expected"),
        ("advisory_stdout_build", ".advisory.stdout_json.build_id: expected"),
        ("required_stdout_build", ".required.stdout_json.build_id: expected"),
    ],
)
def test_f0_measurement_verifier_rejects_build_binding_mutations(
    tmp_path: Path, mutate_field: str, expected_error: str
) -> None:
    copy_f0_evidence(tmp_path)
    wrong_digest = "0" * 64

    def mutate(artifact: dict) -> None:
        case = artifact["cases"][0]
        if mutate_field == "case_build":
            case["build_id"] = wrong_digest
        elif mutate_field == "case_manifest":
            case["manifest_sha256"] = wrong_digest
        elif mutate_field == "advisory_stdout_build":
            case["advisory"]["stdout_json"]["build_id"] = wrong_digest
        elif mutate_field == "required_stdout_build":
            case["required"]["stdout_json"]["build_id"] = wrong_digest
        else:  # pragma: no cover - parametrization guard
            raise AssertionError(mutate_field)

    mutate_f0_independent(tmp_path, mutate)
    completed = run_f0_verifier(tmp_path)
    assert completed.returncode == 1
    assert expected_error in completed.stderr


F0A0_EVIDENCE_DIR = ROOT / "docs/evidence/machine-tv/2026-12-11-f0a0-production-admission"


def copy_f0a0_evidence(tmp_path: Path) -> None:
    for name in (
        "manifest.json",
        "machine_tv_bench.json",
        "f0a0_independent_semantics.json",
        "synthetic_positive_f0a0.json",
    ):
        (tmp_path / name).write_bytes((F0A0_EVIDENCE_DIR / name).read_bytes())


def update_f0a0_manifest_digests(tmp_path: Path) -> None:
    manifest_path = tmp_path / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    for spec in manifest["artifacts"].values():
        artifact_path = tmp_path / spec["path"]
        spec["sha256"] = hashlib.sha256(artifact_path.read_bytes()).hexdigest()
    write_json_exact(manifest_path, manifest)


def mutate_f0a0_independent(tmp_path: Path, mutate) -> None:
    artifact_path = tmp_path / "f0a0_independent_semantics.json"
    artifact = json.loads(artifact_path.read_text(encoding="utf-8"))
    mutate(artifact)
    write_json_exact(artifact_path, artifact)
    update_f0a0_manifest_digests(tmp_path)


def mutate_f0a0_synthetic(tmp_path: Path, mutate) -> None:
    artifact_path = tmp_path / "synthetic_positive_f0a0.json"
    artifact = json.loads(artifact_path.read_text(encoding="utf-8"))
    mutate(artifact)
    write_json_exact(artifact_path, artifact)
    update_f0a0_manifest_digests(tmp_path)


def run_f0a0_verifier(tmp_path: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(F0_VERIFIER), str(tmp_path / "manifest.json")],
        check=False,
        capture_output=True,
        text=True,
    )


def test_f0a0_measurement_evidence_verifier_accepts_committed_bytes() -> None:
    completed = subprocess.run(
        [
            sys.executable,
            str(F0_VERIFIER),
            str(F0A0_EVIDENCE_DIR / "manifest.json"),
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 0, completed.stderr
    assert "F0 measurement evidence verified" in completed.stdout


def test_f0a0_verifier_rejects_production_key_set_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        admission = artifact["cases"][0]["advisory"]["stdout_json"]["production_admission"]
        admission["producer_note"] = "unvalidated"

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "production_admission: key set mismatch" in completed.stderr


def test_f0a0_verifier_rejects_canonical_direct_exclusivity_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        case = next(
            case
            for case in artifact["cases"]
            if case["advisory"]["stdout_json"]["production_admission"]["stores"]
        )
        store = case["advisory"]["stdout_json"]["production_admission"]["stores"][0]
        store["recognition"] = "f0a0_canonicalized_exact_right_zero"

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "canonicalized admission has no zero-right rewrite attribution" in completed.stderr


def test_f0a0_verifier_rejects_production_count_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        counts = artifact["cases"][0]["advisory"]["stdout_json"]["production_admission"]["counts"]
        counts["direct_exact_ast_store_count"] += 1

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "counts.direct_exact_ast_store_count" in completed.stderr


def test_f0a0_verifier_rejects_count_semantics_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        admission = artifact["cases"][0]["advisory"]["stdout_json"]["production_admission"]
        admission["count_semantics"]["stores"] = "unique_static_store_sites"

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "count_semantics.stores" in completed.stderr


def test_f0a0_verifier_rejects_fallback_provenance_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        admission = artifact["cases"][0]["advisory"]["stdout_json"]["production_admission"]
        admission["fallback_provenance"]["memory_source_arithmetic"] = "canonicalized"

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "fallback_provenance.memory_source_arithmetic" in completed.stderr


def test_f0a0_verifier_rejects_distinct_static_site_count_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        counts = artifact["cases"][0]["advisory"]["stdout_json"]["production_admission"]["counts"]
        counts["distinct_static_store_site_count"] += 1

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "counts.distinct_static_store_site_count" in completed.stderr


def test_f0a0_verifier_rejects_duplicate_grouped_admission_row(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        case = next(
            case
            for case in artifact["cases"]
            if case["advisory"]["stdout_json"]["production_admission"]["stores"]
        )
        stores = case["advisory"]["stdout_json"]["production_admission"]["stores"]
        stores.append(deepcopy(stores[0]))

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "duplicate grouped admission row" in completed.stderr


def test_f0a0_verifier_rejects_advisory_required_provenance_split(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        case = next(
            case
            for case in artifact["cases"]
            if case["required"]["stdout_json"]["production_admission"]["stores"]
        )
        required = case["required"]["stdout_json"]["production_admission"]
        required["stores"][0]["path_occurrences"] += 1
        required["counts"]["path_occurrence_count"] += 1

    mutate_f0a0_independent(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "production_admission advisory/required equality" in completed.stderr


def test_f0a0_verifier_rejects_invalid_synthetic_operation_enum(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        artifact["expected_admissions"][0]["rewrite_operations"] = ["bvand"]

    mutate_f0a0_synthetic(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "rewrite_operations: not a bvadd/bvsub enum list" in completed.stderr


def test_f0a0_verifier_rejects_inert_synthetic_positive(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)

    def mutate(artifact: dict) -> None:
        for admission in artifact["expected_admissions"]:
            admission["recognition"] = "direct_exact_ast"
            admission["rewrite_operations"] = []

    mutate_f0a0_synthetic(tmp_path, mutate)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "canonicalization did not fire" in completed.stderr


def test_f0a0_verifier_rejects_manifest_schema_downgrade(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)
    manifest_path = tmp_path / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest["schema_version"] = "mumei.machine-tv-f0-measurement-manifest/v1"
    write_json_exact(manifest_path, manifest)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "manifest: key set mismatch" in completed.stderr


def test_f0a0_verifier_rejects_measured_binary_binding_mutation(tmp_path: Path) -> None:
    copy_f0a0_evidence(tmp_path)
    manifest_path = tmp_path / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest["measured_implementation"]["binary_sha256"] = "0" * 64
    write_json_exact(manifest_path, manifest)
    completed = run_f0a0_verifier(tmp_path)
    assert completed.returncode == 1
    assert "measured_implementation.binary_sha256" in completed.stderr
