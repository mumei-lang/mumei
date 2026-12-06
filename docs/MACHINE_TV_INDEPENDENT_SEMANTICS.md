# Machine-TV independent semantics pilot

This pilot is separate evidence from the Machine-TV CPU differential tests.

- **CPU differential testing** samples concrete states and compares the lifter's model with this host CPU. It is strong bug detection evidence, but not a mathematical proof over all inputs.
- **Independent semantics pilot** proves one narrow state transition with Z3 over symbolic 64-bit inputs. The reference transition is written separately from the lifter implementation.

## Current proved slice

Coverage is per form and observable, not per mnemonic. **Proved** means
Z3 refuted a difference between the lift and a separately written reference
for the stated symbolic inputs. **Finite-observed** means a hardware sample
or concrete fixture, not a symbolic proof. **Unmodeled** means the lifter
does not represent the observable. **Rejected** means the profile rejects
the form or a consumer that needs an unmodeled flag.

| Family | Proved | Finite-observed (selected additional forms) | Unmodeled | Rejected (examples) |
| --- | --- | --- | --- | --- |
| Integer ALU | q/l register add/sub, logical ops, inc/dec, neg/not; selected imm/reg forms; ADC/SBB q register and $-1 after cmp/add; IMUL q/l register low result, q three-operand $-3, one-operand signed/unsigned q product halves | register DIV/IDIV on nontrapping samples; selected additional immediates and stack-source ALU | multiplication/division flags; inc/dec carry propagation | adcl, mismatched sbbq source width, three-operand imull, divide traps |
| Flag consumers | CMP b/l/q and TEST b/l/q through SETcc (signed/unsigned/zero/sign for CMP, zero/sign for TEST); selected CMP/TEST→Jcc; signed CMOVl and unsigned CMOVq spot checks | additional conditions sampled in CPU fixtures | integer parity and auxiliary flags; shift condition state when both zero and nonzero counts are feasible | integer SETP, ADC after INC, SBB after IMUL, branch/set consumers that need unsupported flags |
| Width conversion | register MOVZBL/MOVSBL/MOVZBQ/MOVSBQ; CLTD/CQTO accumulator sign and high-register result | CLTD/CQTO also run against the CPU | — | memory source for byte extensions; destination width mismatch |
| Shift | SHL/SHR/SAR l/q: implicit 1, selected immediates (including masked zero), symbolic CL register result; modeled ZF for known nonzero count and preserved CF for known zero; SHLD/SHRD q and aliases: register results with selected immediates and symbolic CL | selected SARq/SHLDq CPU cases | CF/OF and other non-ZF flags after nonzero shifts; mixed-count shift flags | non-CL variable count, narrower double shifts, SETB after nonzero shift, SETE after unguarded CL shift |
| SIB input memory | scale-8 array element selection and coherence; non-8 fallback separation and distinct-address control (not a proof of the exact fallback address for each scale) | selected codegen/admission fixtures | caller-memory writes, overlap and byte-granular aliasing | misaligned/negative displacement, non-encodable scale, RSP index, input stores and width-variant input loads |

Instruction forms (AT&T source, destination order):

- `addq %rsi, %rdi`
- `subq %rsi, %rdi`
- `addl %esi, %edi`
- `subl %esi, %edi`
- `andq %rsi, %rdi`, `orq %rsi, %rdi`, `xorq %rsi, %rdi`
- `andl %esi, %edi`, `orl %esi, %edi`, `xorl %esi, %edi`
- `incq %rdi`, `decq %rdi`, `incl %edi`, `decl %edi`
- `cmpq %rsi, %rdi`, `cmpl %esi, %edi`
- `testq %rsi, %rdi`, `testl %esi, %edi`

For the flag-only forms the proved items are the operand capture (cmp keeps
left/right lazily in the flag state — operand order matters) or the
independently written bitwise AND (test), plus the property that no register
is written. cmp does not materialize CF/OF/SF/ZF in this flag model, so those
bits are excluded rather than proved.

The flag-consumption side is proved end to end through setcc chains:
`cmpq`/`cmpl`/`testq`/`testl` followed by `set<cc> %al` for the twelve
signed/unsigned/zero/sign condition suffixes (cmp) and the zero/sign
suffixes (test). The independent reference derives each condition from the
architectural flags — difference sign bit, subtraction overflow and unsigned
borrow — while the lifter shortcuts signed comparisons straight to `bvslt`/
`bvult`, so agreement is a genuine two's-complement theorem. The byte-write
semantics (`%al` preserves the upper 56 bits of `%rax`) are part of the
proved reference. jcc conditional branches are proved end to end through two-path chains:
`cmpq`/`cmpl`/`testq` producers followed by `j<cc>` splitting into taken
(movq $1) and not-taken (movq $0) paths. Each path's accumulated condition
must be logically equivalent to the independent architectural reference
(taken) or its negation (not-taken) — closing the chain through control
flow, exercising the same `condition_for_flags` formulation the setcc
proofs validate, via the branch-splitting machinery itself. Coverage: eight
cmpq suffixes (l/le/g/ge/e/ne/b/a), one cmpl width spot, testq e/ne.
Excluded honestly: nested/multi-branch path combinations, loop-carried
paths, and backward branches — path-composition proofs are future work.

Shift forms are proved for `shlq`/`shll`/`shrq`/`shrl`/`sarq`/`sarl` with
the architectural count-masking rule as the independent content: immediate
counts including wrap-around values (65&63=1, 33&31=1), the `%cl` variable
count quantified over the full 0..=255 range of the byte (masking equality
over the wrap region) and arithmetic-right-shift sign replication. A
masked-zero count preserves the operand-width value and incoming carry;
32-bit writes still clear the destination's upper half. For known nonzero
counts, ZF is proved and CF/OF are unmodeled. The width-conversion references
distinguish sign extension to 32 bits followed by a zero-extending write
from sign extension to 64 bits, and distinguish CLTD's EAX sign from CQTO's
RAX sign.
`negq` and `negl` prove result and overflow at the signed minimum; the 32-bit
form also proves carry for nonzero inputs. `notq`/`notl` use subtraction from
all-ones as the independent complement, and the `notl` chain checks that
an incoming carry survives. Multiplication results are proved for the
forms listed above; even where the lifter computes both product halves,
it does not model multiplication flags.

Immediate forms are proved for the ALU family with small-magnitude
constants: `addq/addl/subq/subl` (positive, negative and large-positive
immediates), `andq/orq/xorl`, `cmpq/cmpl`, `testq/testl`. The independent
reference writes the immediate as a constant of the arithmetic value.
Memory roundtrip forms are proved for `movq` store→load sequences over
red-zone frame slots: same-slot roundtrip, deeper-slot roundtrip, distinct
slots not aliasing, and last-write-wins overwrite ordering. The independent
reference is the architectural roundtrip axiom written without any of the
lifter's array machinery. Memory coherence and propagation are proved as well: two loads of one
unwritten slot agree (coherence axiom), and a store→load→store→load chain
preserves the value end to end.

Read-only input memory is proved for coherence (two loads of one address
agree), independence (distinct offsets are not aliased — proved as the
equality NOT being a theorem) and zero-displacement identity. Array-parameter
element reads are proved for the byte-scaling rule: displacement `8k` off the
array pointer register reads element `k` — the same term the IR encoding
selects — plus element independence and the non-pointer-base disconnect
(reads through other registers fall back to disconnected input memory, the
safe direction). Scaled-index (SIB) forms `disp(%base,%index,scale)` are
proved for scale 8: the element index is `index + displacement/8`, justified
by a standalone modular-ring distributivity theorem (byte-address composition
equals element-index composition in wrapping arithmetic, no division
involved), quantified over the fully symbolic index register including the
wrap-around region. Register-materialized constant indexes are proved
interchangeable with constant-displacement forms, and non-8 scales are proved
disconnected from array contents (they fall back to free input memory because
they are not element-aligned for every index value — the safe direction).

## Admitted SIB forms inventory

The input-memory operand parser admits exactly these forms; anything else is
fail-closed `unsupported_instruction`:

- displacement: a non-negative integer with `displacement % 8 == 0`
  (misaligned or negative displacements are rejected, not truncated);
- base: a 64-bit register other than `%rsp`;
- index (optional): a 64-bit register other than `%rsp` — the hardware SIB
  encoding uses the `%rsp` index slot to mean *no index*, so admitting it
  would misread the machine code;
- scale: one of 1, 2, 4, 8 — the only encodable values;
- array binding: for indexed forms, scale 8 *and* a base term identical to
  the array-parameter pointer term; non-indexed forms over that same
  pointer term bind by constant element index `displacement/8`. Everything
  else — non-8 scales, other base registers —
  reads the free byte-indexed input memory, disconnected from array
  contents (the safe direction: divergence can only degrade the comparison
  to `Different`, never to a wrong acceptance).

## Negative controls

The `sib_*` tests pin both directions of the boundary, so the positive
proofs cannot be vacuous and the admission boundary cannot silently widen:

- *misaligned displacement is fail-closed* — `movq 4(%rsi,%rcx,8)` and
  sibling forms reject rather than truncate the element index. This is the
  property the exactness of `index + displacement/8` relies on;
- *negative displacement is fail-closed* — underflowing element indexes
  are outside what the caller contract can bound;
- *`%rsp` index and unencodable scales (3, 16) are fail-closed*;
- *wrong-scale-interpretation is refuted* — the scale-8 read provably can
  differ from the byte-scaled misreading `select(index*8)`, and the
  displaced read can differ from the undivided-displacement misreading
  `select(index + 16)`. If the division or scaling were wrong, the
  positive equalities would not be theorems and these inequalities would
  lose their models;
- *byte-memory fallback is not confused with array contents* — scale
  1/2/4 reads are independent of the array store, and two fallback reads
  at distinct byte addresses are independent of each other;
- *base confusion is impossible by construction* — the array pointer in
  the *index* position does not bind the array (the base register carries
  the pointer);
- *the base binding is syntactic and pinned in both directions* — copying
  the pointer term into another register binds (sound: term identity
  implies value equality, pinned positively), while a merely value-equal
  term computed through an add/sub roundtrip does not bind (pinned as the
  conservative direction). Widening the binding beyond term identity would
  need aliasing analysis the lifter does not have.

Excluded honestly — probe-inventoried lifter profile boundaries: `movl`/
`movb` memory forms, indexed or unaligned or overlapping accesses,
positive displacements and memory-source ALU/cmp forms are all outside the
lifter profile (fail-closed `unsupported_instruction`). The unaligned/
overlap rejection is semantically meaningful: the lifter's aligned-qword
memory model cannot represent byte-granular aliasing, so it rejects rather
than mis-modeling. Width-variant and memory-source-arithmetic forms stay
unproved for the same reason. **Downstream impact**: array-parameter
acceptance in machine-TV is in place for read-only element reads — constant
and scaled-index addressing over the array pointer register, with the
element-indexed store binding proved above. Element writes, byte-granular
scales and multi-array modules remain outside the profile by design.

**Array memory modeling go/no-go evidence** (mumei#1652): the admitted SIB
forms are now pinned by independent semantics in both directions — positive
composition proofs and negative controls against scale/displacement/base
misreadings. What this establishes for the go/no-go decision: the lifter's
admission boundary is exact (fail-closed at misalignment, negative
displacement, unencodable forms) and the array binding is sound but
syntactic. The remaining gaps a caller-memory modeling decision must still
weigh: (a) the syntactic base binding means any value-equal recomputation
of the pointer — common in real codegen — silently degrades to `Different`
(safe but incomplete); (b) element *writes* to arrays are entirely outside
the profile, so any function mutating its array input is unverifiable by
machine-TV today; (c) Gap B of PY02-D05 (`sum` quantifier admission) still
blocks the array bench fixtures upstream of the lifter entirely. None of
these is a soundness hole; all are completeness ceilings. The evidence here
supports proceeding with caller-memory modeling scoping, not with widening
the admission boundary.

**Resolved boundary divergence**: the lifter originally parsed immediate
text as a full-width literal where the x86-64 encoding sign-extends imm32
(mumei#1532). The lifter now interprets 64-bit-operand immediates as imm32
sign-extended — with fail-closed rejection of values no imm32 encoding can
represent — matching hardware. `movabsq` keeps its full imm64 semantics.
The boundary cases (`addq`/`cmpq` with `$0x80000000`) are regression-pinned
proofs: the reference constant is the sign-extended value.

For the logical forms the proved items are the destination result and the
result-valued flag state; x86 clears CF/OF for logical forms but the lifter
does not model flag clearing, so those bits are excluded rather than proved.
For the inc/dec forms the proved items add OF; CF is unaffected by inc/dec
in hardware and stays unmodeled, so it is excluded as well.

Proved state items:

- destination register `%rdi` after execution;
- arithmetic result value used for flag modeling;
- carry flag (CF);
- overflow flag (OF).

Explicitly excluded state items:

- AF, PF and every flag other than CF/OF;
- memory contents, stack behavior, control flow and instruction bytes;
- every register other than the destination result item above;
- x86-64 forms other than the single register/register form;
- correctness of the CPU, assembler, disassembler, LLVM or Z3 itself.

The proofs live in `mumei-emit-llvm/src/machine_tv_cpu_differential.rs` as the
`*_register_form_matches_independent_reference_semantics` tests. For the 32-bit
forms the proved destination item is the result zero-extended into the 64-bit
register, matching the x86-64 write semantics. Although the proof
itself is symbolic Z3 reasoning, the test currently shares the CPU-differential
probe harness and therefore compiles only on x86-64 hosts. On another host it is
not executed and must not be reported as proved. An unsupported instruction or
an unmodeled flag is excluded rather than counted as proved.
