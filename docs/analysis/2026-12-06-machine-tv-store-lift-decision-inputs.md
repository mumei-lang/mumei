# Machine-TV caller-memory store lifting: decision inputs

Store lifting is deferred and remains prohibited in this work.
This note records what a future decision would require; it does
not propose an admission change or decide to enable stores.
PY02-D05 remains principled non-acceptance.

## Existing evidence and its limits

| Evidence | What it establishes | What it does not establish |
| --- | --- | --- |
| [#1696: Alias model limits](2026-12-06-machine-tv-alias-model-limits.md) | Missing wrap and partial-overlap coherence can conservatively reject in the existing read-only return-value comparison under the stated validity assumptions. | With writes, there is no established correspondence between updating a model key and updating every view of the affected physical bytes. |
| [#1697: Write-effect frame oracle](2026-12-06-machine-tv-write-effect-frame-oracle.md) | Independent ordered byte writes and both touched-byte and outside-frame preservation checks. The real-byte caller store remains rejected in production. | No production store transition, no comparison of observable post-states, and no proven writable borrow. |
| [#1698: Caller bounds and ABI](2026-12-06-machine-tv-caller-bounds-abi.md) | One read-only `read_at` object has the expected descriptor mapping and a signed guard. | Neither physical bounds nor ABI runtime semantics, base alignment, or stack separation follow from that observation. |
| [#1699: Bounded loop and sum oracle](2026-12-06-machine-tv-bounded-loop-sum-oracle.md) | A scalar loop agrees with an independent finite reference on the admitted source domain. | A caller-memory fold or an ordered loop of stores has not been checked on the same bounded slice; source verification is not admission of `sum`. |
| [#1700: ABI verification design](2026-12-06-machine-tv-caller-abi-alignment-frame-verification.md) | A method for combining byte replay, independent intervals and a caller contract. | No runtime contract or all-path proof on a writable object. |
| [Store write-trace oracle](2026-12-06-machine-tv-store-write-trace-oracle.md) and [pinned replay evidence](../evidence/machine-tv/2026-12-06-write-trace/MANIFEST.md) | Test-only replay records each store's address, width and order. On the #1701 fixture intervals it rejects transient outside writes even after exact restoration, one-byte straddles, wrong trace widths and wrap. The in-bounds cases agree with the #1697 final-byte reference. | No production store trace, writable-object/FFI contract, or all-path source/IR/machine effect comparison. This supplies a negative control for unobserved writes, not a basis for an enablement decision. |

The **unmerged PR-1 branch head**
[`7cfe6a82bf33761068d74f94c6de0a9947b43318`](https://github.com/mumei-lang/mumei/commit/7cfe6a82bf33761068d74f94c6de0a9947b43318)
replays 44 pinned bytes for a direct call and read-only leaf with both
an indexed caller read and a red-zone spill. At its supplied fixture
state, the replay derives RSP `0xff8` after CALL, SysV descriptor
registers `(3, 0x2000, 2)`, and disjoint intervals
`[0x2000,0x2018)` and `[0xf78,0x1000)`. The checked intervals
agree with byte enumeration, including boundary adjacency and
one-byte-overlap controls. The Machine-TV run records 286 passing
tests (raw log SHA-256
`269ff28123be6b71accff346b756288c6cbb65ff11c54a7fd11afb3120e35b01`).
This is a fixture replay, not execution of an FFI adapter, a proof
of writability, or a general frame-separation guarantee. The
callee's stack spill is not a caller-memory store.

The [#1706 merge](https://github.com/mumei-lang/mumei/commit/00dc647d9d512ddb03769d174e032dbbdea42172)
diff pin (`git diff --binary --full-index <merge>^1 <merge>`) is
SHA-256 `554eec71d32a2a56c4eb2255ba831017d8b9deb02f1f1321b98f83846600f0c5`,
46,292 bytes, Git blob SHA `285f6c9872b1d2b3a9299430267de125bfd6b6c0`.
The replay artifact pins are in the linked evidence manifest.

## False-acceptance risks to rule out

These are risks for a prospective store model, not defects asserted
in the current store-rejecting path.

- **Lost alias effects.** If a store updates one element key but a
  physically overlapping fallback load reads another store, the
  comparison could silently retain a stale value. Both sides must
  start from one byte-coherent state, then update all affected byte
  views in order. The read-only conservativeness argument is not a
  justification for an incoherent write transition.
- **Unobserved writes.** A return-value-only comparison cannot
  notice changed caller bytes. Final-state comparison alone also
  misses an out-of-frame write that is restored later, or a write
  that happens to store the old value. Check every touched byte as
  well as the observable post-state and preservation outside the
  authorized effect.
- **Invalid physical accesses.** A logical element index or total
  SMT array can hide bad descriptors, wrapped byte addresses, width
  crossing, writes without permission, or overlap with the frame.
  Check bounds, alignment, ownership and non-wrap before memory
  operations are interpreted as valid. Prove separation in a common
  address space instead of assuming separate arrays.
- **Omitted paths or obligations.** Dropping a feasible path with an
  unmodeled write, checking only a returned path, or accepting UNKNOWN
  can conceal a mismatch. Unsupported effects, insufficient loop
  bounds, omitted aggregate obligations, or incomplete path coverage
  must fail closed.

## Evidence required before reconsideration

Use the **same** pinned, bounded slice throughout. Require a source
contract that identifies initial memory, the authorized writable
byte range, the observable return and post-state, and any permitted
aliasing. Discharge the runtime/FFI contract for a live, initialized,
writable object with a checked, non-wrapping extent and appropriate
ownership; prove every executed access meets the bounds and
alignment, and show that protected frame bytes are disjoint on all
feasible paths. Constrain the candidate to a single specified effect;
unsupported aliases, calls, frame shapes and concurrent access stay
out unless explicitly modeled and independently justified.

Before any enablement review, require independent comparison of the
source, IR and machine interpretations with an ordered byte reference
on that slice. Equality must cover the return and observable
post-state; frame checking must also cover the trace and outside-byte
preservation. Include no-op and restored forbidden writes, overlapping
mixed widths and ordering, guard and width errors, wrap, and frame
overlap controls. Pin the compiled bytes and decoder results. If a
loop or `sum(k, ...)` matters to the effect, require independent
evidence on a checked finite domain or keep the form unsupported.
Document counterexamples and discharge the remaining gaps before
asking for an enablement decision. No single passing fixture, solver
timeout or UNKNOWN can satisfy these requirements.

The decision record should distinguish an observed counterexample
from missing evidence: a counterexample refutes the proposed slice;
a missing proof, unsupported shape, or inconclusive check leaves
that slice outside the profile. Only complete evidence on one slice
would warrant a separate review. That threshold is not met here.
