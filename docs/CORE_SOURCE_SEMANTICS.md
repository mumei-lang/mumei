---
layout: default
title: "Core Source Semantics v1 — Mumei"
description: "The versioned mathematical meaning and fail-closed admission boundary for a small pure scalar source subset."
---

# Core Source Semantics v1

Version: `mumei.core-source-semantics/v1`

## Purpose and boundary

This document fixes a read-only mathematical meaning for a deliberately small
`.mm` source subset. The Rust classifier
`mumei_core::core_semantics::classify_atom` answers only whether an atom's
syntax and declared type context are admitted by this subset. It is not a
solver verdict, a proof that the solver encoding is sound, a proof of compiler
correctness, runtime correctness, termination evidence, certificate
validation, or a routing decision. It does not change verification,
certificates, caches, grades, or routing.

Admission is fail-closed. It reuses the source-HIR pure-scalar admission rules,
then rejects unresolved type context, any required bit-vector semantics,
unrecognized `semantics:` values, and division or remainder. The classifier
does not establish that identifiers are bound, expressions are well-typed,
or a contract is satisfiable. See
[`source_hir_correspondence.rs`](../mumei-core/src/source_hir_correspondence.rs)
and [`core_semantics.rs`](../mumei-core/src/core_semantics.rs).

## Declared subset

The starting syntactic domain is exactly
`SOURCE_HIR_PURE_SCALAR_PROFILE` /
`SOURCE_HIR_INPUT_DOMAIN` in
[`source_hir_correspondence.rs`](../mumei-core/src/source_hir_correspondence.rs):

- individual atoms with explicit scalar `i64` or `bool` parameter and return
  types, or resolved refined types whose base is scalar `i64` or `bool`;
- plain `requires`, `ensures`, and `cover` clauses, plus refinement predicates,
  made from numeric literals, variables, parentheses, and supported
  arithmetic, comparison, and Boolean binary operators;
- bodies made from numeric literals, variables, the same supported binary
  operators, `let` bindings, nested statement blocks, and `if` expressions.

The supported arithmetic operators are `+`, `-`, `*`, `/`, and `%`; comparisons
are `==`, `!=`, `<`, `<=`, `>`, and `>=`; Boolean operators are `&&`, `||`, and
`=>`. The source-HIR admission implementation is
`source_hir_correspondence.rs::supported_expr` / `supported_stmt`; it rejects
power, bitwise operators, calls, arrays, expression blocks, assignments,
loops, aggregates, and other AST forms. It also requires explicit parameter
and return annotations, a verified trust level, no generic parameters or
where-bounds, no non-empty effect/resource annotations or async metadata, no
ownership/reference parameters, and no clause assume/check modes.

V1 applies two additional semantic exclusions to that starting profile:

1. An atom needing `BV(64)` semantics or carrying an unsupported `semantics:`
   value is outside v1. The shared helpers are
   `verification/fragment.rs::atom_requires_bitvector_semantics_in_module`
   and `unsupported_semantics_value`.
2. Any `/` or `%` occurrence in the admitted clauses, body, or a refined
   scalar predicate is outside v1. The default integer translator models
   truncation toward zero and has definedness checks, but the runtime exceptional
   cases are not given a common total meaning here (see below).
3. If the module environment declares a type named `i64` or `bool` and that
   name is used directly in an atom signature or appears in its resolved
   refined-type chain, the atom is excluded as `builtin_scalar_type_shadowed`.
   This prevents a user declaration from being admitted by the scalar-name
   shortcut in `source_hir_correspondence.rs::scalar_type_domain`.

An unresolved or cyclic refined-type declaration is excluded rather than
treated as a constraint-free alias. Unit-bearing refinements are also excluded
by `source_hir_correspondence.rs::scalar_type_domain`. A `true` classification
is only shape admission; it does not replace name resolution, type checking, or
verification.

## Mathematical meaning

### Values and arithmetic

In the default integer verification encoding, `i64` binders and numeric
expressions are represented by the unbounded mathematical integer sort, while
`bool` binders use the Boolean sort. The mapping is implemented by
`verification/translator/z3_types.rs::param_z3_value`; the checked-in
`i64` annotation does not by itself constrain an integer to the signed
64-bit range in that encoding.

Within this mathematical model, `+`, `-`, and `*` are ordinary integer
addition, subtraction, and multiplication. They do not wrap in that model.
This is a known semantic gap to emitted execution: the LLVM emitter lowers
these operations to plain integer add/subtract/multiply
(`mumei-emit-llvm/src/codegen/expr_emit.rs`), and source `i64` machine values
use 64-bit two's-complement wrapping. The optional overflow-check machinery
does not make wrapping the default (`verification/translator/context.rs`,
`verification/translator/expr.rs`); the escalation metadata also records the
`integer_overflow_bridge` gap in
`verification/types.rs::semantic_gap_notes_for_rules`. Thus the mathematical
meaning of this profile is explicit, but an in-subset classification or proof
does not establish that a potentially overflowing execution preserves it.
For example, `inc(x) = x + 1` is admitted by the source classifier, while a
proof of `result > x` in the unbounded model says nothing about its behavior at
the machine maximum.

This v1 does not admit bitwise operators or atoms opting into `semantics:
bitvec`. In that mode `i64` is a 64-bit bit-vector and arithmetic wraps; this
is a different model, detected by the shared fragment helpers, and is not
silently folded into the default mathematical-integer meaning.

### Division and remainder

For the default `Int` translator, the mathematical quotient for nonzero
divisors truncates toward zero, and remainder is
`dividend - divisor * quotient`; a nonzero remainder has the dividend's sign.
The implementation is `truncated_div` / `truncated_rem` in
`verification/translator/expr.rs`. This avoids Z3 integer division's
Euclidean behavior and matches signed `sdiv` / `srem` for ordinary defined
operands in `mumei-emit-llvm/src/codegen/expr_emit.rs`.

The following edge cases are deliberately unspecified by this source-semantics
version and cause fail-closed exclusion of every atom using `/` or `%`:

- **Divisor zero:** the verifier checks or defers a nonzero-divisor obligation
  (`verification/translator/expr.rs`), but emitted signed division/remainder
  has no v1 runtime value for a zero divisor. This document does not invent an
  abort or panic value.
- **`i64::MIN / -1`:** the unbounded-integer model can produce the mathematical
  quotient `2^63`; emitted signed LLVM division is undefined for this pair.
  The verifier has an explicit signed bit-vector guard for the pair in
  `verification/translator/expr.rs`, but that does not define the default
  unbounded-`Int` runtime behavior. For `i64::MIN % -1`, the mathematical result
  and emitted result are both zero; the LLVM emitter substitutes a safe divisor
  before `srem` for this case (`mumei-emit-llvm/src/codegen/expr_emit.rs`).

The classifier has no path-condition proof with which to establish that either
exceptional case is unreachable. Therefore it rejects all occurrences rather
than treating a written precondition as already proved.

### Comparisons and Boolean operations

Integer comparisons use mathematical integer ordering in the default `Int`
encoding; equality and inequality compare the translated scalar values.
Boolean conjunction, disjunction, and implication denote the corresponding
logical connectives. The supported operator set comes from
`source_hir_correspondence.rs::supported_expr`; the translator lowers scalar
comparisons and connectives in `verification/translator/expr.rs`. This is a
meaning for well-typed operands only; classification does not type-check them.

### Bodies, `requires`, and `ensures`

For a well-typed admitted body, `let` binds the value of its initializer,
statement blocks evaluate their statements in order, and an `if` evaluates the
selected branch under its condition. These forms are admitted by
`source_hir_correspondence.rs::supported_stmt` and represented in HIR by
`mumei-core/src/hir.rs`.

For plain clauses, `requires` is the precondition assumed for body and
postcondition reasoning. `ensures` is the postcondition to establish over the
body's value bound as `result`. The verifier specification defines its body
context as requires plus the encoded body and retains the body result for
postcondition checks (`docs/VERIFIER_SPEC.md`, phases 4–6;
`mumei-core/src/verification/executor.rs`). Clause assume/check trust modes
are outside this subset (`docs/LANGUAGE.md`, "Clause trust modes").

### Cover

A `cover` predicate asks whether a state satisfying the precondition and body
can reach that predicate; it is a reachability query, not a correctness
postcondition and does not prove the body correct. This matches
`docs/LANGUAGE.md`, "Cover Clauses", and phase 7 in
`docs/VERIFIER_SPEC.md`. The source-HIR profile admits only the same scalar
expression fragment for a cover.

### Refinement types

A resolved scalar refinement contributes its predicates as constraints on the
same underlying mathematical scalar value: parameter refinements are assumed,
and a refined return is checked as an implicit postcondition on `result`.
Alias-chain predicates are composed. This is the behavior documented in
`docs/LANGUAGE.md`, "Refinement Types", and implemented by
`source_hir_correspondence.rs::scalar_type_domain` and
`verification/translator/constraints.rs::apply_refinement_constraint`.
Only predicates from the declared scalar expression subset are admitted.

### Panic, abort, casts, arrays, and nontermination

Explicit panic/abort operations, casts, arrays and array bounds, effects and
effect-state transitions are outside v1. The admitted AST has no such
construct; calls and other unsupported expressions are rejected by
`source_hir_correspondence.rs::supported_expr` / `supported_stmt`. Division
exceptions are excluded separately above, not reinterpreted as panic or abort.

Loops and atom calls (including recursive calls) are outside v1, so the
subset's syntax has no explicit nontermination construct. Classification is
not a termination proof and makes no general progress or runtime claim. The
verifier specification separately distinguishes body verification from
termination (`docs/VERIFIER_SPEC.md`; `docs/LANGUAGE.md`, "Recursive
Contracts").

## Known semantic gaps and exclusions

| Item | V1 treatment | Evidence |
| --- | --- | --- |
| `i64` overflow | Mathematical addition/subtraction/multiplication are unbounded in the default proof model; execution uses wrapping machine operations. No runtime-preservation claim; no overflow check is implied by admission. | `mumei-core/src/verification/translator/z3_types.rs::param_z3_value`; `mumei-emit-llvm/src/codegen/expr_emit.rs`; `mumei-core/src/verification/types.rs::semantic_gap_notes_for_rules` |
| `/` or `%` with zero divisor | Runtime value unspecified; all atoms containing either operator are excluded. | `mumei-core/src/verification/translator/expr.rs` (`div_zero_obligations`, `truncated_div`, `truncated_rem`); `mumei-emit-llvm/src/codegen/expr_emit.rs` |
| Signed `i64::MIN / -1` | Default mathematical division and emitted signed division differ; `/` is excluded. `%` also remains excluded by the division/remainder admission rule, although its emitted result for this pair is zero. | `mumei-core/src/verification/translator/expr.rs` (division-safety checks); `mumei-emit-llvm/src/codegen/expr_emit.rs` |
| Bit-vector semantics and bitwise operators | Outside v1; fail-closed with `bitvector_semantics_required`. | `mumei-core/src/verification/fragment.rs::atom_requires_bitvector_semantics_in_module` |
| Unknown `semantics:` value | Outside v1; fail-closed with `unsupported_semantics_value`. | `mumei-core/src/verification/fragment.rs::unsupported_semantics_value` |
| Shadowed `i64` or `bool` type name | Outside v1 when referenced directly or through a signature type's alias chain; fail-closed with `builtin_scalar_type_shadowed`. | `mumei-core/src/core_semantics.rs::atom_references_shadowed_builtin_scalar`; `mumei-core/src/source_hir_correspondence.rs::scalar_type_domain` |
| Panic/abort and nontermination | Outside v1; no behavior is assigned and classification does not prove their absence at runtime. | `mumei-core/src/source_hir_correspondence.rs::supported_expr` / `supported_stmt`; `docs/VERIFIER_SPEC.md` |

Exclusion strings are stable snake_case identifiers. They consist of the
source-HIR admission reasons plus `bitvector_semantics_required`,
`unsupported_semantics_value`, and
`division_or_remainder_semantics_unresolved`, and
`builtin_scalar_type_shadowed`. The classifier sorts and deduplicates them so
repeated calls on the same atom and module environment produce the same result.
