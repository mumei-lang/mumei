# Machine-TV: writable-object store trace on the controlled F0 pins

**Verdict:** `verified` for the bounded store-block replay and its comparison
with the captured bytes; general caller-memory store lift remains
`not_established`. No admission or policy change.

## Slice and digest pins

The test reuses the original controlled-adapter `PY03-D01` and `PY03-D06`
objects and their four positive binary config/result pairs each. No
recapture or recompilation substitutes for the original bytes. It checks
every input file against its SHA-256 before parsing it:

- Both `program.o` files:
  `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855`.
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
are checked. Replay compares the exact ordered offset/address/width list
and all 96 object/guard bytes with the capture. The four writes cover the
object exactly once, so each store's payload is also checked by the
byte comparison. Captures are **not** dynamic instruction traces.

Synthetic controls using the same store encodings reject duplicate and
partial/mixed-width stores, reordered trace entries, one-byte straddles,
wrap, and forbidden writes that restore a guard or store its existing
value. The last two leave the entire final byte map unchanged. The
fixed target block has no way to produce those controls: its widths,
offsets and order are fixed, and the controlled allocations are aligned
and non-wrapping. None of the controls is claimed as an observed defect.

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
