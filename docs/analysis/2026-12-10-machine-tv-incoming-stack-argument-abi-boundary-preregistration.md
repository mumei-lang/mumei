# Pre-registration: Machine-TV incoming stack-argument ABI frame boundary

- **Date**: 2026-12-10
- **Scope owner**: Machine-TV independent semantics double-check
- **Motivating evidence**: `mumei-demo` division/carry-chain measurement, where `stack_argument_outside_reference` accounted for 2 of 10 remaining unchecked instruction occurrences (`PY03-D01`, `PY03-D06`; one `movq 8(%rsp), %rdi` each)
- **Non-goals**: caller-memory store lift, memory-class/sret byte-content semantics, `PY02-D05` admission, any change to the default `disabled` independent-semantics mode, frame-memory divisors, ABI/runtime correctness validation, general SysV aggregate classification validation

## 1. Decision being pre-registered

Implement an independent read-only reference for qword incoming stack-argument loads when, and only when, the exact reference window below is established. This is a boundary double-check of the existing Machine-TV object profile. It is not a claim that the implementation validates the full SysV ABI.

The implementation is justified if it reduces `stack_argument_outside_reference` without reducing or hiding `store_lift_prohibited`. The expected corpus effect is therefore limited: the two incoming-argument load instructions may become checked, while the eight memory-class result stores in the same two functions must remain unchecked and required mode must still fail closed for `PY03-D01` and `PY03-D06`.

## 2. Exact reference window

### 2.1 Frame coordinates

At function entry, `%rsp` names the entry stack pointer. The qword at entry-relative byte offset `0` is the return-address slot and is never an argument. The lifter tracks a concrete byte delta `rsp_offset` from entry. For an instruction operand `N(%rsp)`, the entry-relative byte offset is:

```text
entry_offset = rsp_offset + N
```

A positive offset `8 * (n + 1)`, for zero-based `n`, names spilled argument leaf `n`. Offsets are concrete integers; indexed `%rsp` operands, `%rbp`-relative operands, symbolic stack pointers, and non-qword-aligned accesses are outside the reference.

### 2.2 Independent ABI leaf layout

The independent checker recomputes the spilled-leaf list from the source model in declaration order. It does not copy the production lifter's layout as truth.

For the current object profile:

1. A memory-class aggregate result inserts one hidden INTEGER `sret` pointer before the ordinary INTEGER argument leaves.
2. INTEGER leaves occupy `rdi, rsi, rdx, rcx, r8, r9` in that order after that shift. When those six register slots are exhausted, subsequent INTEGER leaves spill.
3. SSE leaves occupy `xmm0`–`xmm7` while available. When those eight register slots are exhausted, subsequent SSE leaves spill.
4. Spilled INTEGER and SSE leaves form one memory sequence in source declaration order. A leaf that fits in its own register class does not consume a memory slot merely because the other class has already overflowed.
5. A read-only array parameter is the existing `{i64 len, ptr}` pair and consumes two consecutive INTEGER register slots without consuming a source input leaf. If the pair cannot fit in registers, the signature is outside the object profile.
6. Scalar wide-integer parameters remain the existing profile's ordered 64-bit leaves; this boundary does not newly validate general C ABI alignment or aggregate classification.

The first spilled leaf is at entry-relative `+8`, the second at `+16`, and so on.

### 2.3 Admitted instruction shape

The initial implementation admits only:

```text
movq N(%rsp), %r64
```

where `entry_offset` is positive, qword aligned, and inside the independently recomputed spilled-leaf list, and the leaf class is INTEGER. The destination may not be `%rsp`. The reference after-state is the before-state except that the destination register is replaced by the exact symbolic qword seed for that ABI leaf. Flags, all other registers, XMM state, stack slots, input memory, frame memory, `sret` state, path state, and `rsp_offset` are unchanged.

### 2.4 Independence mechanism

The boundary observer supplies independent fresh symbolic seeds for the independently recomputed spilled leaves. It compares the production lifter's reported spill layout with that independent recomputation. Any mismatch fails the whole boundary input closed as `stack_layout_outside_reference`. When the layouts match, the observer substitutes the independent seeds into the mutable argument vector before lifting, so the reference is not trusting production's choice of stack-argument values.

The reference still reads production lifter states only as the states being checked. It does not call production operand-resolution helpers to define the expected state.

## 3. Explicit negative conditions

The following remain unchecked rather than approximated:

- any write or write-back to entry-relative offset `>= 0` (the incoming return-address/argument area is read-only in the Machine-TV profile)
- offset `0`, because it is the return-address slot
- positive offsets outside the independently recomputed spill list
- non-qword-aligned or non-positive incoming offsets
- non-qword loads/stores, indexed `%rsp` memory operands, `%rbp`-relative memory, unknown or misaligned tracked `%rsp`
- an INTEGER-class instruction reading an SSE-class spilled leaf, and all SSE memory forms for now
- memory-source ALU forms (`addq`/`subq`/`imulq`/`andq`/`orq`/`xorq`/`cmpq`/`testq`), vectorized argument forwarding, and `pushq` forwarding through memory; these are separate instruction-family expansions, not part of the minimal load boundary
- overlapping ownership, mutation, or post-return byte-content claims about caller memory

Because no write is admitted, aliasing cannot change a read within the admitted window. No post-return observability claim is introduced: this slice establishes only the callee's local read of an input argument under the existing read-only Machine-TV convention. Any future write support or memory-class result-byte comparison requires a separate ownership/aliasing/post-return pre-registration.

## 4. Prologue, epilogue, calls, and liveness

The reference uses the lifter's concrete `rsp_offset` at the instruction boundary, so pushes, pops, and frame allocation/deallocation before the load do not change the ABI mapping: the computation is always entry-relative. The load itself does not modify `rsp`. If `rsp` is unknown, misaligned, or indexed, the instruction is unchecked. Return-boundary restoration, callee-saved registers, call cleanup, and dead-slot behavior remain governed by their existing independent forms.

A call does not redefine incoming argument values in this profile. This is a bounded profile assumption already used by production Machine-TV, not a proof that arbitrary machine code respects the SysV ABI. Functions that mutate caller memory or otherwise violate the read-only convention remain outside the admitted window.

## 5. Acceptance criteria

Implementation may proceed only with all of the following:

1. no change to default `disabled` mode;
2. no caller-memory store lift and no reduction/relabeling of the eight existing `store_lift_prohibited` occurrences;
3. no `PY02-D05` admission;
4. structural positive tests for direct, displaced-after-frame-adjustment, multiple-slot, hidden-sret-shifted, and repeated reads;
5. negative tests for out-of-range, misaligned, zero/negative offsets, writes, indexed/unknown stack operands, class mismatch where representable, and tampered destination values;
6. benchmark/evidence recomputation from raw artifacts.

Expected evidence outcome if the implementation is correct:

| Metric | Before | Expected after |
|---|---:|---:|
| checked instructions | 1163 | 1165 |
| unchecked instructions | 10 | 8 |
| `stack_argument_outside_reference` occurrences | 2 | 0 |
| `store_lift_prohibited` occurrences | 8 | 8 |
| advisory pass / mismatch | 58/58 / 0 | 58/58 / 0 |
| required pass | 56/58 | 56/58 |
| functions `checked_all` | 181/183 | 181/183 |

The last two rows do not improve because the same `transfer` functions still contain memory-class result stores. Any report claiming otherwise would violate this pre-registration.

## 6. Deferred decision points

1. Memory-source ALU and vector forwarding over incoming slots: implement only as a separately reviewed instruction-family expansion using the same ABI layout oracle.
2. Memory-class/sret byte-content semantics: requires ownership, initialization, aliasing, overlap, and post-return observability design.
3. Frame-memory divisors: deferred until the frame ownership model exists.
4. Full SysV ABI validation: outside Machine-TV's bounded object-profile evidence model.
