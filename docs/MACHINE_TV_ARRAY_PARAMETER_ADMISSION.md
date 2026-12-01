# Machine-TV array-parameter admission — design for the read-only constant-index subset

Date: 2026-11-29. Status: design only — no implementation in this PR.
Implements step (2) of the array-modeling sequence in
`mumei-demo` `docs/analysis/2026-11-30-array-parameter-modeling-analysis.md`
(Option B), on top of the lifter input-memory profile that landed in #1540.

## Why

Three benchmark cases (`GO01-D04`, `PY01-D08`, `PY02-D04`) sit at
`unsupported_signature` solely because their signatures carry an `[i64]`
array parameter. All three use the array read-only at constant indices (or
not at all). The lifter half of the prerequisite landed in #1540: machine
code can now read `movq C(%rreg), %rdest` through a separate read-only
`input_memory` array. What remains is the validator-core half: admitting
the signature and binding the machine-side memory reads to the same
logical cells the IR side reads. This document fixes that binding design
before any implementation, because the binding is where a mistake becomes
a false acceptance at the verification core layer.

## What already exists (measured, not assumed)

- **IR-side array encoding exists.** `IrEncoder` already encodes array
  parameters for the LLVM↔source comparison lane: array element reads
  lower to `store.select(&offset)` with `offset` element-indexed, and
  every read carries an in-bounds definedness obligation
  (`memory_in_bounds_len` against the length leaf). Out-of-bounds reads
  are therefore excluded from the comparison domain by construction —
  the analysis document's "guard-protected reads mean OOB semantics never
  enters the comparison" premise is already enforced mechanically, not
  merely by the source contract.
- **Source-side array model exists.** `PureI64Body.array_params` carries
  `Vec<Option<(BV, Array)>>` — a non-negative length bit-vector and a
  free constant array per array parameter — plus `array_len_domain`
  obligations.
- **Machine-side memory exists.** After #1540, the lifter reads
  `input_memory.select(base.bvadd(8·k))` for constant-displacement loads
  off pointer registers, with `input_memory` a fresh read-only constant
  array, and the separation/alignment assumptions surface on
  `checks_not_performed` when the profile is exercised.
- **The comparison shares scalar inputs by substitution.**
  `input_substitutions` zips `model.inputs` with the machine argument
  bit-vectors so both sides literally read the same symbolic constants.

## The binding design

Array parameters are not in `model.inputs`, so the machine register
holding the array base pointer is today unshared between the sides. The
design adds three pieces, all quantifier-free:

1. **Base binding.** On the machine side an array parameter is the
   LLVM `{i64 len, ptr}` literal struct (confirmed in
   `array_param_formal_type`): under SysV it occupies **two consecutive
   integer argument registers** — the length in the first, the data
   pointer in the second, shifted by the hidden `sret` pointer exactly
   as scalar arguments are. The lifter's argument seeding currently
   consumes one integer leaf per array parameter
   (`param_leaf_doubles` is `vec![false]` there) and does not bind the
   pointer register at all, so the implementation must change the
   array-parameter leaf shape to two integer leaves: the first binds
   the length leaf into `inputs` substitution exactly like a scalar
   (the body can read `len(parts)` and both sides must agree on it),
   the second is seeded with a fresh symbolic 64-bit constant
   `array_base_i` **instead of** a generic independent input — it is
   not a source-visible input, it is the shared base constant of the
   congruence binding. Because the lifter's input-memory reads are
   `base + C` with `C` a constant, every machine-side read cell is
   `array_base_i + 8·k` for a compile-time-known `k` — no symbolic
   addressing ever enters the comparison.

2. **Cell congruence.** For each constant index `k` the machine side
   actually reads, the comparison asserts
   `input_memory.select(array_base_i + 8·k) == array_i.select(k)`.
   The index set is collected **on the lifter side**: every input-memory
   load the lifter performs records its displacement, and every read
   whose base is the array-parameter register (or a value copied from
   it — copies propagate the same symbolic term, so the address is
   syntactically `array_base_i + 8·k`) contributes its `k`. This is the
   sound collection point in both directions:

   - machine reads at non-array cells are impossible in the admitted
     subset (any other addressing form is outside the lifter profile),
     so every machine-read array cell is congruent-bound;
   - IR reads at cells the machine never reads need no binding: if the
     IR return depends on such a cell the equality query itself produces
     a counterexample (`Different` — the safe direction), and if it does
     not, the cell is irrelevant to the comparison;
   - IR reads at symbolic indices degrade the same safe way rather than
     being silently unbound. Constant-index enforcement is therefore not
     a soundness obligation of admission; it is what makes the
     comparison *useful*, and the pin fixtures verify it.

   The congruence does not restrict the input space: both arrays are
   free constants, the constraints only tie the shared cells together —
   which is exactly what "both sides evaluate the same input" means for
   memory-shaped inputs.

3. **No length reasoning.** The comparison never reasons about array
   length: both sides read the same logical cell or the function is not
   comparable. The length leaf still participates exactly as today — as
   a scalar input the body can read (`len(parts)`), and inside the IR
   encoder's in-bounds definedness obligations, which join the
   comparison domain unchanged.

## Single array parameter only

`input_memory` is one shared flat array. With two array parameters the
model would need either inter-param separation reasoning or per-param
memory arrays — both out of scope. The first slice admits signatures
with **exactly one** array parameter; multi-array signatures keep
`unsupported_signature`. All three benchmark cases have exactly one.

## Fail-closed behavior of everything outside the subset

- **Element writes**: machine-side `input_memory` has no store path at
  all — a body writing through the pointer cannot lift, so the function
  is `NotLiftable`, never silently accepted. IR-side stores into the
  array region likewise fail the encoder's existing memory-form gates.
- **Symbolic indexing**: the lifter admits only constant displacements,
  so machine code indexing symbolically is outside the lifter profile.
  IR-side non-constant select indices reject at admission (piece 2).
- **Array results**: unchanged — `array_result.is_some()` keeps the
  signature outside the subset.
- **Multi-array signatures**: rejected as above.
- **`GO01-D04` (dead array parameter)**: needs no special casing — zero
  reads means zero congruence constraints, which is exactly the
  non-dereference proof Option A would have needed, obtained for free.

## Separation and honesty surfacing

The #1540 mechanism already covers the new surface: when input memory is
used, the register-convention string gains
`_input_memory_readonly_separated_base_aligned` and
`checks_not_performed` gains `input_memory_frame_separation_validation`
and `input_memory_base_alignment_validation`. Array-parameter acceptance
adds no new silent assumption beyond those two: the separation
assumption (input array region disjoint from frame memory) and the base
alignment assumption are precisely the assumptions the congruence
binding carries, and they are already recorded. The admission diff must
verify this surfacing triggers for array-parameter acceptances — a pin
test, not a new mechanism.

## Proof obligations before implementation merges

Per the sequencing in the analysis document, the independent-semantics
harness must pin the forms this admission depends on. #1540 already
landed repeated-load coherence, distinct-offset independence and
zero-displacement agreement for `input_memory`. The remaining gap the
implementation PR must close first:

- **Congruence-shaped proof**: a two-cell scenario where the machine
  reads `array_base + 8·k` and the reference reads an independent
  element-indexed array at `k`, proving the byte-addressed and
  element-indexed views agree under exactly the binding in piece 2 —
  the binding itself gets independent-semantics evidence rather than
  being trusted wiring.

## Expected acceptance effect

`GO01-D04`, `PY01-D08`, `PY02-D04` become acceptable: fixed accepted +3,
coverage-reachable ratio 53/60 → 56/60 per the analysis document. The
signature-gated admission means no currently accepted case changes —
enforced by the exact-tuple stability pins downstream in mumei-demo.

## Implementation outline (separate PR, one concern per PR)

1. Record input-memory read displacements per base term in the lifter;
   collect the congruence index set at comparison time.
2. Extend `ir_object_signature_liftable` / `supports_signature`: admit
   exactly-one-array-parameter signatures inside the subset.
3. Seed the array base register with a shared symbolic constant in the
   lifter input binding; thread `array_base_i` into the comparison.
4. Assert the congruence equalities in the path assumptions alongside
   the existing substitutions.
5. Pin: positive acceptance on a constant-index read fixture, negative
   control on a write/symbolic-index fixture, evidence-record pin for
   the assumption surfacing, and the congruence independent-semantics
   proof.

## Implementation status (landed in the implementation PR)

The slice landed with one deliberate simplification of the binding
mechanism, recorded here honestly:

- **Direct store reads instead of congruence constraints.** The design's
  piece 2 planned finite congruence equalities
  (`input_memory.select(base + 8·k) == array.select(k)`). The
  implementation instead has the lifter read `array.select(k)` *directly*
  whenever the load's base register value is exactly the array-pointer
  initial term — the machine and IR sides then read literally the same
  Z3 term, which is strictly stronger than the congruence binding and
  needs no extra solver constraints. Reads through any other base fall
  back to the disconnected `input_memory` array; a dependency on such a
  read can only degrade the comparison to `Different` (the safe
  direction), pinned by an independent-semantics test.
- **Length binding by register seeding, not substitution.** The length
  register is seeded with the model's shared length constant at lift
  time — the ABI truth is that the caller passes the length there — so
  no substitution wiring was needed at all.
- **Admission**: exactly one array parameter whose `{len, ptr}` SysV
  register pair fits; multi-array signatures, array results, symbolic
  indexing and element writes all stay fail-closed (`unsupported_signature`
  or `unsupported_instruction` as before, pinned by tests).
- **Proof evidence**: the byte-scaling obligation (byte displacement
  `8·k` reads element `k`) is proved against an independent
  element-indexed reference with non-vacuity mutation control — removing
  the division by 8 fails the proof as required.
- **Surfacing**: the #1540 mechanism triggers as designed — accepted
  array-parameter functions carry the convention suffix and the two
  `input_memory_*_validation` entries in `checks_not_performed`, pinned
  by integration test.
- **End-to-end acceptance**: `PY01-D08`/`PY02-D04`-shaped fixtures
  (constant-index reads under length guards) and the `GO01-D04`-shaped
  dead array parameter all evaluate `equivalent_within_profile` with
  real compiled objects in integration tests.
