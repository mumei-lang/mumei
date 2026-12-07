# Spec-only vacuity escape-analysis foundation (mumei#1680)

Date: 2026-12-04. Implements the solver-level, body-independent escape catalog
primitive in `mumei-core/src/verification/escape_analysis.rs`.

## What the catalog establishes — and what it never can

The catalog runs four bounded-fragment queries over specification clauses
alone (`requires`, `ensures`, parameter refinements, struct invariants). No
implementation body is parsed, required, mutated, or treated as evidence;
witness synthesis is entirely out of scope. Queries:

1. **requires_satisfiability** — contradiction shape: unsat requires means
   every implementation passes vacuously because no input is admitted.
2. **universal_triviality** — `requires ∧ ¬ensures` unsat means no output can
   violate the postcondition: it constrains nothing. Detection uses the
   existing `assert_negated_clause` lowering so encoding semantics match the
   verifier exactly.
3. **never_success_escape** — admitted only for success-flag-shaped result
   structs (an `ok: bool` field); never forced through other shapes.
   `requires ∧ ensures ∧ result.ok` unsat means a never-success
   implementation passes vacuously.
4. **constant_output_degeneracy** — scalar int/bool results only: one
   observed model value excluded, unsat means exactly one output satisfies
   the spec — the postcondition degenerates to a constant lookup.

Every query carries admission, raw solver status, outcome and coverage
metadata. `unknown` solver results are honest `unknown` — never laundered
into pass/fail. Unlowerable clauses and unknown type encodings yield
`not_checkable` plus explicit negative space; a partially unlowerable
ensures never measures degeneracy against a silently weakened constraint
set.

## Honest vocabulary

The strongest positive is `no_cataloged_escape_detected`. It never implies
non-vacuity, adequacy, correctness, implementation approval, defect absence,
semantic equivalence, or intent fidelity — it is bounded strictly to the
cataloged classes in the admitted fragment, and the roll-up degrades to
`not_checkable` whenever any admitted-query coverage is missing.

## Limitations (negative space by construction)

- The catalog cannot examine non-scalar constant-output degeneracy,
  non-`ok`-shaped success structure, quantifier-heavy clauses outside the
  lowering fragment, or escape classes not in the catalog — all explicit in
  `negative_space`.
- A consistent fabricated specification produces consistent output: shape
  honesty only, never that the spec says the right thing.
- Deterministic repeated runs produce identical machine-readable content
  (tested); the only provenance is the linked z3 version string.

## Consumption surface

`analyze_spec_escapes(&atom, &module_env, timeout_ms) -> EscapeAnalysisReport`
with `serde` JSON — machine-readable and consumable without any access to
implementation bodies (tested: identical specs with different bodies produce
identical analysis). CLI exposure and the mumei-agent integration are the
separate follow-up slice, deliberately not coupled into this Core primitive.

## Tests

14 in-module tests: contradictory requires, trivial/discriminating ensures,
constant-output degeneracy, never-success detection and attainability,
non-ok struct never forced through, unknown types fail-closed to
not_checkable, coverage metadata honesty, determinism, body-independence,
honest-vocabulary enforcement, bounded roll-up.
