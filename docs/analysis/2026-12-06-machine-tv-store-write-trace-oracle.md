# Machine-TV test-only store write trace oracle

This checks the restored-write risk in the [store-lift decision inputs](2026-12-06-machine-tv-store-lift-decision-inputs.md). A comparison of final bytes can accept even when an earlier write violated the allowed footprint. A separate trace check must account for each write, including writes that make no lasting change.

## Fixture and independent checks

Replay the pinned [#1701 call-boundary bytes](2026-12-06-machine-tv-call-boundary-frame-replay.md) to get callee entry RSP `0xff8`, caller buffer `[0x2000,0x2018)`, and protected frame `[0xf78,0x1000)`. Treat that caller interval as writable **only for this test**. The #1701 callee itself remains read-only.

Decode separate fixed x86-64 byte streams in test code: only `89 /r` with a signed displacement byte off RSI, sources EAX/ECX (four bytes) or RAX/RCX with REX.W (eight bytes), and a terminal RET. The oracle reads the opcode and records each store's instruction offset, effective address and width in execution order. It also updates sparse little-endian bytes by shifting the concrete register value. Neither this decoding nor the byte updates use the lifter or the #1697 reference. Effective-address overflow fails before a trace is returned; a wrapping store footprint is recorded for the negative control but never accepted.

Compare the trace with separately specified expectations, then check every half-open store interval for non-wrap, containment in the caller buffer, and disjointness from the protected frame. Compare the accepted traces and exact final bytes with the [#1697 byte-memory oracle](2026-12-06-machine-tv-write-effect-frame-oracle.md) using independently supplied write spans and values.

| Control | Check |
| --- | --- |
| Mixed-width in-bounds overlap, both orders | Accepted by both oracles; final bytes agree, and reversing store order changes the overlapping bytes. |
| Ends exactly at buffer end; no stores | Accepted; outside bytes are preserved. |
| Write past the end, then restore the old value | The intermediate state differs, but final bytes are identical and #1697's final-state-only check accepts. The trace rejects the first store. |
| One-byte straddle at either caller boundary or into the protected frame | Rejected: checking only the starting address would miss the upper-bound straddle. The frame and wrap controls inject RSI values outside the #1701 descriptor rather than claiming the read-only callee can reach them. |
| Claimed four-byte store for eight actual bytes, and vice versa | Rejected even though the actual stores preserve all outside bytes. |
| Wrong address, reordered stores, or omitted store | Rejected even with no outside byte modified. |
| 64-bit wrap | Rejected: the synthetic store touches both `u64::MAX` and zero. |
| Real caller-store bytes in the existing lifter | The test-only oracle accepts the in-bounds trace; production still returns `OutsideProfile`. |

## Scope and evidence

The straight-line byte interpreter does not model branches, loops, calls, stack writes, other register/addressing forms, other widths, atomics, concurrency, memory faults or ABI execution. It does not prove target reachability, pointer validity, alignment, writability, or equality of source, IR, and lifted machine post-states on all paths. Unsupported or truncated byte streams do not yield a trace. The oracle never runs the store instructions on the host.

The [evidence manifest](../evidence/machine-tv/2026-12-06-write-trace/MANIFEST.md) pins the full test and Clippy captures and the trace replay JSON. This is test-only evidence, not a production store model or a decision to lift stores. Admission is unchanged and PY02-D05 remains principled non-acceptance.
