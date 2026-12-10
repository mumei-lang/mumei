"""Measure controlled memory-class/sret runtime evidence.

The runner builds the controlled adapter, executes it with an empty environment,
and emits byte-pinned artifacts plus a v1 JSON evidence record. The resulting
record covers only controlled adapter invocations; it does not validate general
SysV ABI semantics, adapter machine-code translation, or byte-content semantic
equivalence.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import resource
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from sret_adapter_format import (
    ALIGNMENT_BYTES,
    FAULT_IDS,
    FAULT_NONE,
    FAULT_VALUES,
    MAX_INPUTS,
    STATUS_SUCCESS,
    AdapterConfig,
    pack_config,
    qwords_hex,
    unpack_result,
)
from validate_sret_runtime_evidence import strict_json_load_path
from verify_sret_runtime_evidence_artifacts import verify_record_artifacts

ROOT = Path(__file__).resolve().parents[1]
ADAPTER_C = ROOT / "scripts" / "sret_adapter.c"
TRAMPOLINE_S = ROOT / "scripts" / "sret_adapter_trampoline.s"
RUNNER = Path(__file__).resolve()

EXPECTED_TRAMPOLINE_HEX = (
    "53"
    "4889fb"
    "4c8b5c2418"
    "4c8b542410"
    "4889f7"
    "4889d6"
    "4889ca"
    "4c89c1"
    "4d89c8"
    "4d89d1"
    "4883ec10"
    "4c891c24"
    "ffd3"
    "4883c410"
    "5b"
    "c3"
)

CHECKS_PERFORMED = [
    "artifact_identity_binding",
    "adapter_identity_binding",
    "controlled_allocation_layout",
    "controlled_object_initialization",
    "call_boundary_invocation",
    "post_return_object_byte_capture",
    "guard_byte_comparison",
    "returned_pointer_observation",
    "controlled_region_disjointness",
    "negative_control_rejection",
]

CHECKS_NOT_PERFORMED = [
    "producer_authenticity",
    "adapter_machine_code_translation_validation",
    "general_sysv_abi_validation",
    "arbitrary_caller_validation",
    "os_memory_model_proof",
    "allocator_implementation_verification",
    "uncontrolled_concurrent_access_exclusion",
    "historical_execution",
    "byte_content_semantic_equivalence",
    "proof_certificate_or_grade_promotion",
]


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def canonical_json_bytes(value: object) -> bytes:
    return (json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True) + "\n").encode("utf-8")


def write_json(path: Path, value: object) -> None:
    path.write_bytes(canonical_json_bytes(value))


def run_checked(command: list[str], cwd: Path | None = None) -> subprocess.CompletedProcess[str]:
    completed = subprocess.run(
        command,
        cwd=cwd,
        check=False,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if completed.returncode != 0:
        detail = completed.stderr.strip() or completed.stdout.strip() or "no compiler output"
        raise RuntimeError(f"command failed with exit {completed.returncode}: {command[0]}: {detail}")
    return completed


class ElfFile:
    def __init__(self, data: bytes):
        self.data = data
        if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2 or data[5] != 1:
            raise ValueError("expected a little-endian ELF64 file")
        header = struct.unpack_from("<16sHHIQQQIHHHHHH", data, 0)
        self.elf_type = header[1]
        self.machine = header[2]
        self.entry = header[4]
        self.program_header_offset = header[5]
        self.section_header_offset = header[6]
        self.program_header_entry_size = header[9]
        self.program_header_count = header[10]
        self.section_header_entry_size = header[11]
        self.section_header_count = header[12]
        self.section_name_index = header[13]
        if self.machine != 62:
            raise ValueError("expected an x86-64 ELF file")
        if self.section_header_entry_size < 64:
            raise ValueError("unsupported ELF section header size")
        self.sections = []
        for index in range(self.section_header_count):
            offset = self.section_header_offset + index * self.section_header_entry_size
            fields = struct.unpack_from("<IIQQQQIIQQ", data, offset)
            self.sections.append(
                {
                    "index": index,
                    "name_offset": fields[0],
                    "type": fields[1],
                    "flags": fields[2],
                    "address": fields[3],
                    "offset": fields[4],
                    "size": fields[5],
                    "link": fields[6],
                    "info": fields[7],
                    "alignment": fields[8],
                    "entry_size": fields[9],
                }
            )
        if self.sections and self.section_name_index < len(self.sections):
            names = self.section_bytes(self.sections[self.section_name_index])
        else:
            names = b""
        for section in self.sections:
            section["name"] = self.string_at(names, section["name_offset"])

        self.program_headers = []
        if self.program_header_offset and self.program_header_entry_size >= 56:
            for index in range(self.program_header_count):
                offset = self.program_header_offset + index * self.program_header_entry_size
                fields = struct.unpack_from("<IIQQQQQQ", data, offset)
                self.program_headers.append(
                    {
                        "type": fields[0],
                        "flags": fields[1],
                        "offset": fields[2],
                        "virtual_address": fields[3],
                        "physical_address": fields[4],
                        "file_size": fields[5],
                        "memory_size": fields[6],
                        "alignment": fields[7],
                    }
                )
        self.symbols = self.read_symbols()

    @staticmethod
    def string_at(data: bytes, offset: int) -> str:
        if offset >= len(data):
            return ""
        end = data.find(b"\x00", offset)
        if end < 0:
            end = len(data)
        return data[offset:end].decode("utf-8", errors="replace")

    def section_bytes(self, section: dict) -> bytes:
        if section["type"] == 8:
            return b""
        start = section["offset"]
        end = start + section["size"]
        return self.data[start:end]

    def section_by_name(self, name: str) -> dict:
        matches = [section for section in self.sections if section["name"] == name]
        if len(matches) != 1:
            raise ValueError(f"expected exactly one {name} section")
        return matches[0]

    def read_symbols(self) -> dict[str, dict]:
        symbols: dict[str, dict] = {}
        for section in self.sections:
            if section["type"] not in (2, 11) or section["entry_size"] < 24:
                continue
            if section["link"] >= len(self.sections):
                continue
            string_table = self.section_bytes(self.sections[section["link"]])
            raw = self.section_bytes(section)
            for offset in range(0, len(raw) - 23, section["entry_size"]):
                name_offset, info, _other, section_index, value, size = struct.unpack_from("<IBBHQQ", raw, offset)
                name = self.string_at(string_table, name_offset)
                if not name:
                    continue
                symbols.setdefault(
                    name,
                    {
                        "name": name,
                        "info": info,
                        "section_index": section_index,
                        "value": value,
                        "size": size,
                        "symbol_table_type": section["type"],
                    },
                )
        return symbols

    def symbol(self, name: str) -> dict:
        if name not in self.symbols:
            raise ValueError(f"missing ELF symbol {name}")
        return self.symbols[name]

    def virtual_to_file_offset(self, virtual_address: int) -> int:
        for header in self.program_headers:
            if header["type"] != 1:
                continue
            start = header["virtual_address"]
            end = start + header["file_size"]
            if start <= virtual_address < end:
                return header["offset"] + (virtual_address - start)
        for section in self.sections:
            start = section["address"]
            end = start + section["size"]
            if start <= virtual_address < end:
                return section["offset"] + (virtual_address - start)
        raise ValueError("virtual address is not backed by file bytes")

    def symbol_file_offset(self, symbol: dict) -> int:
        if self.elf_type == 1:
            section_index = symbol["section_index"]
            if section_index >= len(self.sections):
                raise ValueError("symbol is not associated with a file-backed section")
            return self.sections[section_index]["offset"] + symbol["value"]
        return self.virtual_to_file_offset(symbol["value"])

    def symbol_bytes(self, name: str) -> tuple[dict, int, bytes]:
        symbol = self.symbol(name)
        if symbol["size"] <= 0:
            raise ValueError(f"ELF symbol {name} has no positive size")
        file_offset = self.symbol_file_offset(symbol)
        return symbol, file_offset, self.data[file_offset : file_offset + symbol["size"]]


def hex_address(value: int) -> str:
    return hex(value)


def build_config(
    inputs: list[int],
    *,
    leaf_count: int = 4,
    object_size: int | None = None,
    object_offset: int = 32,
    guard: int = 32,
    fault: int = FAULT_NONE,
) -> bytes:
    padded = tuple(inputs + [0] * (MAX_INPUTS - len(inputs)))
    if object_size is None:
        object_size = leaf_count * 8
    config = AdapterConfig(
        leaf_count=leaf_count,
        object_size=object_size,
        allocation_size=object_offset + object_size + guard,
        object_offset=object_offset,
        guard_before=guard,
        guard_after=guard,
        guard_byte=0xC3,
        init_byte=0xA5,
        input_count=len(inputs),
        fault=fault,
        inputs=padded,
    )
    return pack_config(config)


def execute_adapter(workdir: Path, config_bytes: bytes, timeout_ms: int, channel_cap_bytes: int = 65536) -> tuple[subprocess.CompletedProcess[bytes], bytes | None]:
    (workdir / "sret_adapter_config.bin").write_bytes(config_bytes)
    result_path = workdir / "sret_adapter_result.bin"
    if result_path.exists():
        result_path.unlink()
    stdout_path = workdir / "adapter.stdout"
    stderr_path = workdir / "adapter.stderr"

    def limit_process_channel_files() -> None:
        resource.setrlimit(resource.RLIMIT_FSIZE, (channel_cap_bytes, channel_cap_bytes))

    with stdout_path.open("wb") as stdout_file, stderr_path.open("wb") as stderr_file:
        process = subprocess.run(
            ["./sret-adapter"],
            cwd=workdir,
            env={},
            stdin=subprocess.DEVNULL,
            stdout=stdout_file,
            stderr=stderr_file,
            timeout=timeout_ms / 1000,
            preexec_fn=limit_process_channel_files,
        )
    stdout = stdout_path.read_bytes()
    stderr = stderr_path.read_bytes()
    if len(stdout) > channel_cap_bytes or len(stderr) > channel_cap_bytes:
        raise RuntimeError("adapter output exceeded the declared channel cap")
    completed = subprocess.CompletedProcess(process.args, process.returncode, stdout, stderr)
    return completed, result_path.read_bytes() if result_path.exists() else None


def objdump_symbol(executable: Path, symbol: str) -> str:
    completed = subprocess.run(
        ["objdump", "-d", "--no-show-raw-insn", f"--disassemble={symbol}", executable.name],
        cwd=executable.parent,
        check=False,
        capture_output=True,
        text=True,
        timeout=30,
    )
    return completed.stdout if completed.returncode == 0 else ""


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--case-id", required=True)
    parser.add_argument("--build-id", required=True)
    parser.add_argument("--atom-name", default="transfer")
    parser.add_argument("--object-symbol", default="transfer")
    parser.add_argument("--leaf-count", type=int, default=4)
    parser.add_argument("--ordinary-input-count", type=int, default=6)
    parser.add_argument("--invocation-inputs-json", type=Path, required=True)
    args = parser.parse_args(argv)

    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise RuntimeError("controlled adapter evidence requires Linux/x86-64")
    if not 4 <= args.leaf_count <= 16:
        raise RuntimeError("leaf count is outside the bounded memory-class result profile")
    if not 0 <= args.ordinary_input_count <= MAX_INPUTS:
        raise RuntimeError("ordinary input count is outside the bounded trampoline profile")

    invocation_inputs = strict_json_load_path(args.invocation_inputs_json)
    if not isinstance(invocation_inputs, list) or not invocation_inputs:
        raise RuntimeError("invocation input matrix must be a nonempty list")
    for row in invocation_inputs:
        if not isinstance(row, list) or len(row) != args.ordinary_input_count:
            raise RuntimeError("each invocation must provide exactly ordinary_input_count qwords")
        if any(not isinstance(value, int) or value < 0 or value >= 1 << 64 for value in row):
            raise RuntimeError("input bit patterns must be u64 integers")

    object_path = args.bundle / "program.o"
    llvm_path = args.bundle / "program.ll"
    executable_path = args.bundle / "program"
    native_bundle_path = args.bundle / "native-bundle.json"
    for path in (object_path, llvm_path, executable_path, native_bundle_path, args.source):
        if not path.is_file():
            raise RuntimeError(f"missing input artifact: {path.name}")

    native_bundle_doc = strict_json_load_path(native_bundle_path)
    if not isinstance(native_bundle_doc, dict):
        raise RuntimeError("native bundle must be a JSON object")
    source_metadata = native_bundle_doc.get("source", {})
    source_profile = source_metadata.get("source_profile") if isinstance(source_metadata, dict) else None
    if not isinstance(source_profile, str) or not source_profile.startswith("mumei.pure-i64-"):
        raise RuntimeError("result leaf kinds are not derived as qword-only; double leaves are outside this lane")

    args.output_dir.mkdir(parents=True, exist_ok=True)
    for filename in os.listdir(args.output_dir):
        target = args.output_dir / filename
        if target.is_file():
            target.unlink()

    copied_inputs = {
        "program.o": object_path,
        "program": executable_path,
        "program.ll": llvm_path,
        "native-bundle.json": native_bundle_path,
        "case.mm": args.source,
    }
    for name, source in copied_inputs.items():
        shutil.copy2(source, args.output_dir / name)

    with tempfile.TemporaryDirectory(prefix="mumei-sret-adapter-") as temp_name:
        workdir = Path(temp_name)
        transformed_object = workdir / "transformed-program.o"
        run_checked(["objcopy", "--redefine-sym", "main=mumei_program_main", str(object_path), str(transformed_object)])

        original_object_bytes = object_path.read_bytes()
        transformed_object_bytes = transformed_object.read_bytes()
        original_elf = ElfFile(original_object_bytes)
        transformed_elf = ElfFile(transformed_object_bytes)
        original_text = original_elf.section_bytes(original_elf.section_by_name(".text"))
        transformed_text = transformed_elf.section_bytes(transformed_elf.section_by_name(".text"))
        if original_text != transformed_text:
            raise RuntimeError("objcopy symbol transformation changed the object .text bytes")

        compile_commands = [
            ["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-c", "scripts/sret_adapter.c", "-o", "sret_adapter.o"],
            ["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-c", "scripts/sret_adapter_trampoline.s", "-o", "sret_adapter_trampoline.o"],
            [
                "cc",
                "-no-pie",
                "sret_adapter.o",
                "sret_adapter_trampoline.o",
                "transformed-program.o",
                f"-Wl,--defsym=sret_target={args.object_symbol}",
                "-o",
                "sret-adapter",
            ],
        ]
        run_checked(["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-c", str(ADAPTER_C), "-o", str(workdir / "sret_adapter.o")])
        run_checked(["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-c", str(TRAMPOLINE_S), "-o", str(workdir / "sret_adapter_trampoline.o")])
        run_checked(
            [
                "cc",
                "-no-pie",
                str(workdir / "sret_adapter.o"),
                str(workdir / "sret_adapter_trampoline.o"),
                str(transformed_object),
                f"-Wl,--defsym=sret_target={args.object_symbol}",
                "-o",
                str(workdir / "sret-adapter"),
            ]
        )
        adapter_executable = workdir / "sret-adapter"
        adapter_bytes = adapter_executable.read_bytes()
        adapter_elf = ElfFile(adapter_bytes)

        trampoline_symbol, trampoline_offset, trampoline_bytes = adapter_elf.symbol_bytes("sret_invoke6")
        target_symbol, target_offset, target_bytes = adapter_elf.symbol_bytes(args.object_symbol)
        linker_target_symbol = adapter_elf.symbol("sret_target")
        original_target_symbol, original_target_offset, original_target_bytes = original_elf.symbol_bytes(args.object_symbol)
        if target_bytes != original_target_bytes:
            raise RuntimeError("linked target function bytes differ from the original object bytes")
        if linker_target_symbol["value"] != target_symbol["value"]:
            raise RuntimeError("linker-defined sret_target does not resolve to the target symbol address")
        if trampoline_bytes.hex() != EXPECTED_TRAMPOLINE_HEX:
            raise RuntimeError("trampoline bytes do not match the pre-registered exact encoding")

        compiler_version = run_checked(["cc", "--version"]).stdout.splitlines()[0]
        compiler_target = run_checked(["cc", "-dumpmachine"]).stdout.strip()

        source_bundle = {
            "schema_version": "mumei.native-sret-adapter-source/v1",
            "scope": "canonical_adapter_source_bytes_and_build_commands/no_machine_code_validation",
            "files": [
                {
                    "path": "scripts/sret_adapter.c",
                    "sha256": sha256_file(ADAPTER_C),
                    "bytes_hex": ADAPTER_C.read_bytes().hex(),
                },
                {
                    "path": "scripts/sret_adapter_trampoline.s",
                    "sha256": sha256_file(TRAMPOLINE_S),
                    "bytes_hex": TRAMPOLINE_S.read_bytes().hex(),
                },
                {
                    "path": "scripts/measure_sret_runtime_evidence.py",
                    "sha256": sha256_file(RUNNER),
                    "bytes_hex": RUNNER.read_bytes().hex(),
                },
                {
                    "path": "scripts/sret_adapter_format.py",
                    "sha256": sha256_file(ROOT / "scripts" / "sret_adapter_format.py"),
                    "bytes_hex": (ROOT / "scripts" / "sret_adapter_format.py").read_bytes().hex(),
                },
                {
                    "path": "scripts/validate_sret_runtime_evidence.py",
                    "sha256": sha256_file(ROOT / "scripts" / "validate_sret_runtime_evidence.py"),
                    "bytes_hex": (ROOT / "scripts" / "validate_sret_runtime_evidence.py").read_bytes().hex(),
                },
                {
                    "path": "scripts/verify_sret_runtime_evidence_artifacts.py",
                    "sha256": sha256_file(ROOT / "scripts" / "verify_sret_runtime_evidence_artifacts.py"),
                    "bytes_hex": (ROOT / "scripts" / "verify_sret_runtime_evidence_artifacts.py").read_bytes().hex(),
                },
                {
                    "path": "schema/native-sret-runtime-evidence.schema.json",
                    "sha256": sha256_file(ROOT / "schema" / "native-sret-runtime-evidence.schema.json"),
                    "bytes_hex": (ROOT / "schema" / "native-sret-runtime-evidence.schema.json").read_bytes().hex(),
                },
            ],
            "compile_commands": compile_commands,
            "compiler": {
                "name": "cc",
                "version": compiler_version,
                "target_triple": compiler_target,
            },
            "link_symbol_definition": f"sret_target={args.object_symbol}",
            "object_symbol_transformation": "copy original object and redefine only main=mumei_program_main",
        }
        source_bundle_bytes = canonical_json_bytes(source_bundle)
        source_bundle_path = args.output_dir / f"{args.case_id}-adapter-source-bundle.json"
        source_bundle_path.write_bytes(source_bundle_bytes)

        boundary = {
            "schema_version": "mumei.native-sret-boundary-artifact/v1",
            "scope": "byte_decoded_controlled_adapter_boundary/no_machine_code_translation_validation",
            "executable": {
                "sha256": sha256_bytes(adapter_bytes),
                "size_bytes": len(adapter_bytes),
                "bytes_hex": adapter_bytes.hex(),
            },
            "elf_layout": {
                "sections": [
                    {
                        "name": section["name"],
                        "type": section["type"],
                        "flags_hex": hex(section["flags"]),
                        "virtual_address_hex": hex(section["address"]),
                        "file_offset_hex": hex(section["offset"]),
                        "size_bytes": section["size"],
                        "alignment_bytes": section["alignment"],
                    }
                    for section in adapter_elf.sections
                ],
                "program_headers": [
                    {
                        "type": header["type"],
                        "flags": header["flags"],
                        "file_offset_hex": hex(header["offset"]),
                        "virtual_address_hex": hex(header["virtual_address"]),
                        "file_size_bytes": header["file_size"],
                        "memory_size_bytes": header["memory_size"],
                        "alignment_bytes": header["alignment"],
                    }
                    for header in adapter_elf.program_headers
                ],
            },
            "original_object": {
                "sha256": sha256_bytes(original_object_bytes),
                "text_sha256": sha256_bytes(original_text),
                "text_size_bytes": len(original_text),
            },
            "transformed_object": {
                "sha256": sha256_bytes(transformed_object_bytes),
                "text_sha256": sha256_bytes(transformed_text),
                "text_size_bytes": len(transformed_text),
                "text_bytes_equal_original": transformed_text == original_text,
                "symbol_transformation": "main=mumei_program_main",
            },
            "symbols": {
                "sret_invoke6": {
                    "virtual_address_hex": hex(trampoline_symbol["value"]),
                    "file_offset_hex": hex(trampoline_offset),
                    "size_bytes": trampoline_symbol["size"],
                    "bytes_hex": trampoline_bytes.hex(),
                    "objdump": objdump_symbol(adapter_executable, "sret_invoke6"),
                },
                args.object_symbol: {
                    "virtual_address_hex": hex(target_symbol["value"]),
                    "file_offset_hex": hex(target_offset),
                    "size_bytes": target_symbol["size"],
                    "bytes_hex": target_bytes.hex(),
                    "objdump": objdump_symbol(adapter_executable, args.object_symbol),
                },
            },
            "linker_target_resolution": {
                "defined_symbol": "sret_target",
                "target_symbol": args.object_symbol,
                "defined_symbol_virtual_address_hex": hex(linker_target_symbol["value"]),
                "target_symbol_virtual_address_hex": hex(target_symbol["value"]),
                "addresses_equal": linker_target_symbol["value"] == target_symbol["value"],
            },
            "target_comparison": {
                "original_object_file_offset_hex": hex(original_target_offset),
                "original_object_symbol_size_bytes": original_target_symbol["size"],
                "original_bytes_hex": original_target_bytes.hex(),
                "linked_executable_bytes_hex": target_bytes.hex(),
                "bytes_equal": target_bytes == original_target_bytes,
            },
            "trampoline_boundary_checklist": {
                "expected_exact_bytes_hex": EXPECTED_TRAMPOLINE_HEX,
                "observed_exact_bytes_hex": trampoline_bytes.hex(),
                "exact_encoding_match": trampoline_bytes.hex() == EXPECTED_TRAMPOLINE_HEX,
                "decoded_steps": [
                    "save target address in rbx across argument rearrangement",
                    "place result object pointer in rdi",
                    "shift ordinary inputs into rsi/rdx/rcx/r8/r9",
                    "place the sixth ordinary input as the first incoming stack qword",
                    "reserve sixteen bytes so the call boundary is sixteen-byte aligned",
                    "call the saved target indirectly",
                    "leave returned rax unmodified until trampoline return",
                ],
            },
            "honesty_boundary": [
                "bytes and symbol offsets are pinned",
                "adapter machine-code translation validation is not performed",
                "general SysV ABI validity is not established",
            ],
        }
        boundary_bytes = canonical_json_bytes(boundary)
        boundary_path = args.output_dir / f"{args.case_id}-boundary-artifact.json"
        boundary_path.write_bytes(boundary_bytes)

        shutil.copy2(adapter_executable, args.output_dir / f"{args.case_id}-adapter-executable")
        shutil.copy2(transformed_object, args.output_dir / f"{args.case_id}-transformed-program.o")

        timeout_ms = 30000
        invocations = []
        positive_rows = []
        for index, inputs in enumerate(invocation_inputs):
            config_bytes = build_config(inputs, leaf_count=args.leaf_count)
            completed, raw_result = execute_adapter(workdir, config_bytes, timeout_ms)
            config_name = f"{args.case_id}-positive-{index}-config.bin"
            result_name = f"{args.case_id}-positive-{index}-result.bin"
            (args.output_dir / config_name).write_bytes(config_bytes)
            if completed.returncode != 0 or raw_result is None:
                raise RuntimeError(f"positive adapter invocation {index} failed with exit {completed.returncode}")
            if completed.stdout or completed.stderr:
                raise RuntimeError(f"positive adapter invocation {index} wrote unexpected process-channel output")
            result = unpack_result(raw_result)
            if result.status != STATUS_SUCCESS or result.call_executed != 1 or result.capture_complete != 1:
                raise RuntimeError(f"positive adapter invocation {index} did not produce a successful complete capture")
            (args.output_dir / result_name).write_bytes(raw_result)
            object_size = result.object_size
            guard_before = result.guard_before
            guard_after = result.guard_after
            object_base = result.object_base
            controlled_regions = [
                {
                    "name": "before_guard",
                    "role": "guard_before",
                    "base_address": hex_address(object_base - guard_before),
                    "size_bytes": guard_before,
                },
                {
                    "name": "result_object",
                    "role": "result_object",
                    "base_address": hex_address(object_base),
                    "size_bytes": object_size,
                },
                {
                    "name": "after_guard",
                    "role": "guard_after",
                    "base_address": hex_address(object_base + object_size),
                    "size_bytes": guard_after,
                },
            ]
            invocations.append(
                {
                    "invocation_index": index,
                    "configuration_artifact_sha256": sha256_bytes(config_bytes),
                    "raw_output_artifact_sha256": sha256_bytes(raw_result),
                    "ordinary_input_leaf_bit_patterns_hex": qwords_hex(tuple(inputs), len(inputs)),
                    "object_base_address": hex_address(object_base),
                    "pre_call_object_hex": result.pre_object.hex(),
                    "post_return": {
                        "returned_pointer_address": hex_address(result.returned_pointer),
                        "capture_point": "immediately_after_call_before_result_consumption",
                        "post_call_object_hex": result.post_object.hex(),
                        "guard_before_post_hex": result.guard_before_bytes.hex(),
                        "guard_after_post_hex": result.guard_after_bytes.hex(),
                    },
                    "controlled_regions": controlled_regions,
                    "adapter_exit": "call_returned",
                }
            )
            positive_rows.append(
                {
                    "invocation_index": index,
                    "inputs": inputs,
                    "config_artifact": config_name,
                    "config_sha256": sha256_bytes(config_bytes),
                    "result_artifact": result_name,
                    "result_sha256": sha256_bytes(raw_result),
                    "exit_code": completed.returncode,
                }
            )

        negative_entries = []
        negative_controls = []
        base_inputs = invocation_inputs[0]
        negative_configurations = {
            "unaligned_object_base": build_config(base_inputs, leaf_count=args.leaf_count, fault=FAULT_VALUES["unaligned_object_base"]),
            "malformed_truncated_extent_config": build_config(
                base_inputs,
                leaf_count=args.leaf_count,
                object_size=args.leaf_count * 8 - 8,
                fault=FAULT_VALUES["malformed_truncated_extent_config"],
            ),
            "malformed_overlapping_region_config": build_config(
                base_inputs,
                leaf_count=args.leaf_count,
                object_offset=8,
                fault=FAULT_VALUES["malformed_overlapping_region_config"],
            ),
            "guard_byte_mismatch": build_config(base_inputs, leaf_count=args.leaf_count, fault=FAULT_VALUES["guard_byte_mismatch"]),
            "returned_pointer_mismatch": build_config(base_inputs, leaf_count=args.leaf_count, fault=FAULT_VALUES["returned_pointer_mismatch"]),
            "missing_post_return_capture": build_config(base_inputs, leaf_count=args.leaf_count, fault=FAULT_VALUES["missing_post_return_capture"]),
        }
        for fault_name in FAULT_IDS.values():
            config_bytes = negative_configurations[fault_name]
            completed, raw_result = execute_adapter(workdir, config_bytes, timeout_ms)
            config_name = f"{args.case_id}-negative-{fault_name}-config.bin"
            (args.output_dir / config_name).write_bytes(config_bytes)
            result_name = None
            result_sha256 = None
            call_executed = False
            if raw_result is not None:
                result_name = f"{args.case_id}-negative-{fault_name}-result.bin"
                (args.output_dir / result_name).write_bytes(raw_result)
                result_sha256 = sha256_bytes(raw_result)
                parsed = unpack_result(raw_result)
                call_executed = parsed.call_executed == 1
            pre_call = fault_name in {"unaligned_object_base", "malformed_truncated_extent_config", "malformed_overlapping_region_config"}
            expected_response = "reject_before_call" if pre_call else "reject_observation"
            expected_exit = 2 if pre_call else 3
            if completed.returncode != expected_exit:
                raise RuntimeError(f"negative control {fault_name} returned exit {completed.returncode}, expected {expected_exit}")
            if pre_call and raw_result is not None:
                raise RuntimeError(f"pre-call negative control {fault_name} unexpectedly emitted a result artifact")
            if not pre_call:
                if raw_result is None:
                    raise RuntimeError(f"post-call negative control {fault_name} did not emit a result artifact")
                if not call_executed:
                    raise RuntimeError(f"post-call negative control {fault_name} did not execute the target call")
            negative_controls.append(
                {
                    "control_id": f"negative-{fault_name}",
                    "injected_fault": fault_name,
                    "expected_adapter_response": expected_response,
                    "observed_adapter_response": expected_response,
                    "call_executed": call_executed,
                }
            )
            negative_entries.append(
                {
                    "injected_fault": fault_name,
                    "config_artifact": config_name,
                    "config_sha256": sha256_bytes(config_bytes),
                    "result_artifact": result_name,
                    "result_sha256": result_sha256,
                    "exit_code": completed.returncode,
                    "expected_exit_code": expected_exit,
                    "stdout_sha256": sha256_bytes(completed.stdout),
                    "stderr_sha256": sha256_bytes(completed.stderr),
                    "call_executed": call_executed,
                }
            )

        negative_summary = {
            "schema_version": "mumei.native-sret-negative-controls/v1",
            "scope": "controlled_adapter_negative_control_process_observations",
            "entries": negative_entries,
        }
        negative_summary_bytes = canonical_json_bytes(negative_summary)
        negative_summary_path = args.output_dir / f"{args.case_id}-negative-controls.json"
        negative_summary_path.write_bytes(negative_summary_bytes)

        record = {
            "schema_version": "mumei.native-sret-runtime-evidence/v1",
            "scope": "controlled_adapter_invocations_only/no_general_runtime_abi_or_semantic_proof",
            "artifact": {
                "build_id": args.build_id,
                "native_bundle_sha256": sha256_file(native_bundle_path),
                "source_artifact_sha256": sha256_file(args.source),
                "llvm_sha256": sha256_file(llvm_path),
                "object_sha256": sha256_file(object_path),
                "reproduced_executable_sha256": sha256_file(executable_path),
            },
            "function": {
                "atom_name": args.atom_name,
                "object_symbol": args.object_symbol,
                "result_leaf_count": args.leaf_count,
                "result_leaf_doubles": [False] * args.leaf_count,
                "ordinary_input_leaf_count": args.ordinary_input_count,
                "memory_input_region_count": 0,
                "object_size_bytes": args.leaf_count * 8,
                "hidden_pointer_register": "rdi",
                "return_pointer_register": "rax",
            },
            "adapter": {
                "adapter_id": "sret-controlled-adapter-v1",
                "adapter_source_artifact_sha256": sha256_bytes(source_bundle_bytes),
                "adapter_executable_sha256": sha256_bytes(adapter_bytes),
                "compiler": {
                    "name": "cc",
                    "version": compiler_version,
                    "target_triple": compiler_target,
                },
                "boundary_mechanism": "machine_level_call_trampoline",
                "boundary_decode_artifact_sha256": sha256_bytes(boundary_bytes),
                "allocation": {
                    "mechanism": "mmap_private_anonymous_readwrite",
                    "alignment_bytes": ALIGNMENT_BYTES,
                    "allocation_size_bytes": 64 + args.leaf_count * 8,
                    "object_offset_bytes": 32,
                    "guard_bytes_before": 32,
                    "guard_bytes_after": 32,
                    "guard_pattern_byte_hex": "c3",
                    "initialization_pattern_byte_hex": "a5",
                },
                "concurrency_control": "single_threaded_no_external_writer_by_construction",
                "capture_control": "adapter_does_not_write_result_object_after_call_before_capture",
            },
            "host": {"os": "linux", "arch": "x86_64", "family": "unix"},
            "invocation_envelope": {
                "argv": [],
                "stdin": "closed",
                "environment": "empty",
                "working_directory": "executable_directory",
                "timeout_ms": timeout_ms,
                "channel_cap_bytes": 65536,
                "channel_cap_enforcement": "stdout/stderr per-file RLIMIT_FSIZE plus post-exit extent validation",
            },
            "invocations": invocations,
            "negative_controls": negative_controls,
            "checks_performed": CHECKS_PERFORMED,
            "checks_not_performed": CHECKS_NOT_PERFORMED,
        }
        record_path = args.output_dir / f"{args.case_id}-runtime-evidence.json"
        write_json(record_path, record)

        measurement_summary = {
            "schema_version": "mumei.native-sret-measurement-summary/v1",
            "case_id": args.case_id,
            "record_sha256": sha256_file(record_path),
            "adapter_source_bundle_sha256": sha256_bytes(source_bundle_bytes),
            "boundary_artifact_sha256": sha256_bytes(boundary_bytes),
            "negative_controls_sha256": sha256_bytes(negative_summary_bytes),
            "positive_invocations": positive_rows,
        }
        write_json(args.output_dir / f"{args.case_id}-measurement-summary.json", measurement_summary)

        verification_errors = verify_record_artifacts(record_path, args.output_dir)
        if verification_errors:
            raise RuntimeError("generated evidence failed artifact re-verification")

    print(json.dumps({"record": str(record_path), "record_sha256": sha256_file(record_path)}, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
