# Machine-TV caller ABI alignment and frame-separation verification

This is a design for the read-only caller-memory investigation, not an
admission change. The [caller bounds record](2026-12-06-machine-tv-caller-bounds-abi.md)
observes a SysV `{i64, ptr}` array descriptor and a signed index guard
on one accepted `read_at` object. Its Machine-TV result explicitly
leaves `abi_runtime_semantics`,
`input_memory_base_alignment_validation` and
`input_memory_frame_separation_validation` unchecked. Neither a
successful load on x86-64 nor a printed IR alignment proves the
caller's base was aligned or disjoint from the callee frame.

## Claim and verification conditions

Start with a pinned SysV x86-64 direct call, one live contiguous
read-only i64 buffer, one invocation, and a finite, separately
justified bound. Exclude dynamic stack allocation, untracked RSP
changes, calls out, sret/other pointer regions and unmodeled
concurrent or asynchronous access in this first slice. A wider
case needs a new frame and ownership argument, not reuse of this
claim. Do not change existing Machine-TV acceptance.

| Condition for the future slice | Evidence required |
| --- | --- |
| The caller passes the live allocation's base and true element count in the classified registers; the borrow remains readable and initialized through the call. | A trusted producer proof or a checked adapter using allocation/borrow metadata, replayed at the real call boundary. A raw FFI pointer and asserted length alone cannot establish object identity, extent or lifetime. |
| Nonempty buffers have an 8-byte-aligned base in the proposed i64 slice. Each executed access is within the checked byte extent and meets its required alignment. | Check the base against the actual ABI argument, independently compute every byte address and width from pinned code, then check `address % alignment == 0`. Derive alignment from the target, operation and source/IR contract, not the behavior of permissive x86 loads. Restrict the first slice to aligned i64 accesses; a base check alone is insufficient for arbitrary indexed addressing. |
| Caller bytes and all protected callee frame bytes are disjoint in the same address space and invocation. | Derive a conservative frame envelope on all feasible paths from the entry RSP and pinned instructions; use checked arithmetic on the half-open intervals before testing disjointness. Include the return-address slot, saved registers, spills, allocated locals and any red-zone bytes the verified slice reserves or uses. Include incoming argument slots if mapped as frame memory. Missing stack movement/width or possible overflow fails the check; do not infer frame disjointness from separate SMT arrays. |
| The ABI boundary supplies the same state used by the proof. | Establish target/calling convention and stack alignment separately from buffer alignment; validate the fixed caller/adapter path with admissible arguments. The callee entry RSP is after the CALL return-address push, not the wrapper's sampled stack pointer. Use a proved relation at the call site or enforce ownership of a region disjoint from the reserved stack envelope. |

For nonempty checked ranges `[base,end)` and `[f_lo,f_hi)`,
require `end <= f_lo || f_hi <= base`, or the same test against
each member of a conservative frame union. Half-open adjacency is
allowed; one byte of overlap is not. Reject unrepresentable ends
or wrapping stack-offset arithmetic, even if modular ranges look
disjoint. An empty caller range is vacuously disjoint, but grants no
access permission. An adapter must reject a bad descriptor before
entering the candidate, without attempting a dereference.

## Independent evidence plan

1. **Pin the call boundary and code.** Capture source, emitted caller
   and callee bytes, target and toolchain. Compare the actual argument
   registers and entry RSP with the ABI argument classifier. Decode
   the callee's instruction starts, memory widths, stack deltas and
   feasible paths. Show where guards dominate loads and where each
   frame interval comes from. Use a fixture with both an input read
   and modeled frame use; the existing `read_at` checkpoint only
   identifies a guard and register mapping.
2. **Check address relations independently.** For a small bounded
   fixture, enumerate touched byte positions in a common address
   space using the byte oracle, and compare against a separate
   widened-integer interval and alignment calculation. Use checked
   entry RSP offsets for stack positions, not model array keys.
   Test an aligned separated buffer, a base offset by one byte,
   an aligned base whose effective address is misaligned, exact
   boundary adjacency, one-byte and full overlap, a red-zone-only
   conflict, an empty range, and caller-end or frame underflow/
   overflow cases. Compare the result against the proof condition
   and require wrong interval/width/RSP calculations to disagree
   on at least one control.
3. **Discharge the producer assumption.** A native runtime or FFI
   adapter may use validated borrow/handle metadata for lifetime and
   object bounds, checked numeric tests for alignment/extent, and
   an independently justified stack reservation or a check tied to
   the actual call boundary for separation. Test rejected inputs at
   the descriptor boundary or in the oracle, not by executing
   fabricated pointers. Record any explicit trust in a producer
   contract and the exact runtime path to which it applies. A trace
   from one correctly aligned call is corroboration, not the proof.

For the eventual evidence gate, require each obligation to be proved
on all feasible paths on the **same** pinned slice, or reject it.
Report unknowns, unsupported frame shapes and missing caller evidence
as gaps. This document supplies a method, not the adapter, frame
extractor, quantified guarantee or new fixture. Caller bounds,
source-visible write effects and bounded loop/aggregate evidence
are still incomplete. PY02-D05 remains principled non-acceptance.

The referenced [#1698](https://github.com/mumei-lang/mumei/pull/1698)
squash merge is `9fa150f53e755861dba4d729f19a8a1e023db190`.
Its `git diff --binary --full-index <merge>^1 <merge>` patch is
9,723 bytes, SHA-256
`92a9d1ed53c3649295749542dc4c0015b0e25daa59c391da0b276613ec8d6f44`
and Git blob SHA `68fc6fb0abda9a05361a071a026caa5493bc3d00`.
The existing `read_at` replay JSON has SHA-256
`84de79fa460249ae995e2f9e819152966f8d888187a19706dabb7d17ddb7585b`;
its unchecked fields above are not test failures or guarantees.
