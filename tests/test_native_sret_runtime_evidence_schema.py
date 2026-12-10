"""Representation and fail-closed gates for native `sret` runtime evidence."""
from __future__ import annotations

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


def test_f0_measurement_evidence_verifier_rejects_byte_mutation(tmp_path: Path) -> None:
    source_dir = ROOT / "docs/evidence/machine-tv/2026-12-10-f0-qword-store"
    for name in ("manifest.json", "machine_tv_bench.json", "f0_independent_semantics.json"):
        (tmp_path / name).write_bytes((source_dir / name).read_bytes())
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
