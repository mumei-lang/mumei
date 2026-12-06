# Machine-TV caller memory: design investigation

This is design work for v0.7.4 readiness, not an admission proposal.
The [Phase 4 decision in #1690](2026-12-06-machine-tv-array-memory-go-no-go.md)
still applies: investigate caller-owned memory without changing the
validator. The conditions below are not met, so PY02-D05 remains
principled non-acceptance. This report does not reopen that decision.

The [caller bounds and ABI investigation](2026-12-06-machine-tv-caller-bounds-abi.md)
pins the callee's descriptor register mapping and logical index guard
on a real read-only fixture. The caller/FFI contract, valid byte extent
and proof for all executed accesses remain outstanding.
The [alignment and frame-separation verification design](2026-12-06-machine-tv-caller-abi-alignment-frame-verification.md)
defines what evidence would discharge those two ABI assumptions.
The [test-only call-boundary replay](2026-12-06-machine-tv-call-boundary-frame-replay.md)
checks one direct leaf-call shape with both input and frame use.
It does not supply a caller contract or a general per-path proof.

## Proposed research slice

Start with one contiguous caller-owned buffer of i64 elements, one
invocation, and a fixed, small upper bound on modeled bytes. No other
pointer-derived region, pointer escape, external call, concurrency, or
volatile/atomic access is part of the first experiment. The source-to-ABI
mapping must explicitly say whether the buffer is read-only or has a
specified caller-visible write effect. Source array rebinding alone
does not define such an effect. Start with read-only oracle tests; model
a bounded write fixture only as a separate research step, not as a new
accepted instruction or contract.

| Gate | Required condition and verification | Evidence still missing |
| --- | --- | --- |
| Caller bounds and FFI | Define the target ABI, pointer/length pairing, valid readable or writable extent, lifetime and alignment. Separate trusted producer preconditions from checks an FFI boundary actually performs. Prove `len * 8`, buffer end and each access extent without modular overflow in the bounds calculation. For a nonempty access of width `w`, independently establish `0 <= offset <= extent` and `w <= extent - offset`. An empty range does not authorize dereferencing its pointer. | An end-to-end ABI contract and enforceable boundary policy, with first/last element, empty buffer, negative offset or length, excessive length, truncated byte extent and address-wrap rejection cases. `array_param_len_nonnegative` is not an FFI check. |
| Alias, overlap and wrap | Use an independent reference over byte positions: compose little-endian values from selected bytes; compare modular effective addresses to a wider checked range calculation before treating an address as in-bounds. Mathematically equal addresses must observe the same bytes, regardless of expression shape. If the reduced model represents only disjoint aligned cells, establish that reduction from the contract or reject; do not give overlapping regions separate memories by default. | Positive checks for equivalent addresses, partial overlap and mixed widths in the reference, and negative controls for dropped wrap, false disjointness and wrong byte order. The current qword-valued fallback keyed by byte address cannot justify general overlap or alias behavior. |
| Write effect frame | Define the pre/post observable caller memory, the writable subrange and access order. Compare the proposed transition with an independent byte-store oracle and establish the frame: at every address outside the allowed range, the post-state equals the pre-state. A bounded explicit buffer may be enumerated; preservation outside it needs a by-construction argument, not samples. Check store-then-load, repeated writes and overlap, and reject out-of-frame writes even if their final value would not change. | A source-level effect specification, proof of the frame and a replay that catches wrong store width, order and address. The current lifter rejects input-memory stores. |
| Bounded loop and `sum(k, ...)` | Justify a shared finite cap from a discharged precondition or checked guard. Compare the lifted loop and a bounded aggregate against a separately written finite fold, including empty range, last in-range iteration, over-cap rejection and the exact overflow semantics from source to machine. Reject an unproved cap or unmodeled obligation. No unbounded or recursive encoding and no omission of aggregate clauses. | The [test-only bounded loop and sum oracle](2026-12-06-machine-tv-bounded-loop-sum-oracle.md) compares a scalar loop and finite fold, with off-by-one and Int/BV controls. A caller-memory loop with a source aggregate and validated byte bounds on the same slice is still missing. Passing source verification is not proof of bundle or Machine-TV admission. |

The [test-only byte alias oracle](2026-12-06-machine-tv-byte-alias-oracle.md)
now provides concrete byte wrap, overlap, mixed-width and write-order
controls, and compares selected cases with the production read-only
models. This is partial evidence for the alias gate. It does not
discharge caller range or ABI checks, establish a source-visible write
frame, or supply bounded loop and fold evidence. PY02-D05 remains
principled non-acceptance.

Real-byte decoder replay is a separate prerequisite, not a replacement
for any gate. Use the same pinned target, compiler inputs and bytes when
mapping the selected fixture to its decoded access width and address
components. Keep synthetic unencodable cases separate from real encoded
rejections. Do not count a decode match as an alias, bounds or frame proof.
Check the byte-level oracle and effect comparison under the same
pre-state and caller assumptions; separate models for actually aliasing
addresses could make the frame check vacuous.

The [test-only write-effect frame oracle](2026-12-06-machine-tv-write-effect-frame-oracle.md)
now checks ordered byte traces, forbidden write footprints and
preservation outside a bounded concrete frame. The read-only model
agrees on the seeded entry cell and still rejects the caller store.
This supplies negative controls, not a source-visible write contract
or a frame proof for production candidate code.

## Evidence expected before a decision

Record the declared subset and rejection envelope before writing a
prototype. For each obligation, preserve the independent reference,
fixture and command, raw outcome and artifact SHA-256; distinguish
symbolic proofs, finite replay, and rejection tests. Require wrong
references to expose counterexamples and require rejected inputs to
fail closed. A solver timeout, unknown result, or missing evidence
does not discharge a gate. Only after all applicable gates have
evidence on the same proposed slice should an admission decision be
revisited. No benchmark claim or new measurement is made here.

## Decision provenance

[#1690](https://github.com/mumei-lang/mumei/pull/1690) squash merge:
`45b5f6eca5ec22ad03baf54c32444d3654d5919f`.

`patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`

| SHA-256 of raw patch | Bytes | Git blob SHA |
| --- | ---: | --- |
| `c4a44d635d3534398a1805d08c643f4da1b12cb9281c7b223162a2a8b8c7670a` | 7939 | `1b10dd76eda3b5c27b9a234e32d6243368fc1f78` |
