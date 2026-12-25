---
layout: default
title: "Core Source Semantics v2 — Mumei"
description: "The versioned mathematical meaning and fail-closed admission boundary for a small pure scalar source subset."
---

# Core Source Semantics v2

Version: `mumei.core-source-semantics/v2`

## Purpose and boundary

This document fixes a read-only mathematical meaning for a deliberately small
`.mm` source subset. The Rust classifier
`mumei_core::core_semantics::classify_atom` reports whether an atom's syntax and
declared type context are admitted, plus the definedness obligations present
in the atom. Admission is not a solver verdict, proof that the solver encoding
is sound, proof of compiler or runtime correctness, termination evidence,
certificate validation, or a routing decision. It does not change
verification, certificates, caches, grades, or routing.

Admission is fail-closed. It reuses the source-HIR pure-scalar admission rules,
then rejects unresolved type context, required bit-vector semantics,
unrecognized `semantics:` values, and shadowed builtin scalar names. Division
and remainder are admitted with explicit definedness obligations. The
classifier does not establish that identifiers are bound, expressions are
well-typed, a contract is satisfiable, or any obligation has been discharged.
See [`source_hir_correspondence.rs`](../mumei-core/src/source_hir_correspondence.rs)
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

V2 applies these additional semantic boundaries:

1. An atom needing `BV(64)` semantics or carrying an unsupported `semantics:`
   value is outside v2. The shared helpers are
   `verification/fragment.rs::atom_requires_bitvector_semantics_in_module`
   and `unsupported_semantics_value`.
2. `/` and `%` are admitted. Their definedness requirements are reported in
   `definedness_obligations` rather than as admission exclusions.
3. If the module environment declares a type named `i64` or `bool` and that
   name is used directly in an atom signature or appears in its resolved
   refined-type chain, the atom is excluded as `builtin_scalar_type_shadowed`.
   This prevents a user declaration from being admitted by the scalar-name
   shortcut in `source_hir_correspondence.rs::scalar_type_domain`.

An unresolved or cyclic refined-type declaration is excluded rather than
treated as a constraint-free alias. Unit-bearing refinements are also
excluded by `source_hir_correspondence.rs::scalar_type_domain`. A `true`
classification is only shape admission; it does not replace name resolution,
type checking, or verification.

## Mathematical meaning

### Values and arithmetic

An `i64` value ranges from `-2^63` through `2^63 - 1`; `bool` values are
Boolean. The default verifier represents `i64` binders and numeric expressions
with the unbounded mathematical integer sort
(`verification/translator/z3_types.rs::param_z3_value`). Contracts retain
unbounded arithmetic. The `i64` annotation alone does not constrain values in
that verifier model to the signed range, so admission does not establish that
source/runtime values are in range.

In executable bodies, `+`, `-`, and `*` denote mathematical addition,
subtraction, and multiplication and are defined only when the result is in the
signed `i64` range. The result must not be interpreted as a wraparound or
panic value when it is out of range. When the corresponding definedness
obligation holds, the mathematical result agrees with the emitted 64-bit
operation.

The classifier reports `i64_arithmetic_no_overflow` if it finds `+`, `-`, or
`*` in the scanned clauses, body, covers, or refined signature predicates.
The verifier checks body arithmetic only when verification runs with
`--check-i64-overflow`; contract-clause arithmetic is interpreted over
unbounded `Int` and is not checked by that flag. The claim-graph projection
does not establish that verification ran or passed. Admission itself never
claims that the obligation holds. The flag's scope is documented at
`verification/translator/context.rs::VCtx::check_i64_overflow`, and its
Int arithmetic gate is the `Op::Add | Op::Sub | Op::Mul` arm of
`Expr::BinaryOp` in `verification/translator/expr.rs`.

Atoms opting into `semantics: bitvec` are outside v2. In that mode `i64` is a
64-bit bit-vector and arithmetic wraps; this is a different model, detected by
the shared fragment helpers, and is not silently folded into the default
mathematical-integer meaning.

### Division and remainder

For the default `Int` translator, division of nonzero operands truncates
toward zero, and remainder is `dividend - divisor * quotient`; a nonzero
remainder has the dividend's sign. The implementation is `truncated_div` /
`truncated_rem` in `verification/translator/expr.rs`. This matches signed
`sdiv` / `srem` for ordinary defined operands in
`mumei-emit-llvm/src/codegen/expr_emit.rs`.

The definedness obligations are:

| Obligation | Operators | Meaning and current verifier boundary |
| --- | --- | --- |
| `divisor_nonzero` | `/`, `%` | The divisor must be nonzero. The verifier's division-safety check checks it only when verification runs and passes; the claim graph does not establish that it did. |
| `signed_division_no_overflow` | `/` only | The quotient must be in the signed `i64` range; this rules out `i64::MIN / -1`. The current Int verifier does not discharge it, even with `--check-i64-overflow`, so it remains an explicit assumption. |

Outside these definedness conditions, v2 assigns no source meaning; it does
not invent wraparound or a panic value. When all applicable obligations hold,
the mathematical and emitted results agree.

For `i64::MIN % -1`, the mathematical remainder and emitted result are both
zero; the LLVM emitter substitutes a safe divisor before `srem` for this case
(`mumei-emit-llvm/src/codegen/expr_emit.rs`). `%` alone therefore does not add
`signed_division_no_overflow`.

The CLI regression `division_definedness_probe_documents_current_verifier_checks`
in `tests/test_check_i64_overflow.rs` records the current Int-mode behavior:
guarded division passes both with and without `--check-i64-overflow`, including
the possible `i64::MIN / -1` input. The integer translator's `/` arm in
`verification/translator/expr.rs` and the flag's `+`, `-`, `*`-only gate show
why that flag does not discharge signed division overflow. A future verifier
check for this case would change verification behavior and requires a
`VERIFIER_POLICY_VERSION` bump; it is outside this semantics-version change.

### Comparisons and Boolean operations

Integer comparisons use mathematical integer ordering in the default `Int`
`source_hir_correspondence.rs::scalar_type_domain` and
`verification/translator/constraints.rs::apply_refinement_constraint`.
Only predicates from the declared scalar expression subset are admitted.

### Panic, abort, casts, arrays, and nontermination

Explicit panic/abort operations, casts, arrays and array bounds, effects and
effect-state transitions are outside v2. The admitted AST has no such
construct; calls and other unsupported expressions are rejected by
`source_hir_correspondence.rs::supported_expr` / `supported_stmt`.

Loops and atom calls (including recursive calls) are outside v2, so the
subset's syntax has no explicit nontermination construct. Classification is
not a termination proof and makes no general progress or runtime claim. The
verifier specification separately distinguishes body verification from
termination (`docs/VERIFIER_SPEC.md`; `docs/LANGUAGE.md`, "Recursive
Contracts").

## Definedness obligations and exclusions

`CoreSemanticsAdmission.definedness_obligations` is a stable, sorted,
deduplicated list. It is descriptive only: admission does not run the
verifier, discharge an obligation, or change any verdict. The current
obligations are:

| Obligation | Added when | Discharge boundary |
| --- | --- | --- |
| `divisor_nonzero` | Any `/` or `%` occurs. | `definedness obligation divisor_nonzero is checked by the verifier's division-safety check only when verification runs and passes; this graph does not establish that it did` |
| `i64_arithmetic_no_overflow` | Any `+`, `-`, or `*` occurs. | `definedness obligation i64_arithmetic_no_overflow is checked only for body arithmetic and only when verification runs with --check-i64-overflow; contract-clause arithmetic is interpreted over unbounded Int and is not checked; otherwise 64-bit wrapping runtime arithmetic is not preserved` |
| `signed_division_no_overflow` | Any `/` occurs. | Not discharged by current Int verification, even with `--check-i64-overflow`; it remains an assumption. |

Other exclusions remain fail-closed: bit-vector semantics and bitwise
operators use `bitvector_semantics_required`, unsupported `semantics:` values
use `unsupported_semantics_value`, and shadowed builtin scalar types use
`builtin_scalar_type_shadowed`. Source-HIR admission reasons are also
preserved. There is no longer a division/remainder exclusion.

## V1 history

V1 reported every atom containing `/` or `%` as outside the subset because its
partial runtime meaning was unresolved. V2 admits those operators and
serializes the definedness obligations above; it does not change verifier
behavior or claim that the obligations have been discharged.
