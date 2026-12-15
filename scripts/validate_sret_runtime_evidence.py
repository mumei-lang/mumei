"""Fail-closed validation for native memory-class/`sret` runtime evidence.

This validator checks the closed JSON representation and the internal consistency
of raw controlled-adapter measurements. It does not authenticate the producer,
verify the adapter implementation end to end, validate general SysV ABI or OS
runtime semantics, or promote the record to reusable Evidence/a certificate.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

import jsonschema

MAX_JSON_DOCUMENT_BYTES = 16 * 1024 * 1024


def reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key")
        result[key] = value
    return result


def reject_nonfinite_json_constant(_value: str) -> None:
    raise ValueError("non-finite JSON constant")


def strict_json_loads(text: str) -> object:
    return json.loads(text, object_pairs_hook=reject_duplicate_keys, parse_constant=reject_nonfinite_json_constant)


def strict_json_load_bytes(data: bytes, max_bytes: int = MAX_JSON_DOCUMENT_BYTES) -> object:
    if len(data) > max_bytes:
        raise ValueError("JSON document exceeds byte cap")
    return strict_json_loads(data.decode("utf-8"))


def strict_json_load_path(path: Path, max_bytes: int = MAX_JSON_DOCUMENT_BYTES) -> object:
    return strict_json_load_bytes(path.read_bytes(), max_bytes)


ROOT = Path(__file__).resolve().parents[1]
SCHEMA_PATH = ROOT / "schema" / "native-sret-runtime-evidence.schema.json"
SCHEMA = strict_json_load_path(SCHEMA_PATH)
VALIDATOR = jsonschema.Draft202012Validator(SCHEMA)
UINT64_MODULUS = 1 << 64

CHECKS_PERFORMED = {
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
}

CHECKS_NOT_PERFORMED = {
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
}

PRE_CALL_FAULTS = {
    "unaligned_object_base",
    "malformed_truncated_extent_config",
    "malformed_overlapping_region_config",
}
POST_CALL_FAULTS = {
    "guard_byte_mismatch",
    "returned_pointer_mismatch",
    "missing_post_return_capture",
}
ALL_FAULTS = PRE_CALL_FAULTS | POST_CALL_FAULTS


def fail(errors: list[str], path: str, message: str) -> None:
    errors.append(f"{path}: {message}")


def parse_address(value: str) -> int:
    return int(value, 16)


def repeated_byte(byte_hex: str, count: int) -> str:
    return byte_hex * count


def hex_len_bytes(value: str) -> int:
    return len(value) // 2


def validate_semantics(doc: dict) -> list[str]:
    errors: list[str] = []

    function = doc["function"]
    object_size = function["object_size_bytes"]
    leaf_count = function["result_leaf_count"]
    if len(function["result_leaf_doubles"]) != leaf_count:
        fail(errors, "function.result_leaf_doubles", "length must equal result_leaf_count")
    if object_size != leaf_count * 8:
        fail(errors, "function.object_size_bytes", "must equal result_leaf_count * 8")
    ordinary_input_count = function["ordinary_input_leaf_count"]

    adapter = doc["adapter"]
    allocation = adapter["allocation"]
    alignment = allocation["alignment_bytes"]
    if alignment & (alignment - 1):
        fail(errors, "adapter.allocation.alignment_bytes", "must be a power of two")

    guard_before_len = allocation["guard_bytes_before"]
    guard_after_len = allocation["guard_bytes_after"]
    object_offset = allocation["object_offset_bytes"]
    object_end_offset = object_offset + object_size
    if object_offset != guard_before_len:
        fail(errors, "adapter.allocation.object_offset_bytes", "must equal the before-guard extent for the exact contiguous v1 layout")
    if object_end_offset + guard_after_len != allocation["allocation_size_bytes"]:
        fail(errors, "adapter.allocation", "allocation size must exactly equal before-guard plus object plus after-guard")

    if set(doc["checks_performed"]) != CHECKS_PERFORMED:
        fail(errors, "checks_performed", "must exactly match the v1 controlled-adapter check set")
    if set(doc["checks_not_performed"]) != CHECKS_NOT_PERFORMED:
        fail(errors, "checks_not_performed", "must exactly match the v1 honesty boundary")

    invocation_indexes = [invocation["invocation_index"] for invocation in doc["invocations"]]
    if len(set(invocation_indexes)) != len(invocation_indexes):
        fail(errors, "invocations", "invocation_index values must be unique")

    init_byte = allocation["initialization_pattern_byte_hex"]
    guard_byte = allocation["guard_pattern_byte_hex"]
    if init_byte == "00":
        fail(errors, "adapter.allocation.initialization_pattern_byte_hex", "must be nonzero so missing writes are observable")
    if guard_byte == "00":
        fail(errors, "adapter.allocation.guard_pattern_byte_hex", "must be nonzero so zero writes outside the object are observable")
    if guard_byte == init_byte:
        fail(errors, "adapter.allocation", "guard and initialization patterns must be distinct")
    expected_object_pre = repeated_byte(init_byte, object_size)
    expected_guard_before = repeated_byte(guard_byte, guard_before_len)
    expected_guard_after = repeated_byte(guard_byte, guard_after_len)

    for index, invocation in enumerate(doc["invocations"]):
        path = f"invocations[{index}]"
        if len(invocation["ordinary_input_leaf_bit_patterns_hex"]) != ordinary_input_count:
            fail(errors, f"{path}.ordinary_input_leaf_bit_patterns_hex", "length must equal function.ordinary_input_leaf_count")
        object_base = parse_address(invocation["object_base_address"])
        if object_base == 0:
            fail(errors, f"{path}.object_base_address", "must be non-null")
        if object_base % alignment:
            fail(errors, f"{path}.object_base_address", "must satisfy the declared alignment")
        if object_base + object_size >= UINT64_MODULUS:
            fail(errors, f"{path}.object_base_address", "object end wraps the u64 address space")
        if object_base < object_offset:
            fail(errors, f"{path}.object_base_address", "derived allocation base underflows the u64 address space")
        else:
            allocation_base = object_base - object_offset
            if allocation_base + allocation["allocation_size_bytes"] >= UINT64_MODULUS:
                fail(errors, f"{path}.object_base_address", "derived allocation end wraps the u64 address space")
        if object_base < guard_before_len:
            fail(errors, f"{path}.object_base_address", "before-guard start underflows the u64 address space")

        if invocation["pre_call_object_hex"] != expected_object_pre:
            fail(errors, f"{path}.pre_call_object_hex", "must be the declared initialization pattern for the full object")
        post = invocation["post_return"]
        if hex_len_bytes(post["post_call_object_hex"]) != object_size:
            fail(errors, f"{path}.post_return.post_call_object_hex", "must capture exactly the result-object extent")
        if post["guard_before_post_hex"] != expected_guard_before:
            fail(errors, f"{path}.post_return.guard_before_post_hex", "before-guard bytes changed or are malformed")
        if post["guard_after_post_hex"] != expected_guard_after:
            fail(errors, f"{path}.post_return.guard_after_post_hex", "after-guard bytes changed or are malformed")
        if parse_address(post["returned_pointer_address"]) != object_base:
            fail(errors, f"{path}.post_return.returned_pointer_address", "must equal the result-object base")

        roles: dict[str, list[dict]] = {}
        ranges: list[tuple[int, int, str]] = []
        for region_index, region in enumerate(invocation["controlled_regions"]):
            roles.setdefault(region["role"], []).append(region)
            base = parse_address(region["base_address"])
            end = base + region["size_bytes"]
            if end >= UINT64_MODULUS:
                fail(errors, f"{path}.controlled_regions[{region_index}]", "region end wraps the u64 address space")
            ranges.append((base, end, region["name"]))
        for required_role in ("result_object", "guard_before", "guard_after"):
            if len(roles.get(required_role, [])) != 1:
                fail(errors, f"{path}.controlled_regions", f"must contain exactly one {required_role} region")
        memory_input_count = len(roles.get("input_object", []))
        if memory_input_count != function["memory_input_region_count"]:
            fail(errors, f"{path}.controlled_regions", "input_object region count must equal function.memory_input_region_count")

        if len(roles.get("result_object", [])) == 1:
            region = roles["result_object"][0]
            if parse_address(region["base_address"]) != object_base or region["size_bytes"] != object_size:
                fail(errors, f"{path}.controlled_regions", "result_object region must exactly match object base and extent")
        if len(roles.get("guard_before", [])) == 1:
            region = roles["guard_before"][0]
            if parse_address(region["base_address"]) != object_base - guard_before_len or region["size_bytes"] != guard_before_len:
                fail(errors, f"{path}.controlled_regions", "guard_before region must be adjacent to the object with the declared extent")
        if len(roles.get("guard_after", [])) == 1:
            region = roles["guard_after"][0]
            if parse_address(region["base_address"]) != object_base + object_size or region["size_bytes"] != guard_after_len:
                fail(errors, f"{path}.controlled_regions", "guard_after region must be adjacent to the object with the declared extent")

        ranges.sort()
        for region_index, ((_, left_end, _), (right_base, _, _)) in enumerate(zip(ranges, ranges[1:])):
            if left_end > right_base:
                fail(errors, f"{path}.controlled_regions", f"regions at sorted positions {region_index} and {region_index + 1} overlap")

    seen_faults: set[str] = set()
    for index, control in enumerate(doc["negative_controls"]):
        path = f"negative_controls[{index}]"
        fault = control["injected_fault"]
        seen_faults.add(fault)
        expected = "reject_before_call" if fault in PRE_CALL_FAULTS else "reject_observation"
        if control["expected_adapter_response"] != expected:
            fail(errors, f"{path}.expected_adapter_response", f"{fault} must expect {expected}")
        if control["observed_adapter_response"] != control["expected_adapter_response"]:
            fail(errors, f"{path}.observed_adapter_response", "must match the expected fail-closed response")
        if control["observed_adapter_response"] == "accepted":
            fail(errors, f"{path}.observed_adapter_response", "negative control must not be accepted")
        if control["expected_adapter_response"] == "reject_before_call" and control["call_executed"]:
            fail(errors, f"{path}.call_executed", "pre-call rejection must not execute the target call")
    missing = sorted(ALL_FAULTS - seen_faults)
    if missing:
        fail(errors, "negative_controls", "missing required fault kinds: " + ", ".join(missing))

    return errors


def validate_document(doc: dict) -> list[str]:
    errors = []
    for error in sorted(VALIDATOR.iter_errors(doc), key=lambda item: list(item.absolute_path)):
        location = "$" + "".join(
            f"[{part!r}]" if isinstance(part, int) else f".{part}"
            for part in error.absolute_path
        )
        errors.append(f"{location}: fails JSON Schema rule {error.validator!r}")
    if errors:
        return errors
    return validate_semantics(doc)


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print("usage: validate_sret_runtime_evidence.py <record.json>", file=sys.stderr)
        return 2
    path = Path(argv[1])
    try:
        doc = strict_json_load_path(path)
    except (OSError, UnicodeDecodeError, ValueError) as exc:
        print(f"invalid input: {exc.__class__.__name__}", file=sys.stderr)
        return 1
    if not isinstance(doc, dict):
        print("invalid input: top-level JSON value is not an object", file=sys.stderr)
        return 1
    errors = validate_document(doc)
    if errors:
        print("sret runtime evidence rejected:", file=sys.stderr)
        for error in errors:
            print(f"- {error}", file=sys.stderr)
        return 1
    print("sret runtime evidence representation and internal consistency validated")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
