# Machine-TV lifter memory profile expansion — design and probe inventory

Date: 2026-11-29. Status: design only — no implementation in this PR.

## Why

Array-parameter acceptance in machine-TV requires the lifter to read memory
through pointer arguments (`movq 8(%rdi), %rax` and similar). Today every
such form is outside the lifter profile, so array modeling is blocked on a
lifter-profile expansion decision — recorded in
`MACHINE_TV_INDEPENDENT_SEMANTICS.md`. This document fixes the design for
the minimal useful expansion before any implementation.

## Probe inventory (measured 2026-11-29, symbolic-probe harness)

Currently in-profile:

- `movq` store/load at **aligned negative displacements** off `%rsp`
  (`-8`, `-16`, `-24`, …) — red-zone frame slots, qword-granular
- store→load roundtrips, distinct-slot non-aliasing, last-write-wins,
  load-load coherence, store→load chains (all proved, #1534/#1535)

Currently outside the profile, with the exact rejection:

| form | rejection |
| --- | --- |
| `movl`/`movb` memory forms | `unsupported_instruction` |
| indexed addressing `(%rsp,%rsi,1)` | `unsupported_instruction` |
| unaligned displacement (`-1`, `-4` off `%rsp`) | `unsupported_instruction` |
| overlapping slots (store `-8`, load `-4`) | `unsupported_instruction` |
| positive displacement off `%rsp` (`8(%rsp)`) | `unsupported_instruction` |
| zero displacement `(%rsp)` | `frame_memory_bounds` |
| any non-`%rsp` base register (`(%rdi)`, `8(%rdi)`, `-8(%rdi)`, `(%rsi)`) | `unsupported_instruction` |
| stores through pointers (`movq %rsi, (%rdi)`) | `unsupported_instruction` |
| memory-source ALU/cmp forms (`addq -8(%rsp), %rdi`) | `unsupported_instruction` |

Two design facts the inventory confirms:

1. **Unaligned/overlap rejection is deliberate, not a gap**: the lifter's
   memory model is an aligned-qword array; byte-granular aliasing cannot be
   represented, so those forms are rejected fail-closed instead of being
   mis-modeled. Any expansion must preserve this discipline.
2. `%rsp`-relative and non-`%rsp` addressing fail for *different reasons*:
   the former is bounds-checked frame memory, the latter simply has no
   memory model at all.

## Target subset (minimal useful expansion)

Read-only loads through a pointer base register with a non-negative
constant displacement:

```
movq C(%rreg), %rdest    where C ∈ {0, 8, 16, …} small aligned constant
```

- **Read-only only**: stores through pointer registers stay outside the
  profile. Array parameters in the source-language model are immutable
  inputs during the function body; write access is not needed for array
  acceptance and would force a full mutable-memory model.
- **Aligned qword accesses only**: C must be a multiple of 8, matching the
  existing aligned-slot discipline. Byte- and dword-granular array access
  is a later, separate expansion.
- **Constant displacement only**: indexed/scaled addressing
  (`(%rreg,%ridx,8)`) stays outside — it is the natural *next* slice after
  this one, since real array indexing needs it, but it multiplies the
  aliasing surface and is deliberately deferred.
- **Non-overlapping by construction**: distinct aligned qword addresses
  cannot overlap, same as the frame model.

## Memory semantics design

1. **A second, read-only memory array** separate from `frame_memory`:
   conceptually `input_memory: Array<BV64, BV64>` mapping aligned qword
   addresses to qword values. It is a Z3 constant array (never written
   during the function), so the read-only axiom holds by construction —
   no write-consistency proof obligations arise.
2. **Address computation is 64-bit wrapping addition** of the base
   register value and the constant displacement, matching hardware.
3. **Separation assumption (explicit, honest)**: `input_memory` and
   `frame_memory` are modeled as disjoint regions. On the real machine
   caller memory and the callee red-zone frame never overlap for a
   well-formed caller; making them separate arrays is exactly the
   separation logic the compilation contract already assumes. This is an
   assumption the translation-validation result depends on, and it must
   be stated in the acceptance descriptor's checks_not_performed until a
   stronger model exists.
4. **Alignment of the base**: only the displacement alignment is checked
   statically. Base alignment is a property of the caller, not the
   instruction stream — it becomes part of the documented input contract
   (mumei-generated callers pass aligned array pointers), not a lifting
   precondition. Loads at misaligned concrete addresses therefore are not
   a lifter concern; they are excluded by the contract.
5. **No initialization constraints**: the array contents are free —
   verification quantifies over all input memory contents, which is
   exactly what array-parameter acceptance requires.

## Interaction with existing machinery

- The LLVM-side comparison must model the same input memory to make the
  TV judgment meaningful; that is array-modeling work proper, downstream
  of this lifter expansion.
- `checks_not_performed` honesty: until the separation assumption is
  discharged by construction, it belongs in the acceptance descriptor as
  an explicit unchecked item.
- Fail-closed behavior is preserved: forms outside the expanded subset
  (indexed, unaligned, overlapping, pointer stores, memory-source ALU)
  keep returning `unsupported_instruction`.

## Independent-semantics proof plan (follow-up implementation PR)

Extend the independent-reference proofs to pointer+constant-offset forms,
same structure as the existing 71 proofs:

1. **Load coherence through pointers**: two loads of `C(%rdi)` agree —
   the memory coherence axiom over input memory.
2. **Distinct offsets do not alias**: `(%rdi)` and `8(%rdi)` are
   independent cells — storing nothing, the values read are independent
   free memory contents; the provable content is coherence per address
   plus independence of the two reads (non-interference lemmas over the
   read-only array).
3. **Address arithmetic**: the effective address is base + displacement
   with 64-bit wraparound — probe an extreme base value pinning the
   wraparound semantics.
4. **Non-vacuity**: mutation controls as in every prior slice.
5. **Documented exclusions**: alignment-of-base assumption, separation
   assumption, and everything outside the target subset.

## Implementation sketch (separate PR, one concern per PR)

- Add `input_memory: Array<'ctx>` to `MachineState` alongside
  `frame_memory`, initialized as a fresh constant array.
- Extend the `movq` load dispatch: when the source operand is
  `C(%rreg)` with `rreg != %rsp`, C non-negative and a multiple of 8,
  read `input_memory[base + C]`.
- Keep every other memory form exactly as today.
- No stores, no indexed addressing, no width variants in the first
  implementation slice.

## Implementation status (landed)

The first implementation slice landed as specified above:

- `MachineState` carries `input_memory` as a separate read-only
  constant array; nothing ever stores into it, so read-only holds by
  construction.
- `movq C(%rreg), %rdest` loads with `rreg != %rsp`, C non-negative and
  a multiple of 8 read `input_memory[base + C]` with 64-bit wrapping
  address addition. Every other memory form keeps its existing
  fail-closed rejection.
- When any accepted function uses input memory, the acceptance
  descriptor surfaces the carried assumptions explicitly rather than
  silently: the register-convention string gains the
  `_input_memory_readonly_separated_base_aligned` suffix, and
  `checks_not_performed` gains `input_memory_frame_separation_validation`
  and `input_memory_base_alignment_validation` — the separation and
  alignment obligations are visible to consumers instead of being
  assumed without record.
- Independent-semantics proofs cover repeated-load coherence,
  distinct-offset independence (non-interference), and zero/explicit-zero
  displacement agreement, each with non-vacuity mutation controls (the
  independence proof was itself caught vacuous in review — it compared
  against an unwritten register — and now fails correctly under the
  aliasing mutation).
- Regression: all pre-existing machine-TV tests pass unchanged; input
  memory forms are signature-gated by operand shape, so no previously
  accepted object function changes admission.

Out of scope as designed: input-memory stores, indexed/scaled
addressing, width variants, memory-source ALU — all remain
`unsupported_instruction`.
