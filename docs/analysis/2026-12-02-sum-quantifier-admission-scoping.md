# Gap B — `sum` quantifier native-bundle admission: scoping report

Date: 2026-12-02. Follow-up to the PY02-D05 array memory modeling scoping
(`2026-12-02-array-memory-modeling-scoping.md`), which deferred Gap B as a
separate encoder workstream. This report scopes it using direct probes
against current develop.

## Empirical confirmation of the gate

Probe fixtures (with a compliant `main` atom present):

- `sum(k, 0, n, k)` in ensures, scalar-only atom — **rejected** at
  `extract_pure_i64_module_contracts` (`native bundle rejected: unsupported
  or invalid module source`, collapsed at `native_bundle.rs:983`).
- `result == parts[0]` in ensures over an array parameter — **passes
  admission** (fails later at source verification, unrelated). Array access
  in clauses is already inside the encoder profile.

So the blocker is exactly the quantified aggregation, not arrays in clauses.

## Where the rejection lives — and why it exists

`sum(k, lo, hi, expr)` in a clause is an `Expr::Call("sum", ...)` — not a
`forall_constraints` AST node, so the line-4172 annotation gate is *not* the
blocker. The rejection comes from the contract encoder itself:

1. **Verification path** (`verification/translator/expr.rs:4640`): `sum`/
   `count` lower to Z3 quantifiers over the **mathematical Int** encoding,
   and are explicitly *rejected* under `--bitvec-i64`
   ("sum/count are only supported in the Int encoding"). The bound variable
   is a fresh Z3 `Int`, the range condition is `lo <= k < hi`, and the body
   is encoded once inside the quantifier scope.
2. **Native-bundle / bounded-recheck encoder** (`semantic_contract.rs`
   `encode_expr`/`encode_call`): the leaf model is **bitvector**-based
   (fixed-width `BV` terms with hardware-exact wrap semantics) and
   *unrolled/bounded* rather than quantified. `HirExpr::Call` sites lower to
   uninterpreted `mumei_call_<name>` sibling-call functions; `sum` is not a
   sibling atom, so it falls out of the supported expression subset
   ("hir expression" / extraction failure upstream).

This is a semantic mismatch, not an oversight: the two encodings exist for
different consumers. Verification reasons about mathematical integers with
quantifier instantiation; machine-TV and bounded recheck must match the
compiled machine code bit-for-bit, where no quantifier exists — only the
unrolled loop iterations the emitter actually produced.

## Scope of the widening

The encoder cannot adopt the verifier's quantifier lowering: Z3 quantifiers
over Int contradict the bitvector bounded model both in width semantics
(wraparound) and in decidability. The viable design space:

### Option 1 — bounded unrolling of the sum (aligned with the encoder's nature)

Encode `sum(k, lo, hi, f(k))` as a bounded fold: for loop-trip bounds already
in place elsewhere (`max_unroll` discipline), expand to
`ite(0 < hi-lo, f(lo) + f(lo+1) + ... , 0)` over a capped window, with the cap
surfaced as an explicit admission assumption. Work items:

- clause-time expansion in the HIR/bounded encoder (or a pre-pass rewriting
  sum to a recursive/folded form the encoder already supports)
- interaction with `hi` non-literal bounds: a symbolic `n` means the expansion
  length is data-dependent — this is the hard case, and it is *the* PY02-D05
  case. Options: (a) admit only literal-bounded sums initially (covers little),
  (b) parameterize by a declared cap `n <= CAP` from requires and encode the
  triangular sum with per-index `ite(k < n, f(k), 0)` guards — encoding size
  grows linearly in CAP, solver pressure is the cost risk
- consistency pins: the verify path (quantifier/Int) and the recheck path
  (bounded/BV) must agree on in-scope instances — a differential pin suite is
  required, since wraparound divergence (Int vs BV overflow of the partial
  sums) is a soundness-bearing semantic gap, not a detail
- emitter side: none — the emitter already compiles loops; admission widening
  is encoder-only. But machine-TV of the loop body shape still needs Gap A
  (SIB lifter) — see below.

Estimated scope: **1.5–3 weeks** for option (b) with cap-dependent encoding,
dominated by solver-pressure validation and the Int/BV divergence pins, not by
the mechanics. Option (a) is days but admits almost nothing real.

### Option 2 — recursive-sum refinement as a library pattern (no encoder change)

Document/encode `sum` contracts via a recursive helper atom
(`sum_rec(parts, k)` with `ensures: result == if k == 0 then 0 else parts[k-1] + sum_rec(parts, k-1)`)
which is quantifier-free and inside today's profile, and treat the quantifier
form as syntactic sugar lowered to the recursive contract before extraction.
This converts the problem into a lowering correctness proof (sugar ⟂ recursion
equivalence — itself a verification problem) rather than new encoder semantics.
Estimated scope: **1–2 weeks**, with the equivalence proof obligations the
same kind of independent-reference work Gap A requires. Risk: recursion in
contracts interacts with the bounded encoder's call-site modeling
(uninterpreted call sites — recursion depth is invisible), which may make the
encoding vacuous unless carefully pinned.

### Option 3 — defer indefinitely

The quantifier-aggregate contract style is one authoring choice; loop
invariants over explicit accumulator atoms cover much of the same ground
today. Bench impact of full PY02-D05 closure remains one case (59/71).

## Relationship to machine-TV (independent of admission)

Even with admission widened, machine-TV acceptance of the PY02-D05 loop is a
**separate** problem owned by Gap A: the compiled loop's SIB scaled-index
loads are outside the lifter today. The two gaps compose multiplicatively —
both must close for the bench case. However their correctness arguments are
independent: admission widening is a contract-encoding soundness question
(does the BV encoding faithfully bound the Int-quantified semantics), TV is a
memory-model lifter question (does the disassembly encoding match the IR
memory semantics). Neither blocks the other's development, and either alone
delivers partial value (admission widening helps non-loop sum contracts too;
Gap A helps non-quantified loop-array contracts).

## Recommendation

1. **Defer active implementation; prefer Option 2 as the next scoping target
   if investment is approved.** Option 1(b)'s solver-pressure risk is the
   same class of cost that makes multi-week ratings uncertain, and its
   width-divergence pins are subtle. Option 2 reuses existing encoder
   semantics but needs a careful vacuity analysis of recursive contract
   encoding before commitment — a bounded investigation (~2-3 days) can
   decide feasibility.
2. If a decision is needed now: the honest estimate for Option 1(b) is
   1.5–3 weeks with meaningful soundness-review surface; benefit is limited
   to quantified-aggregation contracts plus one bench case. Rate
   **medium-value/high-cost** — behind Gap A in priority.
3. Whatever the choice, the Int-verifier/BV-recheck divergence on partial-sum
   overflow must be documented as an explicit admission assumption — silent
   semantic gaps in contract encodings are exactly what the admission
   profile exists to prevent.
