---
layout: default
title: "Verifier Specification — Mumei"
description: "Declarative rules for what mumei verify decides: phase contracts, ensures outcomes, clause trust modes, cover clauses, trust boundaries, counterexample fidelity, exit codes, and recursive contracts."
keywords: "mumei verifier specification, phase contracts, ensures outcomes, trust boundary, cover, counterexample fidelity, recursive contracts, decreases"
---

# Verifier Specification

This document states, as rules, what `mumei verify` decides for an atom and
which evidence each decision rests on. It does not walk through the code; each
rule names the function that implements it so a reader can check the rule
against the source.

Conventions:

- Paths are relative to the repository root. `executor.rs` is short for
  `mumei-core/src/verification/executor.rs`, which hosts `verify_inner`, the
  per-atom pipeline.
- `R` is the atom's requires view, `B` the constraints produced by encoding the
  body, `Q` one ensures conjunct, and `ctx = R ∧ B`.
- "Sat", "Unsat", and "Unknown" are the three answers of one solver check.
- A rule written "X ⇒ Y" means the verifier reports Y whenever X holds, and in
  no other situation unless another rule says so.

The rules below describe the current behaviour of `develop`. When a rule and the
code disagree, the code is authoritative and this document has a bug; the
phase table is checked mechanically (see [Keeping this document in
sync](#keeping-this-document-in-sync)).

## 1. Phases and their contracts

The pipeline is a fixed sequence of phases. A phase may *require* facts that an
earlier phase *establishes*, and may *invalidate* a fact so that no later phase
can rely on it. Facts are declared only where data actually flows between
phases; the static checks in phases 0 and 1 are independent of one another and
declare no facts.

| Fact | Meaning |
|---|---|
| `solver_context` | The solver holds `ctx` for the atom: requires (body view) plus the body encoding |
| `body_result` | The encoded body result, still usable as `result` for postcondition checks |
| `body_result_value` | The solver term of the body result, used to read `result` from a model |
| `ensures_outcomes` | One outcome per ensures conjunct (section 2) |
| `context_reachability` | Whether `ctx` is satisfiable: `reachable`, `unreachable`, or `unknown` |
| `cover_results` | One result per `cover` clause (section 4) |

Rules:

- **P1 (order).** A phase may run only if every fact it requires has been
  established by an earlier phase and not invalidated since.
  `mumei-core/src/verification/phase_contract.rs::check_phase_order`, applied to
  `PHASE_CONTRACTS` by the `declared_phase_order_is_valid` unit test.
- **P2 (naming).** A phase recorded in metrics as `<name> (<outcome>)` — for
  example `Phase 6: final Z3 check (unknown)` — belongs to the contract named
  `<name>`. `phase_contract.rs::phase_contract`.
- **P3 (rejection is final).** A phase that rejects the atom returns an error
  from `verify_inner`; no later phase runs for that atom. `executor.rs::verify_inner`.

The table below is the contract table. Paths in the last column are relative to
`mumei-core/src/`.

<!-- phase-contracts:begin -->
| Phase | Requires | Establishes | Invalidates | Counterexample fidelity | Implemented by |
|---|---|---|---|---|---|
| `Phase 0-units: unit consistency` | — | — | — | — | `verification/support/units.rs::verify_unit_consistency` |
| `Phase 0-nominal: nominal struct types` | — | — | — | — | `verification/support/nominal_types.rs::verify_nominal_struct_types` |
| `Phase 0a: spec validation` | — | — | — | — | `verification/spec_validation.rs::check_spec_satisfiability_with_timeout` |
| `Phase 1a: resource hierarchy` | — | — | — | — | `verification/support/resource_safety.rs::verify_resource_hierarchy` |
| `Phase 1f: effect containment` | — | — | — | — | `verification/support/effects.rs::verify_effect_containment` |
| `Phase 1f-1: replayability` | — | — | — | — | `verification/support/replay.rs::verify_replayability` |
| `Phase 1b: BMC resource safety` | — | — | — | `bounded` | `verification/support/resource_safety.rs::verify_bmc_resource_safety` |
| `Phase 1c: async recursion depth` | — | — | — | — | `verification/support/resource_safety.rs::verify_async_recursion_depth` |
| `Phase 1d: atom invariant` | — | — | — | — | `verification/support/call_graph.rs::verify_atom_invariant` |
| `Phase 1e: call graph cycles` | — | — | — | — | `verification/support/call_graph.rs::verify_call_graph_cycles` |
| `Phase 1g: effect params` | — | — | — | — | `verification/support/effects.rs::verify_effect_params` |
| `Phase 1h-2: structured concurrency ownership` | — | — | — | — | `verification/support/task_ownership.rs::verify_task_ownership` |
| `Phase 1h: MIR move analysis` | — | — | — | — | `mir_analysis/move_analysis.rs::analyze_moves`, `mir_analysis/borrow_check.rs::check_borrows_with_callees` |
| `Phase 1i: vacuity checking` | — | — | — | — | `verification/vacuity.rs::check_spec_vacuity_for_hir` |
| `Phase 1j: temporal effects` | — | — | — | — | `mir_analysis/temporal_effects.rs::analyze_temporal_effects_with_contracts` |
| `Phase 4: body evaluation` | — | `solver_context`, `body_result`, `body_result_value` | — | `approximate` | `verification/executor.rs::verify_inner` |
| `Phase 5: ensures verification` | `solver_context`, `body_result`, `body_result_value` | `ensures_outcomes` | `body_result` | `approximate` | `verification/executor.rs::verify_inner`, `verification/vc_outcome.rs::classify` |
| `Phase 6: final Z3 check` | `solver_context`, `ensures_outcomes` | `context_reachability` | — | — | `verification/executor.rs::verify_inner` |
| `Phase 7: cover witnesses` | `solver_context`, `body_result_value` | `cover_results` | — | `exact` | `verification/executor.rs::verify_inner` |
<!-- phase-contracts:end -->

Notes on the table:

- `—` means "none". A phase whose fidelity is `—` never produces a
  counterexample of its own; section 6 says what fidelity is reported anyway.
- Phase 1i runs only when vacuity checking is enabled
  (`VerifyInnerOptions::enable_vacuity_check`); trusted atoms skip phases 4–7
  (rule T4).
- Phase 5 invalidates `body_result`, so a later phase that needs the body
  result must require `body_result_value` instead, as Phase 7 does.

## 2. Ensures outcomes

Every top-level conjunct `Q` of the body's ensures view (rule M2) gets exactly
one outcome. The outcome is a function of at most two solver checks made in a
frame on top of `ctx`:

- the **refutation query** `ctx ∧ ¬Q`, always made when `Q` lowers;
- the **holds query** `ctx ∧ Q`, made only when the refutation query is Sat.

`mumei-core/src/verification/vc_outcome.rs::classify` maps the answers; the
queries are issued in `executor.rs::verify_inner` (Phase 5), and conjuncts come
from `spec_validation.rs::split_top_level_conjunctions`.

| Outcome | Decided by | Meaning |
|---|---|---|
| `vacuous` | `context_reachability = unreachable` | No input satisfies `ctx`, so `Q` holds trivially. Never a verdict on its own (rule E3) |
| `proved` | refutation Unsat (context not unreachable) | `Q` holds for every input satisfying `ctx` |
| `always_false` | refutation Sat, holds Unsat | `Q` fails for every input satisfying `ctx`; the specification or the body is likely wrong |
| `fails_on_some_inputs` | refutation Sat, holds Sat | `Q` holds for some inputs and fails for others |
| `fails` | refutation Sat, holds Unknown | `Q` fails for at least one input; the solver could not say whether it ever holds |
| `unknown` | refutation Unknown, or the counterexample is a spurious candidate (rule E4) | Nothing is claimed about `Q` |
| `skipped` | `Q` could not be lowered to the solver (rule E5) | Nothing is claimed about `Q` |
| `assumed` | `Q` is an `ensures assume` clause (rule M3) | `Q` was trusted, not proved |

Rules:

- **E1 (refutation first).** The holds query is made only when the refutation
  query is Sat, so a `proved` or `unknown` conjunct costs one check, a
  `skipped` conjunct costs none, and a failing conjunct costs two. A
  refutation that returns Unknown ends Phase 5 at once: the atom fails with a
  "Z3 returned unknown" error, which is inconclusive (rule X2). `executor.rs::verify_inner` (Phase 5).
- **E2 (reachability is learned, never guessed).** `context_reachability`
  starts as `unknown`; a Sat refutation proves the context reachable, and
  Phase 6 sets it from its own check of `ctx` (`reachable` on Sat,
  `unreachable` on Unsat, `unknown` on Unknown). `executor.rs::verify_inner`.
- **E3 (vacuity is rejected).** An unsatisfiable `ctx` is a rejection
  ("Logic contradiction", Phase 6), not a success. Before rejecting, Phase 6
  reports every conjunct that Phase 5 classified as `proved` as `vacuous`
  instead and adds a "vacuous verification context" diagnostic, so the reader
  can see why the proof meant nothing. `executor.rs::verify_inner` (Phase 6).
  When enabled, Phase 1i verifies up to ten deterministic, one-site mutations
  with the same site-mutant engine used by [`mumei controls`](CONTROLS.md), and
  checks each through the real verifier with Phase 1i disabled for the nested
  run. A surviving mutation makes the atom fail and its stable identifier is
  reported. Only a structured `Rejected` verdict counts as a kill; unknown,
  timeout, unsupported, translation, and other unmarked errors are
  unanalyzable, not kills. No-op mutations such as `Pow` flipped to `Pow` are
  omitted. See [Contract controls](CONTROLS.md).
  `vacuity.rs::check_spec_vacuity_for_hir`.
- **E4 (spurious counterexamples are not failures of `Q`).** When spurious
  detection is enabled and a Sat refutation's model does not reproduce the
  violation under Mumei semantics, the conjunct's outcome is `unknown`, not one
  of the failing outcomes, and the atom fails with a "spurious
  counterexample" error that counts as inconclusive (exit `3`, rule X4).
  `executor.rs::verify_inner`,
  `verification/spurious_detection.rs::validate_counterexample`.
- **E5 (unlowerable is not proved).** A conjunct the solver encoding does not
  support is `skipped`, and an atom with any skipped ensures conjunct fails with
  the `Unverifiable` error (exit `3`, rule X3). A conjunct that is empty or the
  literal `true` produces no outcome. Any other lowering error is a hard error.
  `executor.rs::lower_clause_with_skip`,
  `mumei-core/src/verification/types.rs::UNVERIFIABLE_ERROR_PREFIX`.
- **E6 (report shape).** The report lists `context_reachability` and one
  `ensures_outcomes` entry (`clause`, `outcome`, optional `label`) per conjunct.
  The `assumed` entries come first, in source order, followed by the checked
  conjuncts in source order. `executor.rs::ensures_outcome_summary`; field reference in
  [`REPORT_SCHEMA.md`](REPORT_SCHEMA.md).

## 3. Clause trust modes

A `requires` or `ensures` clause may be marked `assume` or `check`
(syntax in [`LANGUAGE.md`](LANGUAGE.md#clause-trust-modes)). The verifier never
sees the clause list directly; it reads one of four *views* of the contract.
Each view is the clause text with the conjuncts of one mode removed.

| View | Used for | Drops |
|---|---|---|
| `BodyRequires` | Assumptions while verifying the atom's own body | `requires check` |
| `CallerRequires` | Obligations a caller must prove | `requires assume` |
| `BodyEnsures` | Postconditions the body must prove | `ensures assume` |
| `CallerEnsures` | Facts a caller may assume after the call | `ensures check` |

`mumei-core/src/verification/contract_view.rs::contract_view`,
`contract_view.rs::dropped_conjuncts`.

Resulting matrix ("Proved" = an obligation is generated, "Assumed" = the clause
is added as a hypothesis):

| Clause | Inside the atom | At each call site |
|---|---|---|
| `requires: e;` | Assumed | Proved |
| `requires assume: e;` | Assumed | Not proved — trust boundary |
| `requires check: e;` | Not assumed | Proved |
| `ensures: e;` | Proved | Assumed |
| `ensures assume: e;` | Not proved — trust boundary | Assumed |
| `ensures check: e;` | Proved | Not assumed |

Rules:

- **M1 (no mode, no change).** An atom without trust modes gets its original
  `requires`/`ensures` text in every view, so its solver input and cache hash
  are unchanged. `contract_view.rs::contract_view` (early return when
  `clause_modes` is empty).
- **M2 (views are conjunct-exact).** A view removes a mode's conjuncts one
  occurrence at a time; a conjunct that appears both with and without the
  dropped mode is kept once for the remaining occurrence. `contract_view.rs`
  (`contract_view_with_dropped_conjuncts`).
- **M3 (assume is reported).** Each dropped `ensures assume` conjunct produces
  an `assumed` outcome and an "assumed ensures clause … was not proved"
  diagnostic instead of being silently ignored.
  `executor.rs::verify_inner` (loop over `dropped_conjuncts(atom,
  ContractView::BodyEnsures)`).
- **M4 (check is sound).** `check` never weakens what is proved; it only
  withholds a fact from the other side of the call. `requires check` is
  therefore *not* a trust boundary, and `ensures check` leaves the caller with
  less information, never more.
- **M5 (call sites read caller views).** Call encoding proves
  `CallerRequires` and assumes `CallerEnsures`.
  `mumei-core/src/verification/translator/expr.rs::expr_to_z3` (call
  encoding), `translator/constraints.rs::check_contract_subsumption`, and the
  same views in `support/dataflow_inference.rs` and `spurious_detection.rs`.

## 4. `cover` clauses

A `cover` clause asks for a witness: an input that satisfies the atom's
requires and drives the body to a state where the cover expression holds.

| Result | Decided by | Effect |
|---|---|---|
| `covered` | `R_cover ∧ B ∧ C` Sat | Recorded with a witness (parameter values read from the model) |
| unreachable | `R_cover ∧ B ∧ C` Unsat | The atom is rejected (`failure_type: "cover_unreachable"`, exit `1`) |
| `unknown` | the check is Unknown, or `C` cannot be checked (rule C4) | Recorded with a warning; nothing is claimed |

Here `C` is the cover expression together with any side obligations its
lowering produced (for example a non-zero divisor), and
`R_cover = BodyRequires ∧ (every requires check clause)`.

Rules:

- **C1 (after the verdict).** Covers are checked in Phase 7, after Phase 6
  accepted the atom; a rejected atom has no cover results.
  `executor.rs::verify_inner`.
- **C2 (`requires check` counts for covers).** A `requires check` clause is
  not assumed while proving the body (rule M4), but it still constrains which
  executions a caller can produce, so the cover frame adds it back. This is why
  the cover frame starts from the environment captured *before* the body was
  encoded (`cover_pre_body_env`): the clause is lowered over the parameters, not
  over values the body rebinds. `executor.rs::verify_inner` (Phase 7).
- **C3 (no encoding change).** Covers add queries only in their own push/pop
  frames after Phase 6; they never add a hypothesis to the frames that decide
  ensures outcomes or the final check.
- **C4 (unsupported cover is `unknown`).** A cover is `unknown`, never `covered` or
  unreachable, when: a `requires check` clause cannot be lowered (whether it
  is unsupported or its lowering errors); the cover itself uses a construct
  the solver encoding does not support (it is `skipped` by
  `lower_clause_with_skip`); it uses a bitwise operator under the default Int
  encoding; or it refers to `result` of a tuple-returning atom. Any other
  lowering error in the cover itself is a hard error that fails the atom, as
  for ensures (rule E5). The unsupported cases also prevent a successful
  atom verdict; a solver query that runs and returns Unknown is different
  (see §9). `executor.rs::verify_inner` (Phase 7).
- **C5 (trusted atoms).** A trusted atom has no body verification, so its
  covers are not checked and a warning says so. `executor.rs::verify_inner`
  (`TrustLevel::Trusted` branch).

## 5. Trust boundaries

A trust boundary is a place where the verifier accepts a fact without proving
it. The atom-level boundaries below are classified and recorded in proof
certificates; none turns an `unknown` into `proved`. Import and prelude
trust, and what a CLI result may omit, are covered in §9.

| Kind | Arises when | Code |
|---|---|---|
| `trusted_atom` | The atom is declared `trusted` | `mumei-core/src/trust_boundary.rs::classify_trust_boundaries` |
| `extern_boundary` | The atom is (an alias of) an `extern` function | same |
| `effect_state_assumption` | The atom has an `effect_pre` assumption | same |
| `assumed_clause` | The atom has at least one `requires assume` or `ensures assume` clause | same |

Rules:

- **T1 (assumed clauses are recorded).** Every `assume` clause is written to the
  certificate's `assumed_clauses` list as `requires: <clause>` or
  `ensures: <clause>`. `mumei-core/src/proof_cert/generation.rs` (atom
  certificate construction), field in `proof_cert/models.rs`.
- **T2 (Lean kernel-axiom allowlist).** The Lean audit of a certificate atom
  passes only if every kernel axiom it reports is one of `propext`,
  `Classical.choice`, `Quot.sound`. Any other axiom, an audit status of
  `rejected`, `error`, or any unrecognised value, or `passed` without an axiom
  list makes the audit fail (`Rejected` or `Error`). An atom with no Lean
  metadata, or with neither an audit status nor an axiom list, is `Unaudited`
  (rule T4). `mumei-core/src/proof_cert/validation.rs::lean_axiom_audit`,
  `LEAN_STANDARD_KERNEL_AXIOMS`.
- **T3 (failed audits are named).** With `--allow-lean-verified`, a certificate
  atom whose audit is rejected or errored is reported as `axiom_rejected`,
  never as `proven`. `proof_cert/validation.rs::verify_certificate`. The same
  audit drives LSP certificate diagnostics
  (`src/lsp.rs::append_certificate_lean_escalation_diagnostics`) and Lean
  promotion in `mumei verify` (`src/commands/verify.rs`).
- **T4 (unaudited is not audited).** A certificate atom without audit metadata
  is `Unaudited`: accepted as legacy evidence by default, rejected by
  `verify-cert --strict --allow-lean-verified`, and always displayed as
  `unaudited` rather than `passed`. `validation.rs::lean_axiom_audit`,
  `src/commands/verify_cert.rs`. The full acceptance contract is in
  [`PROOF_CERTIFICATE.md`](PROOF_CERTIFICATE.md#lean_verified-acceptance-contract).
- **T5 (trusted atoms).** A trusted atom's contract is assumed and its body is
  not verified. `executor.rs::verify_inner` (`TrustLevel::Trusted` branch).

## 6. Counterexample fidelity

A reported counterexample carries `counterexample_fidelity`, which says how far
it can be believed:

| Fidelity | Meaning |
|---|---|
| `exact` | Replayed under Mumei semantics and the violation reproduced |
| `bounded` | Produced by a bounded-depth phase; a real violation within the bound, silent beyond it |
| `approximate` | Taken from the solver model without a successful replay |

Rules:

- **F1 (replay wins).** A counterexample whose replay status is `validated` is
  `exact`, whatever phase produced it.
  `mumei-core/src/verification/phase_contract.rs::counterexample_fidelity`,
  replay in `spurious_detection.rs::validate_counterexample`.
- **F2 (otherwise the phase decides).** Without a validated replay the fidelity
  is the producing phase's declared fidelity (the table in section 1), and
  `approximate` for a phase that declares none. Unknown or failed replays never
  upgrade a counterexample. `phase_contract.rs::counterexample_fidelity`.
- **F3 (cover witnesses are exact).** Phase 7 declares `exact`: a witness is a
  model of the very query that decided `covered`.

## 7. Exit codes

The process exit code is defined in [`CLI.md`](CLI.md#exit-codes); this section
only says which per-atom results feed each code.

| Code | Name | Code constant |
|---|---|---|
| `0` | Verified | `EXIT_VERIFIED` |
| `1` | Rejected | `EXIT_REJECTED` |
| `2` | Usage error | `EXIT_USAGE_ERROR` |
| `3` | Inconclusive | `EXIT_INCONCLUSIVE` |
| `4` | Input error | `EXIT_INPUT_ERROR` |
| `5` | Internal error | `EXIT_INTERNAL_ERROR` |

Rules (all in `src/commands/verify.rs`):

- **X1 (per-file outcome).** `VerifyOutcome::from_counts` decides, in this
  order: any internal error ⇒ `5`; any failed atom that is not merely
  solver-inconclusive ⇒ `1`; any inconclusive failure, unverifiable atom, or
  open Lean escalation ⇒ `3`; otherwise `0`.
- **X2 (what counts as inconclusive).** A failed atom is solver-inconclusive
  exactly when its solver result is `unknown`, `timeout`, `resource_limit`, or
  `spurious_candidate`.
  `is_solver_inconclusive`, with the result recovered from the error by
  `mumei-core/src/verification/types.rs::z3_result_from_error_message`.
- **X3 (outcome to code).** Under rule X1, for an atom that is not escalated to
  Lean: `always_false`, `fails_on_some_inputs`, `fails`, a contradiction
  (`vacuous`), and an unreachable cover reject (`1`); a
  `termination_measure_violation` (rule D4) rejects (`1`); a refutation or
  final check that returns Unknown is inconclusive (`3`); a `skipped`
  conjunct makes the atom unverifiable (`3`). `proved` and `assumed` do not
  lower the result.
- **X4 (spurious candidates).** The solver result of a spurious counterexample
  is `spurious_candidate`, which is in the inconclusive set (rule X2), so such
  an atom exits `3`, matching the conjunct's `unknown` outcome (rule E4). A
  candidate that does not replay neither proves nor refutes the clause. The
  same holds under `--escalate-lean` when Lean does not discharge the
  candidate.
- **X5 (directories).** A directory run exits with the most severe per-file
  outcome, ordered `5 > 4 > 1 > 3 > 0`. `VerifyOutcome::combine`.

## 8. Recursive contracts

An atom is *recursive* when it lies on a cycle of the atom call graph. The
graph has an edge for every call in the body and in the contracts (`requires`
and `ensures` in every clause mode, labelled or not), for direct calls and for
static `call(atom_ref(f), ..)` calls. A self-loop is a cycle.
`verification/support/recursion.rs::recursive_scc` computes the strongly
connected component (SCC) of an atom.

Rules:

- **D1 (eligibility).** A recursive SCC is *eligible* exactly when every member
  declares an atom-level measure, either a single expression `decreases: M;` or
  a tuple `decreases: (M1, ..., Mk);`, whose components contain no calls other
  than `len(a)` for an own array parameter `a`, read no array elements, mention
  only that member's own parameters and contain no nested tuple (commas inside
  parentheses are tuple separators; commas inside `{...}` or `[...]`, such as
  match-arm separators, are allowed). Array and struct parameters may appear
  only as `len(a)` and `p.field`, respectively. All members must declare the
  same number of components. Each member also has no effects, no `ref mut` or
  `consume` parameters, is not `async`, has no type parameters, is at the
  default verified trust level, has no `ensures assume` clause, and has only
  scalar (`Int`- or `Bool`-sorted) parameters or one-dimensional arrays of
  unrefined scalar `Int`/`Bool` elements and structs whose fields are scalar
  and whose constraints and invariants are call-free; results remain scalar.
  A parenthesised single
  expression such as `(n)` or `(a + b)` is a one-component measure.
  `recursion.rs::member_unsupported_reason`,
  `recursion.rs::measure_components`.
- **D2 (congruent calls).** While the main verification of an atom runs
  (`executor.rs::verify_inner`), a call to a member `g` of an eligible SCC, from
  any caller, lowers to the application `rec_fn#g(args)` of one uninterpreted
  function per atom, instead of a fresh `call_<name>_<n>` constant. A scalar
  parameter contributes its value; an array parameter contributes the pair
  `(array, len_array)`, where `array` is the current caller-visible store chain
  from `__z3_arr_<param>`; and a struct parameter contributes its field values
  in declaration order. The length is a separate UF argument because Z3 arrays
  are total maps: equal array values do not imply equal separately modelled
  lengths. Passing only the array handle would therefore make calls with
  different lengths spuriously congruent, while passing the opaque struct
  handle would fail to expose the field values used by measures and contracts.
  Calls with equal expanded arguments therefore have equal results. Auxiliary
  contexts (spec validation, vacuity, property-based checks) keep fresh
  constants. Array and struct arguments are not constant-unfolded.
  `translator/context.rs::VCtx::callee_congruent`, `VCtx::rec_fn`.
  A call whose argument depends on a variable bound by an enclosing
  `forall`/`exists` is rejected first by `VCtx::reject_quantifier_dependent_call`,
  recursive calls included, so the enclosing clause is unverifiable (exit `3`)
  and no `rec_fn#` application or termination obligation is built for it.
  For congruent callees, that check also examines struct field values projected
  from the caller environment, not only the opaque struct handle.
- **D3 (assumed ensures).** At a congruent call the callee's caller-visible
  `ensures` is assumed as the implication
  `R(args) ∧ P(args) ⇒ CallerEnsures(args, rec_fn#g(args))`, where `R` is
  `contract_view.rs::caller_requires_obligation(g)`: the caller-view requires
  plus `g`'s top-level quantified requires conjuncts, and `P` is the callee
  parameter-domain fact. `P` says every array length is non-negative and
  includes every struct field constraint and invariant lowered against the
  call-site field values. For a call between two members of the same SCC, the
  antecedent also contains the path conditions at the call. The callee's
  `requires` is checked at the call site as usual; `P` guards only the
  congruent-ensures assumption, matching the facts assumed for the callee's
  parameters in its body. A recursive call reached while the callee's contract
  is already being instantiated uses the same application and does not
  instantiate the contract again.
  `translator/expr.rs::congruent_ensures_antecedent`.
- **D4 (termination obligation).** At every call from member `A` to member `B`
  of the same eligible SCC, in `A`'s body and in `A`'s `requires` and
  `ensures`, the verifier checks `0 <= M_A ∧ M_B(args) < M_A` under `A`'s
  body-view requires and the path conditions at the call, including the
  short-circuit guards of `&&`, `||`, and `if` inside a contract. For tuple
  measures `M_A = (A1, ..., Ak)` and `M_B = (B1, ..., Bk)` the check is the
  lexicographic order on non-negative tuples: every `Ai` is non-negative, and
  `B1 < A1 ∨ (B1 = A1 ∧ (B2 < A2 ∨ (B2 = A2 ∧ ... Bk < Ak)))`. A one-component
  measure gives exactly the single-expression check. Bit-vector measures are
  compared signed. If the check is not Unsat, or any pair of components lowers
  to incompatible sorts, the atom is rejected with `failure_type`
  `termination_measure_violation` (exit `1`) and a counterexample over `A`'s
  parameters. Checking contract-level calls is what rejects a specification
  such as `ensures: result == f(x) + 1;`, which would otherwise assume
  `f(x) == f(x) + 1`. `translator/expr.rs::termination_obligation_at_call`,
  `translator/expr.rs::termination_measure_obligation`.
- **D5 (ineligible SCCs).** Calls into an ineligible recursive SCC keep fresh
  constants, and a call reached while the callee's contract is already being
  instantiated gets an unconstrained result and skips the callee's contract. When
  the atom's own contract calls into its SCC, the verifier adds an advisory
  `recursive_contract_needs_decreases` (some member has no `decreases`) or
  `recursive_contract_unsupported` (any other D1 failure) diagnostic. Neither
  changes the verdict. `recursion.rs::recursive_contract_hint_diagnostic`.
- **D6 (cache).** The `decreases` text is part of the atom hash and the proof
  hash, and a callee's `decreases` and parameter refinement predicates are
  part of every caller's proof hash.
  `mumei-core/src/resolver/cache.rs`. These rules are enabled by
  `VERIFIER_POLICY_VERSION` 7, tuple measures by version 8, call-arity
  checking by version 9, constant-argument unfolding by version 10, and
  array/struct recursive-contract parameters by version 11.
- **D7 (constant-argument unfolding).** For congruent calls with arguments
  that simplify to constants, made by a caller outside the callee's SCC, the
  verifier adds instances of
  `R(c) ⇒ CallerEnsures(c, rec_fn#g(c))` for constant-argument applications
  found while lowering an instantiated `CallerEnsures`, where `R(c)` is the
  callee's caller-visible `requires` conjoined with its parameter refinement
  predicates at `c`. These instances are explored breadth-first, up to
  `CONSTANT_UNFOLD_DEPTH` (32) generations and `CONSTANT_UNFOLD_MAX_INSTANCES`
  (256) instances. If `R(c)` simplifies to false, the instance is neither
  assumed nor expanded. Calls deeper than the bound keep the D3 behavior, and
  SCC-internal calls are unchanged. Array and struct arguments are not
  unfolded because constant-argument keys cover scalar Int, bit-vector, and
  Boolean values only. See
  `mumei-core/src/verification/translator/expr.rs::unfold_constant_calls`.

## 9. Skipped checks, trust and proof reuse

The word “skipped” is not a verdict. Read the process exit code, the atom
status, and the evidence for the particular check. The classifications below
apply to source `mumei verify`; they do not describe native verification or
whether a proof certificate is acceptable to a downstream consumer.

### Fail closed: no successful verdict

| Path | What happens and where | Regression coverage |
|---|---|---|
| Malformed input module, including a required clause terminator hidden by `//` | Exit `4` before verification. [`try_load_and_prepare_with_full_options_and_persistence`](../src/pipeline.rs) calls the checked module parser; [`collect_until_semicolon_or`](../mumei-core/src/parser/item.rs) detects the next clause header. Expression text inside a correctly delimited contract is handled separately below. | [`hidden_terminator_does_not_swallow_an_ensures_clause`](../tests/test_clause_comment_corruption.rs) |
| Hard lowering/type error or unsupported atom-wide semantics | No success: ordinary verification errors reject (`1`). For example an unknown `semantics:` value is rejected before the solver, not silently given the default meaning. [`verify_inner_impl` and `lower_clause_with_skip`](../mumei-core/src/verification/executor.rs). | [`unknown_semantics_mode_is_rejected`](../tests/test_bitvec_i64.rs), [`lowering_failure_attributes_to_the_clause_owner`](../tests/test_clause_comment_corruption.rs) |
| Solver does not discharge a proof obligation | Solver Unknown, timeout and resource limit do not prove the atom (`3`, absent a harder failure). This is different from an obligation that was never lowered. [`is_solver_inconclusive` and `VerifyOutcome::from_counts`](../src/commands/verify.rs). | [`solver_unknown_without_counterexample_is_inconclusive`](../tests/test_verify_exit_codes.rs), [`direct_call_precondition_unknown_is_inconclusive`](../tests/test_call_precondition_unknown_fail_closed.rs) |
| Lean escalation | Finite-field atoms bypass Z3; unresolved finite-field/other solver-inconclusive candidates give exit `3`. Merely emitting an escalation artifact is not a proof. The open count in [`cmd_verify`](../src/commands/verify.rs) excludes candidates accepted by the Lean bridge and does not treat a candidate already proved by Z3 as open. See the [Lean acceptance contract](PROOF_CERTIFICATE.md#lean_verified-acceptance-contract). | [`undischarged_lean_escalation_candidate_is_inconclusive`](../tests/test_verify_exit_codes.rs), [`detects_finite_field_helpers_as_lean_bridge_fragment`](../tests/test_decidable_fragment.rs), [`verify_escalate_lean_rejects_stale_bridge_metadata`](../tests/test_escalation_bundle_emit.rs) |
| Missing or unusable ordinary import certificate under `--strict-imports` (also enabled by the strict profile) | The resolver requires eligible certificate evidence; importing a missing/stale certificate is an input error (`4`), not a skip. [`resolve_imports_recursive` and `mark_dependency_atoms_with_cert`](../mumei-core/src/resolver/imports.rs); [pipeline error mapping](../src/pipeline.rs). The implicit prelude is a separate path, below. | [`test_strict_imports_propagated_to_sub_imports`](../mumei-core/src/resolver.rs), [`generic_enum_dependency_hash_matches_strict_import_path`](../tests/test_cert_dependency_freshness.rs) |
| Passing atom relies on an import or implicit prelude contract without accepted certificate evidence | [`unproven_import_dependencies`](../mumei-core/src/verification/support/recursion.rs) scans direct and transitive body/contract call edges, including atom references and resource invariants reached by `acquire`. Since verifier policy 79 it also scans type-associated logical clauses — refined-type predicates, struct field `where` clauses, and struct invariants — for parameter/return types and struct literals, traversing nested struct fields, enum payload types, arrays, tuples, function types, and generic type arguments. Effect and capability `where` clauses are fixed string-constraint DSL fragments rather than logical contract clauses, so operators such as `starts_with` are not treated as atom calls. The atom is `unverifiable` (exit `3`) in the default profile; strict implicit-prelude use is an input error (`4`). Publication aborts on the same dependency. A proof rejection takes precedence. | [`uncertified_import_cannot_make_a_caller_successful`, `uncertified_import_in_a_resource_invariant_is_reported_at_acquire`, and `uncertified_import_in_type_associated_clauses_is_not_hidden`](../tests/test_verify_exit_codes.rs), [`publish_refuses_uncertified_import_in_a_struct_invariant`](../tests/test_publish_import_trusted_cert.rs) |

### Explicit unsupported-clause skip: `unverifiable`

| Path | What happens and where | Regression coverage |
|---|---|---|
| Contract expression does not parse, or the solver encoding cannot lower it | [`lower_clause_with_skip`](../mumei-core/src/verification/executor.rs) uses checked expression parsing and recognizes specific unsupported lowering errors. A skip carries the clause and reason; since #1781, any such skip prevents success (`unverifiable`, exit `3` unless a harder error takes precedence). [`verify_inner_impl` and `save_visualizer_report`](../mumei-core/src/verification/executor.rs) record the skip; [`verify_single_atom_inner` and `cmd_verify`](../src/commands/verify.rs) aggregate `skipped_clauses` and `skipped_clause_details`. A quantifier-dependent call in `requires` takes a direct unverifiable-error path instead of this diagnostic path. | [`test_executor_skips_nested_comparison_chain_clause_instead_of_reinterpreting_it`](../mumei-core/src/verification/tests.rs), [`verify_json_rejects_skipped_requires_on_default_and_strict_runs` and `verify_json_reports_skip_when_later_atom_succeeds`](../tests/test_unverifiable_cli.rs), [`call_on_bound_variable_in_requires_does_not_verify`](../tests/test_quantifier_calls.rs) |
| Cover query not run because its predicate or a `requires check` cannot be encoded | [Phase 7 of `verify_inner_impl`](../mumei-core/src/verification/executor.rs) marks that cover `unknown` and emits a clause skip, including bitwise cover predicates under Int semantics and unsupported tuple-result covers. The atom is not verified. This is not the same as a cover solver query that runs and returns Unknown, or a trusted atom that bypasses the phase. | [`bitwise_cover_without_bitvec_mode_is_unverifiable` and `tuple_result_cover_is_unverifiable`](../tests/test_cover_clauses.rs), [`quantifier_call_in_cover_is_unknown`](../tests/test_quantifier_calls.rs) |

**W1-5 example.** In `mumei-demo/evidence/machine-tv/pilot_{add,max,mul}.mm`,
the atoms use `requires: x >= 0 and y >= 0;`. The language uses `&&` for
conjunction; checked expression parsing sees `and` as an unexpected trailing
identifier. The entire requires was skipped. In default and strict runs the
pre-#1781 verifier returned `0 / success` for all three files; after #1781 it
returns `3 / unverifiable` with one requires skip per file and the reason in
`skipped_clause_details`.

### Legitimate reuse: no new solver run

| Path | What happens and where | Regression coverage |
|---|---|---|
| Project verification cache hit | [`VerificationCacheEntry::reusable_for`](../mumei-core/src/resolver/cache.rs) requires no skipped clauses, a matching proof hash (including dependencies, proof flags and verifier policy), and the linked Z3 version. [`verify_single_atom_inner`](../src/commands/verify.rs) may report `skipped (unchanged, cached)` and replay cover results. This is a positive proof reuse path **when the entry came from a proof**; the trust exceptions below can also enter the project cache. | [`cache_reuse_is_unchanged_and_cached_atoms_are_marked`](../tests/test_phase_artifacts.rs), [`verification_cache_reuse_requires_the_linked_z3_version`](../tests/test_verification_cache_z3.rs), [`cover_results_survive_verification_cache_hits`](../tests/test_cover_clauses.rs) |
| Shared proof store hit | [`ProofStore::lookup` and `read_valid_entry`](../mumei-core/src/resolver/proof_store.rs) check key inputs, permissions, digest, verified result and zero skipped clauses. Invalid or missing entries fall back to Z3. The CLI does not write trusted, unverified or Lean-candidate atoms to this store. | [`identical_modules_reuse_proof_and_certificate_provenance` and `invalid_records_warn_and_fall_back_to_z3`](../tests/proof_store_cli.rs), [`proof_store_does_not_record_partial_verification`](../mumei-core/src/resolver/proof_store.rs) |
| Import backed by an accepted certificate | [`verify_import_certificate` and `check_cert_for_atom`](../mumei-core/src/resolver/imports.rs) gate the resolver's verified marker; [`verify_single_atom_inner`](../src/commands/verify.rs) skips re-verifying an already marked atom. This reuses the accepted evidence, not an import source-hash match. If the certificate records trust, only that trust is carried forward (see §5); no new proof is produced. | [`strict_import_keeps_resource_free_module_certificate_proven`](../tests/test_cert_dependency_freshness.rs), [`test_mark_dependency_atoms_with_cert_unverified`](../mumei-core/src/resolver.rs) |

### Bounded cross-file session analysis

[`analyze_session_protocols`](../mumei-core/src/cross_spec/session_types.rs)
skips effects whose cross-file protocol exceeds the state or role limit.
[`cmd_verify`](../src/commands/verify.rs) reports those effects, bounds and
reasons in `session_analysis_skips` in both the main JSON and `cross_spec.json`.
The main JSON also includes a warning, and the run is `inconclusive` (exit `3`)
unless another check determines a stronger outcome. This is not a skipped
atom contract clause. Verifier policy 74 makes this outcome inconclusive
instead of successful. See
[`oversized_protocol_is_inconclusive_in_primary_json`](../tests/test_session_types.rs).

### Executed cover queries with an unknown result

[Phase 7](../mumei-core/src/verification/executor.rs) distinguishes an
executed query that returns Unknown from an unsupported clause that was never
queried. Under verifier policy 75, the former makes verification inconclusive
(exit `3`) unless a stronger outcome applies. The main JSON warns with
`cover_solver_unknown`; the atom report records an `unknown` solver result
and no witness. This is not a skipped contract clause, and proving the
postcondition in Lean cannot supply the missing reachability witness.
See [`executed_cover_unknown_is_inconclusive_in_primary_json`](../tests/test_cover_clauses.rs).

### Temporal effect merge probes skipped at the complexity limit

Under policy 78, a temporal effect merge probe skipped at its MIR complexity
limit produces a `temporal_merge_budget_exceeded` warning and an inconclusive
result (exit `3`) unless a stronger outcome applies. The skipped probe is
not evidence of compatible states and does not escalate to Lean. See
[`skipped_temporal_merge_probe_is_inconclusive_unless_refuted`](../tests/test_verify_exit_codes.rs).

### Other boundaries where exit 0 remains possible

These are **not** #1781 clause skips or positive proof reuse. They can produce
a successful process result without proving the specific skipped obligation.

| Path | Current behavior and evidence |
|---|---|
| Explicit trust or opt-out | [`write_body_skip_report`](../mumei-core/src/verification/executor.rs) reports when the body (and any cover) is bypassed for `trusted`, or when an `unverified` atom has trivial requires/ensures and no cover. The per-atom status is `trusted` or `unverified` with exit `0`, including on a project-cache hit. Unchecked trusted covers remain visible in main JSON when a later atom supplies the report ([`cached_trust_boundaries_keep_their_report_status_and_cover_warning`](../tests/test_cover_clauses.rs)). Shared-store exclusion and nontrivial covers are covered by [`failed_and_trusted_atoms_are_not_written` and `unverified_trivial_contract_is_neither_written_nor_reused`](../tests/proof_store_cli.rs) and [`unverified_atoms_do_not_skip_cover_checks`](../tests/test_cover_clauses.rs). Explicit `assume` is separate: the assumed clause is identified in certificate evidence (rule T1; [`certificate_records_assumed_clauses`](../tests/test_clause_trust_modes.rs)). |

Other conservative or advisory fallbacks are not evidence of a checked
obligation either. Ineligible recursive contract instantiation uses an
unconstrained result (rule D5; [`test_tri_without_decreases_fails_with_hint`](../tests/test_recursive_contract_decreases.rs)
checks the hint on a rejected case).

## Keeping this document in sync

The phase table in section 1 is compared against `PHASE_CONTRACTS` by
`mumei-core/tests/verifier_spec_doc.rs`, which runs in the `Verifier Spec`
workflow. The test reads the rows between the `phase-contracts:begin` and
`phase-contracts:end` markers and fails if a phase is added, removed, renamed,
reordered, or changes its requires, establishes, invalidates, or fidelity
entries. The `Implemented by` column is for readers and is not compared.

When you change a phase contract, update the table in the same PR; when you
change a rule elsewhere in this document, update the cited function too.
