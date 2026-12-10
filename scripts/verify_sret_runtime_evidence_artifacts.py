"""Re-verify controlled memory-class/sret runtime evidence artifacts.

This verifier recomputes artifact digests, locates the pinned artifacts by those
digests, re-decodes binary adapter inputs/outputs, and compares them with the
JSON evidence record. It is intentionally fail-closed. It does not validate
adapter machine-code translation or general ABI/runtime semantics.
"""

from __future__ import annotations

import hashlib
import sys
from pathlib import Path

from sret_adapter_format import (
    FAULT_NONE,
    FAULT_VALUES,
    STATUS_SUCCESS,
    unpack_config,
    unpack_result,
)
from validate_sret_runtime_evidence import strict_json_load_bytes, strict_json_load_path, validate_document

PRE_CALL_FAULTS = {"unaligned_object_base", "malformed_truncated_extent_config", "malformed_overlapping_region_config"}
ALL_FAULTS = set(FAULT_VALUES)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def load_json(path: Path) -> object:
    return strict_json_load_path(path)


def hex_bytes(value: bytes) -> str:
    return value.hex()


def qword_hex(value: int) -> str:
    return f"{value:016x}"


def decode_hex_field(value: object) -> bytes | None:
    if not isinstance(value, str):
        return None
    try:
        return bytes.fromhex(value)
    except ValueError:
        return None


def parse_file_offset(value: object) -> int | None:
    if not isinstance(value, str):
        return None
    try:
        offset = int(value, 16)
    except ValueError:
        return None
    return offset if offset >= 0 else None


def slice_artifact_bytes(data: bytes, offset_value: object, size_value: object) -> bytes | None:
    offset = parse_file_offset(offset_value)
    if offset is None or not isinstance(size_value, int) or size_value <= 0:
        return None
    end = offset + size_value
    if end < offset or end > len(data):
        return None
    return data[offset:end]


def elf64_section_bytes(data: bytes, wanted_name: str) -> bytes | None:
    if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2 or data[5] != 1:
        return None
    import struct

    section_offset = struct.unpack_from("<Q", data, 0x28)[0]
    section_entry_size = struct.unpack_from("<H", data, 0x3A)[0]
    section_count = struct.unpack_from("<H", data, 0x3C)[0]
    string_index = struct.unpack_from("<H", data, 0x3E)[0]
    if section_entry_size < 64 or section_count == 0 or string_index >= section_count:
        return None
    if section_offset > len(data) or section_count > (len(data) - section_offset) // section_entry_size:
        return None

    def section(index: int) -> tuple[int, int, int, int, int] | None:
        start = section_offset + index * section_entry_size
        fields = struct.unpack_from("<IIQQQQIIQQ", data, start)
        name_offset, section_type, _flags, _address, offset, size = fields[:6]
        return name_offset, section_type, offset, size, fields[9]

    string_header = section(string_index)
    if string_header is None:
        return None
    _name, string_type, string_offset, string_size, _align = string_header
    if string_type == 8 or string_offset > len(data) or string_size > len(data) - string_offset:
        return None
    string_table = data[string_offset : string_offset + string_size]

    for index in range(section_count):
        header = section(index)
        if header is None:
            return None
        name_offset, section_type, offset, size, _align = header
        if name_offset >= len(string_table):
            continue
        end = string_table.find(b"\0", name_offset)
        if end < 0:
            continue
        if string_table[name_offset:end] != wanted_name.encode("ascii"):
            continue
        if section_type == 8:
            return b""
        if offset > len(data) or size > len(data) - offset:
            return None
        return data[offset : offset + size]
    return None


def verify_record_artifacts(record_path: Path, artifact_dir: Path) -> list[str]:
    errors: list[str] = []
    try:
        doc = load_json(record_path)
    except (OSError, UnicodeDecodeError, ValueError):
        return ["record: unreadable, non-strict, or invalid JSON"]

    representation_errors = validate_document(doc)
    if representation_errors:
        return [f"record representation: error {index + 1}" for index, _ in enumerate(representation_errors)]

    if not artifact_dir.is_dir():
        return ["artifact directory: missing"]

    digest_index: dict[str, list[Path]] = {}
    for path in sorted(item for item in artifact_dir.rglob("*") if item.is_file()):
        try:
            digest = sha256_bytes(path.read_bytes())
        except OSError:
            errors.append(f"artifact {path.name}: unreadable")
            continue
        digest_index.setdefault(digest, []).append(path)

    def locate(digest: str, label: str) -> tuple[Path, bytes] | None:
        matches = digest_index.get(digest, [])
        if not matches:
            errors.append(f"{label}: pinned artifact digest is absent")
            return None
        path = matches[0]
        try:
            return path, path.read_bytes()
        except OSError:
            errors.append(f"{label}: pinned artifact is unreadable")
            return None

    artifact = doc["artifact"]
    adapter = doc["adapter"]
    function = doc["function"]
    allocation = adapter["allocation"]

    for label, digest in (
        ("native bundle artifact", artifact["native_bundle_sha256"]),
        ("source artifact", artifact["source_artifact_sha256"]),
        ("LLVM artifact", artifact["llvm_sha256"]),
        ("object artifact", artifact["object_sha256"]),
        ("reproduced executable artifact", artifact["reproduced_executable_sha256"]),
        ("adapter source bundle", adapter["adapter_source_artifact_sha256"]),
        ("adapter executable", adapter["adapter_executable_sha256"]),
        ("boundary decode artifact", adapter["boundary_decode_artifact_sha256"]),
    ):
        locate(digest, label)

    native_item = locate(artifact["native_bundle_sha256"], "native bundle artifact")
    if native_item is not None:
        try:
            native_bundle = strict_json_load_bytes(native_item[1])
        except (UnicodeDecodeError, ValueError):
            native_bundle = None
            errors.append("native bundle artifact: invalid or non-strict JSON")
        if isinstance(native_bundle, dict):
            files = native_bundle.get("files", {})
            expected_file_digests = (
                ("llvm_ir", artifact["llvm_sha256"]),
                ("object", artifact["object_sha256"]),
                ("executable", artifact["reproduced_executable_sha256"]),
            )
            for file_key, expected_digest in expected_file_digests:
                observed = files.get(file_key, {}).get("sha256") if isinstance(files, dict) else None
                if observed != expected_digest:
                    errors.append(f"native bundle artifact: {file_key} digest does not match the record")
            source = native_bundle.get("source", {})
            if not isinstance(source, dict) or source.get("source_sha256") != artifact["source_artifact_sha256"]:
                errors.append("native bundle artifact: source digest does not match the record")

    source_item = locate(adapter["adapter_source_artifact_sha256"], "adapter source bundle")
    if source_item is not None:
        try:
            source_bundle = strict_json_load_bytes(source_item[1])
        except (UnicodeDecodeError, ValueError):
            source_bundle = None
            errors.append("adapter source bundle: invalid or non-strict JSON")
        if isinstance(source_bundle, dict):
            if source_bundle.get("compiler") != adapter["compiler"]:
                errors.append("adapter source bundle: compiler identity does not match the record")
            files = source_bundle.get("files", [])
            if not isinstance(files, list) or not files:
                errors.append("adapter source bundle: missing canonical file list")
            else:
                for index, entry in enumerate(files):
                    if not isinstance(entry, dict):
                        errors.append("adapter source bundle: malformed file entry")
                        continue
                    try:
                        embedded = bytes.fromhex(entry.get("bytes_hex", ""))
                    except ValueError:
                        errors.append("adapter source bundle: embedded source bytes are malformed")
                        continue
                    if sha256_bytes(embedded) != entry.get("sha256"):
                        errors.append(f"adapter source bundle: file entry {index} digest does not match embedded bytes")

    boundary_item = locate(adapter["boundary_decode_artifact_sha256"], "boundary decode artifact")
    boundary = None
    if boundary_item is not None:
        try:
            boundary = strict_json_load_bytes(boundary_item[1])
        except (UnicodeDecodeError, ValueError):
            errors.append("boundary decode artifact: invalid or non-strict JSON")
    if isinstance(boundary, dict):
        def boundary_object(key: str) -> dict:
            value = boundary.get(key, {})
            if not isinstance(value, dict):
                errors.append(f"boundary decode artifact: {key} is not an object")
                return {}
            return value

        executable = boundary_object("executable")
        executable_hex = executable.get("bytes_hex", "")
        try:
            embedded_executable = bytes.fromhex(executable_hex)
        except ValueError:
            embedded_executable = None
        if embedded_executable is None:
            errors.append("boundary decode artifact: embedded executable bytes are malformed")
        elif sha256_bytes(embedded_executable) != adapter["adapter_executable_sha256"]:
            errors.append("boundary decode artifact: embedded executable digest does not match the adapter pin")
        if executable.get("sha256") != adapter["adapter_executable_sha256"]:
            errors.append("boundary decode artifact: executable sha field does not match the adapter pin")
        elf_layout = boundary_object("elf_layout")
        if not elf_layout.get("sections") or not elf_layout.get("program_headers"):
            errors.append("boundary decode artifact: ELF section/program-header layout is incomplete")

        symbols = boundary_object("symbols")
        trampoline_info = symbols.get("sret_invoke6", {}) if isinstance(symbols, dict) else {}
        target_info = symbols.get(function["object_symbol"], {}) if isinstance(symbols, dict) else {}
        comparison = boundary_object("target_comparison")
        checklist = boundary_object("trampoline_boundary_checklist")

        trampoline_slice = None
        if embedded_executable is not None and isinstance(trampoline_info, dict):
            trampoline_slice = slice_artifact_bytes(
                embedded_executable,
                trampoline_info.get("file_offset_hex"),
                trampoline_info.get("size_bytes"),
            )
            if trampoline_slice is None:
                errors.append("boundary decode artifact: trampoline file offset/size is outside the embedded executable")
            else:
                for field, owner in (
                    (trampoline_info.get("bytes_hex"), "symbol byte field"),
                    (checklist.get("observed_exact_bytes_hex"), "observed exact encoding"),
                    (checklist.get("expected_exact_bytes_hex"), "expected exact encoding"),
                ):
                    decoded = decode_hex_field(field)
                    if decoded is None:
                        errors.append(f"boundary decode artifact: trampoline {owner} is malformed")
                    elif decoded != trampoline_slice:
                        errors.append(f"boundary decode artifact: trampoline {owner} does not match independently sliced executable bytes")

        target_slice = None
        if embedded_executable is not None and isinstance(target_info, dict):
            target_slice = slice_artifact_bytes(
                embedded_executable,
                target_info.get("file_offset_hex"),
                target_info.get("size_bytes"),
            )
            if target_slice is None:
                errors.append("boundary decode artifact: target file offset/size is outside the embedded executable")
            else:
                for field, owner in (
                    (target_info.get("bytes_hex"), "symbol byte field"),
                    (comparison.get("linked_executable_bytes_hex"), "linked executable comparison bytes"),
                ):
                    decoded = decode_hex_field(field)
                    if decoded is None:
                        errors.append(f"boundary decode artifact: target {owner} is malformed")
                    elif decoded != target_slice:
                        errors.append(f"boundary decode artifact: target {owner} does not match independently sliced executable bytes")

        original_item = locate(artifact["object_sha256"], "original object artifact")
        original_slice = None
        if original_item is not None:
            original_slice = slice_artifact_bytes(
                original_item[1],
                comparison.get("original_object_file_offset_hex"),
                comparison.get("original_object_symbol_size_bytes"),
            )
            if original_slice is None:
                errors.append("boundary decode artifact: original target file offset/size is outside the pinned original object")
            else:
                original_comparison_bytes = decode_hex_field(comparison.get("original_bytes_hex"))
                if original_comparison_bytes is None:
                    errors.append("boundary decode artifact: original comparison bytes are malformed")
                elif original_comparison_bytes != original_slice:
                    errors.append("boundary decode artifact: original comparison bytes do not match independently sliced object bytes")
        if trampoline_slice is not None:
            expected_trampoline = decode_hex_field(checklist.get("expected_exact_bytes_hex"))
            if expected_trampoline is not None and trampoline_slice != expected_trampoline:
                errors.append("boundary decode artifact: independently sliced trampoline bytes do not match the expected exact encoding")
        if target_slice is not None and original_slice is not None and target_slice != original_slice:
            errors.append("boundary decode artifact: independently sliced linked/original target bytes differ")

        original_object = boundary_object("original_object")
        if original_object.get("sha256") != artifact["object_sha256"]:
            errors.append("boundary decode artifact: original object digest does not match the record pin")
        transformed = boundary_object("transformed_object")
        if comparison.get("bytes_equal") is not True:
            errors.append("boundary decode artifact: linked target bytes do not match original object bytes")
        linker_resolution = boundary_object("linker_target_resolution")
        if linker_resolution.get("addresses_equal") is not True:
            errors.append("boundary decode artifact: linker-defined target does not resolve to the target symbol")
        if checklist.get("exact_encoding_match") is not True:
            errors.append("boundary decode artifact: trampoline exact encoding is not established")
        transformed_digest = transformed.get("sha256")
        transformed_item = None
        if isinstance(transformed_digest, str):
            transformed_item = locate(transformed_digest, "transformed object")
        else:
            errors.append("boundary decode artifact: transformed object digest missing")

        if original_item is not None and transformed_item is not None:
            original_text = elf64_section_bytes(original_item[1], ".text")
            transformed_text = elf64_section_bytes(transformed_item[1], ".text")
            if original_text is None or transformed_text is None:
                errors.append("boundary decode artifact: original/transformed object .text bytes cannot be re-decoded")
            else:
                if sha256_bytes(original_text) != original_object.get("text_sha256"):
                    errors.append("boundary decode artifact: original .text digest does not match independently decoded object bytes")
                if sha256_bytes(transformed_text) != transformed.get("text_sha256"):
                    errors.append("boundary decode artifact: transformed .text digest does not match independently decoded object bytes")
                if len(original_text) != original_object.get("text_size_bytes") or len(transformed_text) != transformed.get("text_size_bytes"):
                    errors.append("boundary decode artifact: .text size does not match independently decoded object bytes")
                if original_text != transformed_text or transformed.get("text_bytes_equal_original") is not True:
                    errors.append("boundary decode artifact: transformed object text equality is not established")
        elif transformed_item is None:
            errors.append("boundary decode artifact: transformed object bytes are unavailable for .text re-decoding")

    object_size = function["object_size_bytes"]
    ordinary_input_count = function["ordinary_input_leaf_count"]
    guard_before = allocation["guard_bytes_before"]
    guard_after = allocation["guard_bytes_after"]
    guard_byte = int(allocation["guard_pattern_byte_hex"], 16)
    init_byte = int(allocation["initialization_pattern_byte_hex"], 16)

    for index, invocation in enumerate(doc["invocations"]):
        label = f"invocation {index}"
        config_item = locate(invocation["configuration_artifact_sha256"], f"{label} configuration")
        result_item = locate(invocation["raw_output_artifact_sha256"], f"{label} raw output")
        if config_item is None or result_item is None:
            continue
        try:
            config = unpack_config(config_item[1])
        except ValueError:
            errors.append(f"{label}: configuration artifact does not decode")
            continue
        try:
            result = unpack_result(result_item[1])
        except ValueError:
            errors.append(f"{label}: raw output artifact does not decode")
            continue

        if config.leaf_count != function["result_leaf_count"] or config.object_size != object_size:
            errors.append(f"{label}: configuration object extent does not match the record")
        if config.input_count != ordinary_input_count or result.input_count != ordinary_input_count:
            errors.append(f"{label}: configuration or result input count does not match the record")
        if config.fault != FAULT_NONE:
            errors.append(f"{label}: positive invocation configuration carries a fault selector")
        if config.object_offset != allocation["object_offset_bytes"]:
            errors.append(f"{label}: configuration object offset does not match the record")
        if config.guard_before != guard_before or config.guard_after != guard_after:
            errors.append(f"{label}: configuration guard extents do not match the record")
        if config.guard_byte != guard_byte or config.init_byte != init_byte:
            errors.append(f"{label}: configuration guard or initialization pattern does not match the record")
        expected_inputs = [qword_hex(value) for value in config.inputs[:ordinary_input_count]]
        if expected_inputs != invocation["ordinary_input_leaf_bit_patterns_hex"]:
            errors.append(f"{label}: configuration input bit patterns do not match the record")
        if any(value != 0 for value in config.inputs[ordinary_input_count:]):
            errors.append(f"{label}: unused configuration input slots are nonzero")

        if result.status != STATUS_SUCCESS or result.call_executed != 1 or result.capture_complete != 1:
            errors.append(f"{label}: raw output is not a successful complete capture")
        if result.object_size != object_size or result.guard_before != guard_before or result.guard_after != guard_after:
            errors.append(f"{label}: raw output extents do not match the record")
        if result.object_base != int(invocation["object_base_address"], 16):
            errors.append(f"{label}: raw object base does not match the record")
        if result.returned_pointer != int(invocation["post_return"]["returned_pointer_address"], 16):
            errors.append(f"{label}: raw returned pointer does not match the record")
        if hex_bytes(result.pre_object) != invocation["pre_call_object_hex"]:
            errors.append(f"{label}: raw pre-call object bytes do not match the record")
        if hex_bytes(result.post_object) != invocation["post_return"]["post_call_object_hex"]:
            errors.append(f"{label}: raw post-call object bytes do not match the record")
        if hex_bytes(result.guard_before_bytes) != invocation["post_return"]["guard_before_post_hex"]:
            errors.append(f"{label}: raw before-guard bytes do not match the record")
        if hex_bytes(result.guard_after_bytes) != invocation["post_return"]["guard_after_post_hex"]:
            errors.append(f"{label}: raw after-guard bytes do not match the record")

    negative_summaries = sorted(artifact_dir.glob("*-negative-controls.json"))
    if len(negative_summaries) != 1:
        errors.append("negative controls summary: expected exactly one artifact")
    else:
        try:
            negative_summary = load_json(negative_summaries[0])
        except (OSError, UnicodeDecodeError, ValueError):
            negative_summary = None
            errors.append("negative controls summary: invalid or non-strict JSON")
        if isinstance(negative_summary, dict):
            entries = negative_summary.get("entries", [])
            faults = {entry.get("injected_fault") for entry in entries if isinstance(entry, dict)}
            if faults != ALL_FAULTS:
                errors.append("negative controls summary: fault coverage is incomplete or unknown")
            for entry in entries:
                if not isinstance(entry, dict):
                    errors.append("negative controls summary: malformed entry")
                    continue
                fault = entry.get("injected_fault")
                label = f"negative control {fault}"
                config_item = locate(entry.get("config_sha256", ""), f"{label} configuration")
                if config_item is None:
                    continue
                try:
                    config = unpack_config(config_item[1])
                except ValueError:
                    errors.append(f"{label}: configuration artifact does not decode")
                    continue
                expected_fault_value = FAULT_VALUES.get(fault)
                if expected_fault_value is None or config.fault != expected_fault_value:
                    errors.append(f"{label}: configuration fault selector does not match the entry")
                expected_exit = 2 if fault in PRE_CALL_FAULTS else 3
                if entry.get("exit_code") != expected_exit or entry.get("expected_exit_code") != expected_exit:
                    errors.append(f"{label}: process exit does not establish the expected rejection")
                result_digest = entry.get("result_sha256")
                if fault in PRE_CALL_FAULTS:
                    if result_digest is not None:
                        errors.append(f"{label}: pre-call rejection unexpectedly has a raw result")
                else:
                    if not isinstance(result_digest, str):
                        errors.append(f"{label}: post-call rejection lacks a raw result")
                        continue
                    result_item = locate(result_digest, f"{label} raw result")
                    if result_item is None:
                        continue
                    try:
                        result = unpack_result(result_item[1])
                    except ValueError:
                        errors.append(f"{label}: raw result does not decode")
                        continue
                    if result.call_executed != 1:
                        errors.append(f"{label}: post-call rejection did not execute the target")

    return errors


def main(argv: list[str]) -> int:
    if len(argv) not in (2, 3):
        print("usage: verify_sret_runtime_evidence_artifacts.py <record.json> [artifact-dir]", file=sys.stderr)
        return 2
    record_path = Path(argv[1])
    artifact_dir = Path(argv[2]) if len(argv) == 3 else record_path.parent
    errors = verify_record_artifacts(record_path, artifact_dir)
    if errors:
        print("sret runtime evidence artifacts rejected:", file=sys.stderr)
        for error in errors:
            print(f"- {error}", file=sys.stderr)
        return 1
    print("sret runtime evidence artifacts re-verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
