"""End-to-end controlled adapter harness tests with synthetic target bytes."""
from __future__ import annotations

import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
RUNNER = ROOT / "scripts/measure_sret_runtime_evidence.py"
VALIDATOR = ROOT / "scripts/validate_sret_runtime_evidence.py"
ARTIFACT_VERIFIER = ROOT / "scripts/verify_sret_runtime_evidence_artifacts.py"

pytestmark = pytest.mark.skipif(
    platform.system() != "Linux"
    or platform.machine() != "x86_64"
    or shutil.which("cc") is None
    or shutil.which("objcopy") is None
    or shutil.which("objdump") is None,
    reason="controlled adapter harness tests require Linux/x86-64 and binutils",
)

TARGET_ASSEMBLY = r"""
    .text
    .globl transfer
    .type transfer, @function
transfer:
    mov %rdi, %rax
    mov %rsi, (%rax)
    mov %rdx, 8(%rax)
    mov %rcx, 16(%rax)
    mov 8(%rsp), %rdx
    mov %rdx, 24(%rax)
    ret
    .size transfer, .-transfer
    .globl main
    .type main, @function
main:
    xor %eax, %eax
    ret
    .size main, .-main
    .section .note.GNU-stack,"",@progbits
"""


def write_synthetic_bundle(tmp_path: Path) -> tuple[Path, Path]:
    bundle = tmp_path / "bundle"
    bundle.mkdir()
    assembly = tmp_path / "target.s"
    assembly.write_text(TARGET_ASSEMBLY, encoding="utf-8")
    subprocess.run(
        ["cc", "-c", str(assembly), "-o", str(bundle / "program.o")],
        check=True,
        capture_output=True,
    )
    (bundle / "program.ll").write_text("; synthetic llvm snapshot\n", encoding="utf-8")
    (bundle / "program").write_bytes(b"synthetic executable artifact")

    def digest(path: Path) -> str:
        return hashlib.sha256(path.read_bytes()).hexdigest()

    source = tmp_path / "case.mm"
    source.write_text("// synthetic source artifact\n", encoding="utf-8")
    (bundle / "native-bundle.json").write_text(
        json.dumps(
            {
                "schema": "mumei.native-module-bundle/v2",
                "source": {"source_sha256": digest(source), "source_profile": "mumei.pure-i64-composite/test"},
                "files": {
                    "llvm_ir": {"sha256": digest(bundle / "program.ll")},
                    "object": {"sha256": digest(bundle / "program.o")},
                    "executable": {"sha256": digest(bundle / "program")},
                },
            }
        ),
        encoding="utf-8",
    )
    return bundle, source


def run_measurement(tmp_path: Path) -> Path:
    bundle, source = write_synthetic_bundle(tmp_path)
    inputs_path = tmp_path / "inputs.json"
    inputs_path.write_text(
        json.dumps(
            [
                [11, 22, 33, 44, 55, 66],
                [0xFFFFFFFFFFFFFFFF, 0x8000000000000000, 3, 4, 5, 6],
            ]
        ),
        encoding="utf-8",
    )
    output = tmp_path / "evidence"
    completed = subprocess.run(
        [
            sys.executable,
            str(RUNNER),
            "--bundle",
            str(bundle),
            "--source",
            str(source),
            "--output-dir",
            str(output),
            "--case-id",
            "synthetic",
            "--build-id",
            "ab" * 32,
            "--invocation-inputs-json",
            str(inputs_path),
        ],
        check=False,
        capture_output=True,
        text=True,
        env={"PATH": os.environ.get("PATH", "")},
    )
    assert completed.returncode == 0, completed.stderr
    return output


def load_record(output: Path) -> dict:
    return json.loads((output / "synthetic-runtime-evidence.json").read_text(encoding="utf-8"))


def qwords(hex_bytes: str) -> list[int]:
    raw = bytes.fromhex(hex_bytes)
    return [int.from_bytes(raw[index : index + 8], "little") for index in range(0, len(raw), 8)]


def test_end_to_end_measurement_schema_and_artifact_reverification(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)
    record_path = output / "synthetic-runtime-evidence.json"
    for script in (VALIDATOR, ARTIFACT_VERIFIER):
        completed = subprocess.run(
            [sys.executable, str(script), str(record_path), str(output)] if script == ARTIFACT_VERIFIER else [sys.executable, str(script), str(record_path)],
            check=False,
            capture_output=True,
            text=True,
        )
        assert completed.returncode == 0, completed.stderr

    record = load_record(output)
    assert len(record["invocations"]) == 2
    assert qwords(record["invocations"][0]["post_return"]["post_call_object_hex"]) == [11, 22, 33, 66]
    assert qwords(record["invocations"][1]["post_return"]["post_call_object_hex"]) == [
        0xFFFFFFFFFFFFFFFF,
        0x8000000000000000,
        3,
        6,
    ]
    assert {control["injected_fault"] for control in record["negative_controls"]} == {
        "unaligned_object_base",
        "malformed_truncated_extent_config",
        "malformed_overlapping_region_config",
        "guard_byte_mismatch",
        "returned_pointer_mismatch",
        "missing_post_return_capture",
    }
    boundary = json.loads((output / "synthetic-boundary-artifact.json").read_text(encoding="utf-8"))
    assert boundary["trampoline_boundary_checklist"]["exact_encoding_match"] is True
    assert boundary["target_comparison"]["bytes_equal"] is True
    assert boundary["transformed_object"]["text_bytes_equal_original"] is True


def mutate_boundary_and_record(output: Path, mutator) -> None:
    record_path = output / "synthetic-runtime-evidence.json"
    boundary_path = output / "synthetic-boundary-artifact.json"
    record = json.loads(record_path.read_text(encoding="utf-8"))
    boundary = json.loads(boundary_path.read_text(encoding="utf-8"))
    mutator(boundary)
    boundary_path.write_text(json.dumps(boundary), encoding="utf-8")
    record["adapter"]["boundary_decode_artifact_sha256"] = hashlib.sha256(boundary_path.read_bytes()).hexdigest()
    record_path.write_text(json.dumps(record), encoding="utf-8")


def run_artifact_verifier(output: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(ARTIFACT_VERIFIER), str(output / "synthetic-runtime-evidence.json"), str(output)],
        check=False,
        capture_output=True,
        text=True,
    )


def test_artifact_verifier_recomputes_original_target_slice(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)

    def mutate(boundary: dict) -> None:
        boundary["target_comparison"]["original_bytes_hex"] = "00" + boundary["target_comparison"]["original_bytes_hex"][2:]

    mutate_boundary_and_record(output, mutate)
    completed = run_artifact_verifier(output)
    assert completed.returncode == 1
    assert "independently sliced object bytes" in completed.stderr


def test_artifact_verifier_recomputes_trampoline_slice(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)

    def mutate(boundary: dict) -> None:
        boundary["symbols"]["sret_invoke6"]["bytes_hex"] = "00" + boundary["symbols"]["sret_invoke6"]["bytes_hex"][2:]

    mutate_boundary_and_record(output, mutate)
    completed = run_artifact_verifier(output)
    assert completed.returncode == 1
    assert "trampoline symbol byte field" in completed.stderr


def test_artifact_verifier_recomputes_transformed_text_bytes(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)
    transformed_path = output / "synthetic-transformed-program.o"
    boundary_path = output / "synthetic-boundary-artifact.json"
    boundary = json.loads(boundary_path.read_text(encoding="utf-8"))
    offset = int(boundary["target_comparison"]["original_object_file_offset_hex"], 16)
    transformed = bytearray(transformed_path.read_bytes())
    transformed[offset] ^= 1
    transformed_path.write_bytes(transformed)

    def mutate(boundary_doc: dict) -> None:
        boundary_doc["transformed_object"]["sha256"] = hashlib.sha256(transformed_path.read_bytes()).hexdigest()

    mutate_boundary_and_record(output, mutate)
    completed = run_artifact_verifier(output)
    assert completed.returncode == 1
    assert ".text" in completed.stderr


def test_artifact_verifier_rejects_corrupted_raw_output(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)
    result_path = output / "synthetic-positive-0-result.bin"
    data = bytearray(result_path.read_bytes())
    data[-1] ^= 1
    result_path.write_bytes(data)
    completed = subprocess.run(
        [sys.executable, str(ARTIFACT_VERIFIER), str(output / "synthetic-runtime-evidence.json"), str(output)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert "raw output" in completed.stderr or "pinned artifact digest" in completed.stderr


def test_artifact_verifier_rejects_missing_negative_summary(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)
    (output / "synthetic-negative-controls.json").unlink()
    completed = subprocess.run(
        [sys.executable, str(ARTIFACT_VERIFIER), str(output / "synthetic-runtime-evidence.json"), str(output)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert "negative controls summary" in completed.stderr


def test_artifact_verifier_rejects_non_strict_negative_summary_json(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)
    summary_path = output / "synthetic-negative-controls.json"
    summary_path.write_text(summary_path.read_text(encoding="utf-8").replace('{"entries":', '{"entries":[],"entries":', 1), encoding="utf-8")
    completed = subprocess.run(
        [sys.executable, str(ARTIFACT_VERIFIER), str(output / "synthetic-runtime-evidence.json"), str(output)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert "non-strict" in completed.stderr


def test_artifact_verifier_rejects_native_bundle_file_digest_mismatch(tmp_path: Path) -> None:
    output = run_measurement(tmp_path)
    bundle_path = output / "native-bundle.json"
    bundle = json.loads(bundle_path.read_text(encoding="utf-8"))
    bundle["files"]["object"]["sha256"] = "0" * 64
    bundle_path.write_text(json.dumps(bundle), encoding="utf-8")
    record_path = output / "synthetic-runtime-evidence.json"
    record = json.loads(record_path.read_text(encoding="utf-8"))
    record["artifact"]["native_bundle_sha256"] = hashlib.sha256(bundle_path.read_bytes()).hexdigest()
    record_path.write_text(json.dumps(record), encoding="utf-8")
    completed = subprocess.run(
        [sys.executable, str(ARTIFACT_VERIFIER), str(record_path), str(output)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 1
    assert "native bundle artifact" in completed.stderr


@pytest.mark.parametrize("case_id", ["py03-d01", "py03-d06"])
def test_committed_controlled_adapter_evidence_is_self_contained(tmp_path: Path, case_id: str) -> None:
    evidence_root = Path("docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter") / case_id
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--", str(evidence_root)],
        cwd=ROOT,
        check=True,
        capture_output=True,
    )
    relative_paths = [item for item in listed.stdout.decode("utf-8").split("\0") if item]
    assert relative_paths
    committed_copy = tmp_path / case_id
    committed_copy.mkdir()
    for relative in relative_paths:
        source = ROOT / relative
        target = committed_copy / Path(relative).name
        target.write_bytes(source.read_bytes())
    record_path = committed_copy / f"{case_id}-runtime-evidence.json"
    completed = subprocess.run(
        [sys.executable, str(ARTIFACT_VERIFIER), str(record_path), str(committed_copy)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode == 0, completed.stderr


def test_runner_rejects_non_qword_source_profile(tmp_path: Path) -> None:
    bundle, source = write_synthetic_bundle(tmp_path)
    bundle_doc_path = bundle / "native-bundle.json"
    bundle_doc = json.loads(bundle_doc_path.read_text(encoding="utf-8"))
    bundle_doc["source"]["source_profile"] = "mumei.mixed-f64-composite/test"
    bundle_doc_path.write_text(json.dumps(bundle_doc), encoding="utf-8")
    inputs_path = tmp_path / "inputs.json"
    inputs_path.write_text(json.dumps([[1, 2, 3, 4, 5, 6]]), encoding="utf-8")
    completed = subprocess.run(
        [
            sys.executable,
            str(RUNNER),
            "--bundle",
            str(bundle),
            "--source",
            str(source),
            "--output-dir",
            str(tmp_path / "evidence"),
            "--case-id",
            "synthetic",
            "--build-id",
            "ab" * 32,
            "--invocation-inputs-json",
            str(inputs_path),
        ],
        check=False,
        capture_output=True,
        text=True,
        env={"PATH": os.environ.get("PATH", "")},
    )
    assert completed.returncode != 0
    assert "qword-only" in completed.stderr


def test_runner_rejects_input_matrix_width_mismatch(tmp_path: Path) -> None:
    bundle, source = write_synthetic_bundle(tmp_path)
    inputs_path = tmp_path / "inputs.json"
    inputs_path.write_text(json.dumps([[1, 2, 3]]), encoding="utf-8")
    completed = subprocess.run(
        [
            sys.executable,
            str(RUNNER),
            "--bundle",
            str(bundle),
            "--source",
            str(source),
            "--output-dir",
            str(tmp_path / "out"),
            "--case-id",
            "bad",
            "--build-id",
            "ab" * 32,
            "--invocation-inputs-json",
            str(inputs_path),
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    assert completed.returncode != 0
    assert "exactly ordinary_input_count" in completed.stderr


@pytest.mark.parametrize("fault", [2, 3])
def test_pre_call_fault_selector_cannot_execute_even_with_valid_shape(tmp_path: Path, fault: int) -> None:
    bundle, _source = write_synthetic_bundle(tmp_path)
    subprocess.run(
        ["objcopy", "--redefine-sym", "main=mumei_program_main", str(bundle / "program.o"), str(tmp_path / "transformed.o")],
        check=True,
        capture_output=True,
    )
    subprocess.run(
        ["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-c", str(ROOT / "scripts/sret_adapter.c"), "-o", str(tmp_path / "adapter.o")],
        check=True,
        capture_output=True,
    )
    subprocess.run(
        ["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-c", str(ROOT / "scripts/sret_adapter_trampoline.s"), "-o", str(tmp_path / "trampoline.o")],
        check=True,
        capture_output=True,
    )
    subprocess.run(
        [
            "cc",
            "-no-pie",
            str(tmp_path / "adapter.o"),
            str(tmp_path / "trampoline.o"),
            str(tmp_path / "transformed.o"),
            "-Wl,--defsym=sret_target=transfer",
            "-o",
            str(tmp_path / "sret-adapter"),
        ],
        check=True,
        capture_output=True,
    )

    sys.path.insert(0, str(ROOT / "scripts"))
    try:
        from sret_adapter_format import AdapterConfig, pack_config
    finally:
        sys.path.remove(str(ROOT / "scripts"))
    config = AdapterConfig(
        leaf_count=4,
        object_size=32,
        allocation_size=96,
        object_offset=32,
        guard_before=32,
        guard_after=32,
        guard_byte=0xC3,
        init_byte=0xA5,
        input_count=6,
        fault=fault,
        inputs=(1, 2, 3, 4, 5, 6),
    )
    (tmp_path / "sret_adapter_config.bin").write_bytes(pack_config(config))
    completed = subprocess.run(
        ["./sret-adapter"],
        cwd=tmp_path,
        env={},
        stdin=subprocess.DEVNULL,
        capture_output=True,
        check=False,
    )
    assert completed.returncode == 2
    assert not (tmp_path / "sret_adapter_result.bin").exists()


def test_adapter_binary_formats_are_fixed_size_and_roundtrip() -> None:
    sys.path.insert(0, str(ROOT / "scripts"))
    try:
        from sret_adapter_format import CONFIG_FIXED_SIZE, AdapterConfig, pack_config, unpack_config
    finally:
        sys.path.remove(str(ROOT / "scripts"))

    config = AdapterConfig(
        leaf_count=4,
        object_size=32,
        allocation_size=96,
        object_offset=32,
        guard_before=32,
        guard_after=32,
        guard_byte=0xC3,
        init_byte=0xA5,
        input_count=6,
        fault=0,
        inputs=(1, 2, 3, 4, 5, 6),
    )
    packed = pack_config(config)
    assert len(packed) == CONFIG_FIXED_SIZE == 144
    assert unpack_config(packed) == config
    with pytest.raises(ValueError):
        unpack_config(packed + b"x")
    with pytest.raises(ValueError):
        pack_config(config.__class__(**{**config.__dict__, "inputs": (1, 2)}))


def test_runner_rejects_non_linux_host_monkeypatched(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    sys.path.insert(0, str(ROOT / "scripts"))
    try:
        import measure_sret_runtime_evidence as runner
    finally:
        sys.path.remove(str(ROOT / "scripts"))
    monkeypatch.setattr(runner.platform, "system", lambda: "Darwin")
    with pytest.raises(RuntimeError, match="Linux/x86-64"):
        runner.main(
            [
                "--bundle",
                str(tmp_path),
                "--source",
                str(tmp_path / "case.mm"),
                "--output-dir",
                str(tmp_path / "out"),
                "--case-id",
                "x",
                "--build-id",
                "ab" * 32,
                "--invocation-inputs-json",
                str(tmp_path / "inputs.json"),
            ]
        )
