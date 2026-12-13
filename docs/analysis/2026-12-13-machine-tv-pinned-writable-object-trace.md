# Machine-TV: writable-object store trace on the controlled F0 pins

**Verdict:** `verified` for the bounded store-block replay and its comparison
with the captured bytes; general caller-memory store lift remains
`not_established`. No admission or policy change.

## Slice and digest pins

The test reuses the original controlled-adapter `PY03-D01` and `PY03-D06`
objects and their four positive binary config/result pairs each. No
recapture or recompilation substitutes for the original bytes. It checks
each artifact's SHA-256 before using its bytes:

- Both `program.o` files:
  `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855`.
- The source formula is transcribed from both `case.mm` files, pinned as
  `3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241`
  (`PY03-D01`) and
  `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f`
  (`PY03-D06`).
- The sixteen config/result file pins are the respective `positive-*-config.bin`
  and `positive-*-result.bin` rows in the
  [controlled-adapter manifest](../evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md),
  also enforced by the test. These are the same case/build pins used by the
  [F0 measurement](2026-12-10-machine-tv-f0-qword-store-measurement.md#7-digest-pins).

## What was checked

The common `transfer` store block consists of four ordered little-endian
qword stores at symbol offsets `0x5b, 0x5e, 0x62, 0x66` from
`%rdi, %rsi, %rdx, %rcx` to `%rax + {0,8,16,24}`, followed by
`retq` at `0x6a`. Inspection of the remaining pinned instructions
finds only register/control instructions and the incoming stack **load**:
both store-block entry paths converge at `0x5b`, and no other instruction
in the pinned function writes data memory. This is a static observation
about these bytes, not a general CFG or instruction-effects proof.

The existing store-trace oracle independently decodes every store in
that straight-line block, refusing unknown instructions, addressing forms
or incomplete streams. The byte map is initialized from the measured
pre-object bytes plus the two configured guard regions. The store inputs
come from the source transfer formula applied to the captured config,
not the measured post-state or the lifter. The caller base comes from
the capture; alignment, non-wrapping bounds and returned pointer equality
are checked. Replay checks the offset/address/width list against an
independent expected order and compares all 96 object/guard bytes with
the capture. The four writes cover the
object exactly once, so each store's payload is also checked by the
byte comparison. Captures are **not** dynamic instruction traces.

Synthetic controls reject duplicate, partial/mixed-width, and reordered
writes because the trace differs from the expected exact-cover sequence,
not because all overlapping writes are inherently forbidden. One-byte
straddles, address wrap, and writes that restore a guard or store its
existing value are rejected by the write footprint even when the claimed
trace includes them. Reordering disjoint stores, restoring a guard, and
storing its existing value leave the entire final byte map unchanged. The
fixed target block has no way to produce those controls: its widths,
offsets and order are fixed, and the controlled allocations are aligned
and non-wrapping. Other encodings (including SIB, RIP-relative and
register-only moves) and unseeded operands fail closed. None of the
controls is claimed as an observed defect.

```sh
cargo test -p mumei-emit-llvm --lib machine_tv
```

## Still missing

This replay is conditional on the store-block live-ins. It does not
independently execute the prefix, prove those live-ins over all feasible
paths, or establish source/IR/machine equivalence for arbitrary inputs.
It does not validate the adapter's machine semantics or general stack
separation, and outside preservation is compared only for the captured
guards. No memory-input aliases, arbitrary caller-owned writable regions,
or read-after-write executions are admitted. Stage 4 caller-memory store
lift and `PY02-D05` remain no-go.
