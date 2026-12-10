"""Binary format helpers for the controlled memory-class/sret adapter.

The format is intentionally small and fixed-endian so the adapter evidence can be
re-decoded without producer-specific tooling. It is evidence machinery only; it
does not validate adapter machine-code semantics.
"""

from __future__ import annotations

import struct
from dataclasses import dataclass

CONFIG_MAGIC = b"MSRTCFG1"
RESULT_MAGIC = b"MSRTRES1"
FORMAT_VERSION = 1
MAX_INPUTS = 6
ALIGNMENT_BYTES = 8

STATUS_SUCCESS = 0
STATUS_REJECT_BEFORE_CALL = 1
STATUS_REJECT_OBSERVATION = 2
STATUS_INTERNAL_ERROR = 3

FAULT_NONE = 0
FAULT_IDS = {
    1: "unaligned_object_base",
    2: "malformed_truncated_extent_config",
    3: "malformed_overlapping_region_config",
    4: "guard_byte_mismatch",
    5: "returned_pointer_mismatch",
    6: "missing_post_return_capture",
}
FAULT_VALUES = {name: value for value, name in FAULT_IDS.items()}

CONFIG_U64_FIELDS = (
    "version",
    "leaf_count",
    "object_size",
    "allocation_size",
    "object_offset",
    "guard_before",
    "guard_after",
    "guard_byte",
    "init_byte",
    "input_count",
    "fault",
)
RESULT_U64_FIELDS = (
    "version",
    "status",
    "call_executed",
    "object_base",
    "returned_pointer",
    "capture_complete",
    "object_size",
    "guard_before",
    "guard_after",
    "object_offset",
    "input_count",
)

CONFIG_FIXED_SIZE = len(CONFIG_MAGIC) + (len(CONFIG_U64_FIELDS) + MAX_INPUTS) * 8
RESULT_HEADER_SIZE = len(RESULT_MAGIC) + len(RESULT_U64_FIELDS) * 8


@dataclass(frozen=True)
class AdapterConfig:
    leaf_count: int
    object_size: int
    allocation_size: int
    object_offset: int
    guard_before: int
    guard_after: int
    guard_byte: int
    init_byte: int
    input_count: int
    fault: int
    inputs: tuple[int, ...]


@dataclass(frozen=True)
class AdapterResult:
    status: int
    call_executed: int
    object_base: int
    returned_pointer: int
    capture_complete: int
    object_size: int
    guard_before: int
    guard_after: int
    object_offset: int
    input_count: int
    pre_object: bytes
    post_object: bytes
    guard_before_bytes: bytes
    guard_after_bytes: bytes


def require_u64(value: int, name: str) -> int:
    if not isinstance(value, int) or value < 0 or value >= 1 << 64:
        raise ValueError(f"{name} is outside the u64 range")
    return value


def pack_config(config: AdapterConfig) -> bytes:
    inputs = tuple(require_u64(value, "input") for value in config.inputs)
    if len(inputs) != MAX_INPUTS:
        raise ValueError(f"exactly {MAX_INPUTS} input slots are required")
    values = [
        FORMAT_VERSION,
        config.leaf_count,
        config.object_size,
        config.allocation_size,
        config.object_offset,
        config.guard_before,
        config.guard_after,
        config.guard_byte,
        config.init_byte,
        config.input_count,
        config.fault,
    ]
    packed = bytearray(CONFIG_MAGIC)
    for name, value in zip(CONFIG_U64_FIELDS, values):
        packed.extend(struct.pack("<Q", require_u64(value, name)))
    for value in inputs:
        packed.extend(struct.pack("<Q", value))
    if len(packed) != CONFIG_FIXED_SIZE:
        raise AssertionError("config format size calculation drifted")
    return bytes(packed)


def unpack_config(data: bytes) -> AdapterConfig:
    if len(data) != CONFIG_FIXED_SIZE or not data.startswith(CONFIG_MAGIC):
        raise ValueError("invalid config artifact header or size")
    values = struct.unpack_from("<11Q", data, len(CONFIG_MAGIC))
    input_values = struct.unpack_from("<6Q", data, len(CONFIG_MAGIC) + 11 * 8)
    if values[0] != FORMAT_VERSION:
        raise ValueError("unsupported config format version")
    return AdapterConfig(
        leaf_count=values[1],
        object_size=values[2],
        allocation_size=values[3],
        object_offset=values[4],
        guard_before=values[5],
        guard_after=values[6],
        guard_byte=values[7],
        init_byte=values[8],
        input_count=values[9],
        fault=values[10],
        inputs=input_values,
    )


def unpack_result(data: bytes) -> AdapterResult:
    if len(data) < RESULT_HEADER_SIZE or not data.startswith(RESULT_MAGIC):
        raise ValueError("invalid result artifact header or size")
    values = struct.unpack_from("<11Q", data, len(RESULT_MAGIC))
    if values[0] != FORMAT_VERSION:
        raise ValueError("unsupported result format version")
    (
        _version,
        status,
        call_executed,
        object_base,
        returned_pointer,
        capture_complete,
        object_size,
        guard_before,
        guard_after,
        object_offset,
        input_count,
    ) = values
    offset = RESULT_HEADER_SIZE
    expected_size = offset + 2 * object_size + guard_before + guard_after
    if len(data) != expected_size:
        raise ValueError("result artifact size does not match its declared extents")
    pre_object = data[offset : offset + object_size]
    offset += object_size
    post_object = data[offset : offset + object_size]
    offset += object_size
    guard_before_bytes = data[offset : offset + guard_before]
    offset += guard_before
    guard_after_bytes = data[offset : offset + guard_after]
    return AdapterResult(
        status=status,
        call_executed=call_executed,
        object_base=object_base,
        returned_pointer=returned_pointer,
        capture_complete=capture_complete,
        object_size=object_size,
        guard_before=guard_before,
        guard_after=guard_after,
        object_offset=object_offset,
        input_count=input_count,
        pre_object=pre_object,
        post_object=post_object,
        guard_before_bytes=guard_before_bytes,
        guard_after_bytes=guard_after_bytes,
    )


def qwords_hex(values: tuple[int, ...] | list[int], count: int) -> list[str]:
    return [f"{value & ((1 << 64) - 1):016x}" for value in values[:count]]
