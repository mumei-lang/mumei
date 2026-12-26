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

A [Stage 1 CI gate](analysis/2026-12-08-machine-tv-independent-semantics-production-plan.md)
also proves per-instruction agreement with the independent reference for
all 107 pinned [LLVM 17 replay](analysis/2026-12-06-machine-tv-real-byte-decode-replay.md)
records, including all five families below and the three terminating returns.
Each record has a deliberately wrong reference control. The x86-64 CI gate
has six proof tests (one per family plus returns) and one coverage test.
It checks the modeled register, flag, guard, and read-only load observables,
not the entire replay section as one program. In particular, the gate does
not prove AF/PF or multiply flags, unmodeled shift flags, or carry
propagation through INC/DEC. It does not affect production verdicts.
A [separate scale-1 replay](analysis/2026-12-06-machine-tv-scale-one-sib-normalization.md)
proves the compiled fixture's load agrees with an independently written
byte-address reference and with the explicit `,1` spelling. LLVM's
two-field indexed operand is interpreted as scale 1 under the same
input-memory restrictions.

### Stage 3 production double-check (opt-in)

`recheck-machine-tv --independent-semantics advisory|required` also checks
these forms (see the [production plan](analysis/2026-12-08-machine-tv-independent-semantics-production-plan.md)):

| Family (`checked_forms` key) | Checked against the independent reference | Explicitly unchecked (reason) |
| --- | --- | --- |
| `sib_address` | `leaq disp(%base,%index,scale)`, scale 1/2/4/8: `base + index*scale + disp` mod 2^64, flags unchanged | `leal` (`operand_width_outside_reference`), other scales (`unsupported_operand`) |
| `read_only_sib` | scale-8 element reads also for an array parameter after scalar parameters | narrow or extending loads (`mixed_width_load_outside_reference`), negative or non-qword-aligned displacements (`negative_displacement_outside_reference`, `misaligned_displacement_outside_reference`) |
| `frame` | `pushq`/`popq`, `addq`/`subq $imm, %rsp` (result and flags), `movq` to and from `N(%rsp)` slots including the leaf red zone; a `popq` releasing an outgoing stack argument must yield an unknown value, since the callee may overwrite it; qword `movq` reads of valid INTEGER incoming stack-argument slots use an independently recomputed SysV spill layout and independent symbolic argument seeds | non-qword slot access, indexed `%rsp` operands, `%rbp`-relative memory, memory-source ALU on a slot, writes to incoming stack arguments, out-of-range/misaligned incoming slots, SSE-class incoming slots, sret buffers |
| division boundary (reported under `integer_alu`) | register `idivq`, `divq` and `divl` on their architecturally defined non-trapping domain: quotient/remainder in `rax`/`rdx`, other registers, memory, stack shape and sret state unchanged, flags unknown; signed wide dividends may be refined to the narrower signed recurrence only after the reference proves `rdx` is exactly the sign extension of `rax` under the source/path assumptions, unsigned `divq` may use the narrow recurrence only after `rdx == 0` is proved, and `divl` may use the positive signed 64-bit recurrence only after zero-extension of the 32-bit operands is proved. `idivq`/`divq` also admit a read-only qword input-memory divisor in the same non-negative aligned SIB subset as explicit input loads, including array-parameter element divisors | memory divisors outside that input-memory subset, `divl` memory divisors, other widths, and trapping/overflowing executions (`memory_operand_outside_reference`, `unsupported_operand`, `operand_width_outside_reference`, or fail-closed division safety) |
| `call_boundary` | direct scalar INTEGER `callq`: independent argument binding in `%rdi`, `%rsi`, `%rdx`, `%rcx`, `%r8`, `%r9`, then qword stack slots; one result leaf in `%rax`; callee-saved GPRs and caller `%rsp` preserved, flags clobbered, volatile non-result GPRs and XMM registers not retained, outgoing argument slots invalidated, other caller slots and input memory unchanged | indirect (`indirect_call_outside_reference`), sret (`sret_call_outside_reference`), SSE (`sse_call_outside_reference`), indexed frames (`indexed_frame_outside_reference`), other argument/result shapes (`call_shape_outside_reference`) |
| `return` | scalar integer/f64/i128 returns, register-resident aggregate leaf order (`rax`/`rdx`/`rcx`, `xmm0`/`xmm1`), memory-class (`sret`) leaf count/width, and on every lifted path callee-saved registers and `%rsp` back at their entry values with an empty stack | return shapes outside those classes (`return_shape_outside_reference`); functions without a source model (`boundary_model_unavailable`) |
| `sret_byte_content` | only the pre-registered F0 exact-cover qword-store lane: memory-class qword-only `sret` results with 4–16 leaves, no calls or tail calls, no result-object reads, aligned little-endian qword stores at exact leaf displacements, semantic base equality with the independent hidden pointer, exact-once leaf coverage on every lifted path, and `%rax` equal to that pointer at every `retq` | mixed-width/SSE leaves, calls/tail calls, no-`retq` exits, memory reads, duplicate/missing/out-of-range/unaligned/indexed/non-qword stores, unproven store bases, and wrong return pointers fail closed |
| `control_flow` | direct unconditional `jmp`/`jmpq`: exactly one successor state, no invented path condition, registers and incoming flags preserved | indirect jumps (`indirect_jump_outside_reference`), out-of-window targets or targets inside the reconstructed producer prefix (`branch_target_layout_outside_reference`) |

Frame, call, division and return forms only have meaning relative to the real
stack, so the whole function is lifted once more in a fresh Z3 context
and each lifted before/after state pair is compared with an expected
after-state computed from the x86-64 and SysV definitions. Only lifter
state is read, not lifter helpers. Incoming spill positions and values are
not trusted from the lifter either: the boundary recomputes the SysV spill
layout from the source signature, substitutes independently created symbolic
seeds for those leaves before lifting, and fails closed if the lifter's
layout differs. The comparison covers registers,
flags, the stack and frame slots, caller memory and the path condition;
a lifted visit whose after-state is not observed is reported as
`unpaired_lifted_state`, never skipped. For each direct scalar INTEGER call,
the boundary resolves the next source site from the pre-call cursor, path
guard and relocated callee. Guard selection requires a satisfiable lifted
path without assuming source preconditions or array-length constraints.
A visit excluded by those constraints still gets the same ABI checks.
For each appended equality obligation the checker
compares the source and machine operands separately against the source
argument leaf and the independently selected ABI location. Equivalent
Boolean outcomes alone do not establish that the operands match.
Post-call `%rax` is compared with the source site's symbolic result even
when the caller discards it. Spilled qwords start at the caller's current
`%rsp` and increase by eight bytes (`8(%rsp)`, `16(%rsp)`, and so on at
callee entry, above the return address). The post-call state is after the
callee returns, before caller cleanup, so it has the same `%rsp` as the
pre-call state. This is a symbolic ABI check, not execution of the callee
or a proof that the argument obligations hold.
An unresolved guard, absent source site (including compiler/runtime calls
without a source counterpart), or unavailable stack qword is unchecked, not
inferred from the lifter's output. Indirect calls, missing/invalid call
relocations and unsupported stack locations may be rejected by the lifter
before a before/after pair exists; these paths cannot yield a checked CALL.
Frame-pointer-relative stack memory remains `frame_memory_outside_reference`.
Tail jumps do not enter this direct-`callq` boundary. A true void call has no
source result leaf in this profile; the IR call-signature gate also excludes
it. An ignored scalar result is not void, and a void-shaped sret lowering
still represents a source result but follows the excluded sret ABI. The C
entry wrapper uses a separately constructed synthetic one-call contract
in the independent checker, so its `pushq`/`callq`/`popq`/
`retq` sequence is checked by the same boundary semantics rather than
reported as missing a model. Stores outside the pinned F0 exact-cover
qword-store lane stay `store_lift_prohibited`; the default `disabled` mode
does not run any of this.

The [Stage 4 decision record](analysis/2026-12-13-machine-tv-stage4-go-no-go-record.md)
keeps general caller-memory store lift and PY02-D05 admission on hold;
it does not change the pinned F0 exception. The controlled write trace
and bounded fold are evidence for their pinned slices, not for arbitrary
caller memory or native aggregate admission.
Scale-1/2/4 array-load binding remains deferred; effective-address
checks are not array-element binding.

Conditional-jump flag producers now include the straight-line arithmetic,
logical, increment/decrement, negation and supported shift forms in addition
to `cmp`/`test`. The independent window includes the whole straight-line
producer prefix and reconstructs both register writes and flag state, so a
flag-preserving move between a mutating producer and its consumer is not
treated as a no-op. Carry-consuming `adc`/`sbb` and immediate masked-zero shifts are
also reconstructed when the backward scan reaches an earlier producer the
reference can evaluate without incoming flags; the chain is exact because
the lifter window and reference both execute every intermediate instruction.
Chains crossing control-flow joins, chains without such an independent
anchor, and carry propagation through `inc`/`dec` remain explicitly
unchecked.

| Family | Proved | Finite-observed (selected additional forms) | Unmodeled | Rejected (examples) |
| --- | --- | --- | --- | --- |
| Integer ALU | q/l register add/sub, logical ops, inc/dec, neg/not; selected imm/reg forms; ADC/SBB q/l register and selected immediates after cmp/add; IMUL q/l register low result, q three-operand $-3, one-operand IMULq/MULq width and product-half wiring | register DIV/IDIV on nontrapping samples; selected additional immediates and stack-source ALU | multiplication/division flags; inc/dec carry propagation | mismatched sbbq source width, three-operand imull, divide traps |
| Flag consumers | CMP/TEST→SETcc (suffixes by width below); selected CMP/TEST→Jcc; register `cmovll` and `cmovbq` | additional conditions sampled in CPU fixtures | integer parity and auxiliary flags; shift condition state when both zero and nonzero counts are feasible | integer SETP, ADC after INC, SBB after IMUL, branch/set consumers that need unsupported flags |
| Width conversion | register MOVZBL/MOVSBL/MOVZBQ/MOVSBQ; CLTD/CQTO accumulator sign and high-register result | CLTD/CQTO also run against the CPU | — | memory source for byte extensions; destination width mismatch |
| Shift | SHL/SHR/SAR l/q: implicit 1, selected immediates, symbolic CL register result; ZF for implicit/nonzero immediate counts and preserved CF for masked-zero immediates; SHLD/SHRD q and aliases: register results with selected immediates and symbolic CL | selected SARq/SHLDq CPU cases | CF/OF and other non-ZF flags after nonzero shifts; mixed-count shift flags | non-CL variable count, narrower double shifts, SETB after nonzero shift, SETE after unguarded CL shift |
| SIB input memory | scale-8 array element selection and coherence; exact fallback byte addresses for selected indexed `movq` forms (scale 1/2/4 on the array pointer, 1/2/4/8 on a non-array base) | selected codegen/admission fixtures | caller-memory writes, overlap and byte-granular aliasing | misaligned/negative displacement, non-encodable scale, RSP index, input stores and width-variant input loads |

Instruction forms (AT&T source, destination order):

- `addq %rsi, %rdi`
- `subq %rsi, %rdi`
- `addl %esi, %edi`
- `subl %esi, %edi`
- `adcq %rsi, %rdi`, `sbbq %rsi, %rdi`
- `adcl %esi, %edi`, `sbbl %esi, %edi`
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

The flag-consumption side is proved end to end through setcc chains.
`cmpb`/`cmpq` cover e/ne/s/ns/l/ge/le/g/b/ae/be/a, and `cmpl` covers l/le.
`testb`/`testq` cover e/ne/s/ns, and `testl` covers e. The byte forms test
both register sources and the immediate `$-1`. The independent reference
derives each condition from the architectural flags — difference sign bit,
subtraction overflow and unsigned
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
32-bit writes still clear the destination's upper half. For implicit and
nonzero immediate counts, ZF is proved and CF/OF are unmodeled. The
width-conversion references distinguish sign extension to 32 bits followed
by a zero-extending write from sign extension to 64 bits, and distinguish
CLTD's EAX sign from CQTO's RAX sign.
`negq` and `negl` prove result and overflow at the signed minimum; the 32-bit
form also proves carry for nonzero inputs. `notq`/`notl` use subtraction from
all-ones as the independent complement, and the `notl` chain checks that
an incoming carry survives. For one-operand IMULq/MULq, the reference uses
the same Z3 bit-vector multiply primitive, but independently specifies the
operand extensions and compares the combined RDX:RAX result to the full
product. This checks the lifter's wiring, not an independent multiplication
algorithm. Multiplication flags remain unmodeled.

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
agree) and zero-displacement identity. Loads at the tested distinct
offsets can differ; this is not a proof of physical non-aliasing.
Array-parameter element reads are proved for the byte-scaling rule: displacement `8k` off the
array pointer register reads element `k` — the same term the IR encoding
selects — plus element independence and the non-pointer-base disconnect
(reads through other registers fall back to disconnected input memory, the
safe direction). Scaled-index (SIB) forms `disp(%base,%index,scale)` are
proved for scale 8: the element index is `index + displacement/8`, justified
by a standalone modular-ring distributivity theorem (byte-address composition
equals element-index composition in wrapping arithmetic, no division
involved), quantified over the fully symbolic index register including the
wrap-around region. Register-materialized constant indexes are proved
interchangeable with constant-displacement forms. Non-8 scales fall back
to free input memory, and the negative controls show that these reads can
differ from array elements.

## Profile conformance

Each function report carries `profile_conformance`, keyed by the instruction
families the function uses (`finite_alu`, `memory_access`, `branch`,
`call_boundary`, `other`). Each entry judges that family as the narrow profile
against all of the function's families. `nondet_width` and `premise_evidence`
come from the relation each instruction was checked against:

| Relation | `nondet_width` | `premise_evidence` | Narrow-closed |
| --- | --- | --- | --- |
| modeled successor state compared | `deterministic` | `checked` | yes |
| partial comparison: `retq`, multiplication, division, shifts, `inc`/`dec` | `deterministic` | `checked` | no |
| unconstrained state: calls, popping a released argument word | `unbounded` | `assumed` | no |
| mismatch, unchecked, or relocated jump | `unbounded` | `unverified` | no, and no inclusion |

A relocated jump leaves the function, so it belongs to `call_boundary`.

A judgment covers only the instructions of that function and does not change
verdicts or acceptance.

## Exact step observation

`exact_step_observation` counts the steps whose whole modeled successor was
compared and agreed. The profile is `x86_64_finite_simple_v2`.

| Steps | Exact |
| --- | --- |
| register/immediate `add`, `sub`, `and`, `or`, `xor`, `cmp`, `test`, `inc`, `dec`, `neg`, `not` | yes |
| register/immediate moves, extensions, `cltd`/`cqto`, `leaq` | yes |
| `adc`, `sbb`, `setcc`, `cmovcc`, conditional branches, non-relocated `jmp` | yes |
| `push`, `pop`, `%rsp` adjustment, `%rsp` slot loads and stores | yes, unless the successor is unconstrained |
| other memory loads and result stores (faults, aliasing), division (traps) | no |
| multiplication, shifts, `retq` (partial comparison) | no |
| calls, relocated jumps, unchecked or mismatched steps | no |

`inc`/`dec` keep their earlier classification here, although
`profile_conformance` still treats their comparison as partial. New families are
added one at a time, each with a reference comparison that supports it.

### Hardware observations

`observable_steps` lists the exact steps that a register snapshot can observe
(frame steps, `jmp` and `%rsp`-based `leaq` are not among them), and `object_sha256` names the object
they belong to. `scripts/observe_hardware_steps.py` runs those instructions on
an x86_64 Linux CPU. It assembles only an allowlist of register/immediate
instructions and never executes the checked object:

```bash
mumei native-bundle recheck-machine-tv BUNDLE SOURCE --expected-build-id ID \
  --json --independent-semantics advisory > report.json
python3 scripts/observe_hardware_steps.py report.json --output observation.json
mumei native-bundle recheck-machine-tv BUNDLE SOURCE --expected-build-id ID \
  --json --independent-semantics advisory --hardware-observation observation.json
```

The second run evaluates the reference on each recorded pre-state and compares
the registers, the modeled flags and, for a branch, whether it was taken. The\nlogic forms must report CF and OF clear; the carry that `inc`/`dec` preserve is\nnot modeled and not compared.

| `hardware_observation` | Meaning |
| --- | --- |
| `not_observed` | no observation for this function |
| `reported_agreement_partial` | all observations agree, but some steps of the function have none or are not exact |
| `reported_agreement` | every step is exact and has an agreeing observation |

A mismatch exits 3 without a descriptor. A file with another object digest, an
unknown function, a step that is not observable and exact, different instruction
text, or an unknown or repeated field is an error. A file holds at most 4096
observations and 8 MiB; lower `--samples` when a module has too many steps.
The file is read only after the double-check itself has passed.

`replay.status` becomes `reference_replay_agreed` and counts distinct steps.
`reachability` stays `not_performed`: the recorded inputs are chosen by the
producer, not reached from the program's entry. The values are not
authenticated, so `reported_*` means that a file agreed with the reference, not
that a CPU was proven to behave that way. This is not the mumei-lean
`ExactStepModel`, which models an abstract two-register machine rather than
x86-64.

## Admitted SIB forms inventory

The read-only input-memory path supports these operand shapes:

- displacement: a non-negative integer with `displacement % 8 == 0`
  (misaligned or negative displacements are rejected, not truncated);
- base: a 64-bit register other than `%rsp`;
- index (optional): a 64-bit register other than `%rsp` — the unextended
  SIB index field value for RSP denotes *no index* (with REX.X set, the
  same field encodes R12);
- scale: one of 1, 2, 4, 8 — the only encodable values; LLVM's
  `disp(%base,%index)` prints scale 1 without its field;
- array binding: for indexed forms, scale 8 *and* a base term identical to
  the array-parameter pointer term; non-indexed forms over that same
  pointer term bind by constant element index `displacement/8`. Everything
  else — non-8 scales, other base registers —
  reads the free byte-indexed input memory, disconnected from array
  contents. The exact-address checks below apply to selected fallback
  loads; they do not establish a general memory model.

### Exact byte addresses for SIB fallback loads

The [#1689 analysis](analysis/2026-12-06-machine-tv-sib-addressing-negative-control.md)
records nine synthetic `movq` fixtures. The independent reference
selects a qword from the entry input-memory array at
`base + index * scale + displacement` modulo 2^64, using a constant
left shift to express each fixture's scale without reusing the lifter's
operand parser or address calculation. Each test refutes a difference
between the lifted destination and that reference over symbolic entry
registers. Scale and displacement are fixed per fixture. The fixtures
include R12 as index, destinations that overwrite the base or index,
and the largest qword-aligned positive signed disp32.

Four non-array-base fixtures also distinguish 14 deliberately wrong
references: dropping the index or displacement at each scale, and
ignoring the scale or swapping base and index at scale 2/4/8. At
scale 1, dropping scale or swapping base and index cannot change the
address. These SAT witnesses establish that the read values can differ
at the wrong address; they are not proofs of physical disjointness.
The older disconnect controls below test a different property:
fallback reads need not equal array-bound reads or reads at another
fallback address.

These checks use synthetic instruction records rather than decoding
real instruction bytes. A qword-valued array indexed by byte address
does not model partial overlap, mixed-width aliasing, caller bounds,
or write effects.

## Negative controls

The `sib_*` tests pin selected rejection boundaries and demonstrate that
the positive comparison can distinguish specific wrong references:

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
- *byte-memory fallback is not forced equal to array contents* — scale
  1/2/4 each have a SAT witness where the fallback read differs from an
  array element, and the two tested scale-4 reads at distinct byte
  addresses have a SAT witness where they differ;
- *base confusion is impossible by construction* — the array pointer in
  the *index* position does not bind the array (the base register carries
  the pointer);
- *the base binding is syntactic and pinned in both directions* — copying
  the pointer term into another register binds (sound: term identity
  implies value equality, pinned positively), while a merely value-equal
  term computed through an add/sub roundtrip does not bind (pinned as the
  conservative direction). Widening the binding beyond term identity would
  need aliasing analysis the lifter does not have.

The read-only input-memory subset rejects unaligned displacements,
width-variant loads, stores and input-memory-source ALU/cmp forms.
These restrictions are not a ban on positive displacements or indexed
`movq` loads, and do not describe the separate stack-memory subset.
Machine-TV admits constant and scale-8 indexed element reads over an
array pointer; other admitted scales use fallback memory, not the array
store. Element writes, general byte-granular aliasing and multi-array
modules remain outside the array model.

**Array memory modeling go/no-go evidence** (mumei#1652): selected SIB
forms have separate positive checks for array-element composition and
fallback byte addresses, with negative controls against
scale/displacement/base misreadings. The tests pin rejection of specific
misaligned, negative and non-encodable forms, and the syntactic array-base
binding for the tested loads. A recomputed value-equal pointer can lose
that binding and fall back to free memory. Element writes remain outside
the profile, and Gap B of PY02-D05 (`sum` quantifier admission) still
blocks upstream of the lifter. This evidence supports scoping caller-memory modeling, not widening
admission or claiming alias safety beyond the tested subset.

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
