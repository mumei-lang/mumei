# Machine-TV independent semantics pilot

This pilot is separate evidence from the Machine-TV CPU differential tests.

- **CPU differential testing** samples concrete states and compares the lifter's model with this host CPU. It is strong bug detection evidence, but not a mathematical proof over all inputs.
- **Independent semantics pilot** proves one narrow state transition with Z3 over symbolic 64-bit inputs. The reference transition is written separately from the lifter implementation.

## Current proved slice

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
over the wrap region), count-mask-zero leaving both value and flags
untouched, and arithmetic-right-shift sign replication. CF/OF for shifts
are unmodeled by the lifter and excluded; the proved flag item is the
zero-flag result value. Width-conversion forms `movzbq`/`movsbq` are proved with
the extension rules as independent content (upper bits always zero;
bit 8 replicating source bit 7). `negq` is proved for result and overflow
(overflow exactly at two's complement INT_MIN); `notq` is proved through
the arithmetic formulation of complement (subtraction from all-ones).
Multiplication result forms `imulq`/`imull` are proved for the destination
wiring (truncated product, 32-bit zero-extending write); multiplication
flags are unmodeled by the lifter — x86 CF/OF for imul depend on the upper
product half, which the lifter does not represent — and are excluded.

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
