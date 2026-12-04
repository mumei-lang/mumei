# Requires-witness output surface — design analysis (2026-12-05)

## Problem

mumei-demo's iteration-2 vacuity-control design needs a direct
requires-satisfiability witness: a concrete input satisfying a candidate
spec's `requires` clause, replayable independently, is evidence that the
requires region is non-empty. The blocker was the CLI output surface: for an
`ensures: false` control atom, `mumei verify --json` never exposed any
witness, because the spec-contradiction pre-check (`requires ∧ ensures` UNSAT)
rejects the atom before any counterexample-generating proof attempt.

## Existing surface inventory (pre-change)

- `counterexample` / `counterexample_provenance`: emitted on postcondition
  violations — a UNSAT-side counterexample to the *ensures* claim. Never
  emitted for spec contradictions, correctly: a contradiction has no
  postcondition violation witness.
- `cover_results[].witness` / `witness_provenance`: emitted when a `cover`
  clause is reachable — requires body verification to proceed, which a spec
  contradiction aborts before.
- neither surface could express "the requires region is non-empty" for a
  contradictory spec.

## Chosen design (Option B)

During spec validation, the requires-only solver state already exists: the
initial satisfiability check asserts parameter refinements and the requires
clause. When — and only when — that check returns definitive `sat` with the
requires clause fully lowered, the model is captured and raised with the same
machinery (`raise_atom_counterexample`, same provenance shape) as
counterexample raising. On the `ensures_unsat` error path the witness is
attached to the `SpecContradiction` and surfaced additively in `report.json`
(and thereby `--json` stdout) as:

- `requires_witness` — flat string map, same shape as `counterexample`
- `requires_witness_provenance` — same shape as `counterexample_provenance`
- `requires_witness_boundary` — fixed non-claim text

## Boundary — what this is not

The witness is scaffolding evidence for requires-region non-emptiness only.
It is never correctness, adequacy, detection, separation, or
semantic-equivalence evidence. The vocabulary deliberately distinguishes a
SAT witness (requires region non-empty) from a UNSAT counterexample
(postcondition violated): spec contradictions carry no `counterexample` key.

## Fail-closed properties

- UNSAT requires (`requires_unsat`): no witness can exist; none is emitted.
- unknown / timeout solver results: no witness captured; absence is never a
  success signal and never blocks verification — capture is fully additive
  and best-effort after the definitive sat result.
- skipped requires lowering (`checked_requires == false`): no witness — the
  partial assertions cannot honestly represent the requires region.
- verified atoms, postcondition violations, and all other paths: unchanged;
  no `requires_witness` key appears outside the `ensures_unsat` contradiction.

## Alternatives considered

- **cover-only (zero code)**: control atoms would carry `cover: true` and an
  honest ensures. Rejected: changes control semantics (cover witness requires
  body execution reachability, not just input-region non-emptiness) and would
  force mumei-demo control-spec redesign outside this change's scope.
- **separate command/flag**: rejected as oversized for the minimal slice; the
  additive JSON surface needs no new flag or environment variable.
