# GO02-D01 machine-TV inconclusive analysis: nonlinear dividend at the NIA wall

Date: 2026-11-30
Context: final remaining machine-TV inconclusive specimen, re-measured on
post-#1591/#1592 develop (R1 Int re-encoding + xor/not/neg/udiv/urem
coverage). Related: [TS02-D05 hardness](2026-11-30-ts02-machine-tv-magic-multiplier-hardness.md),
[magic-multiplier structural relief](2026-11-30-magic-multiplier-structural-hardness-relief.md),
[bounded-input feasibility](2026-11-30-bounded-input-proof-feasibility.md).

## Verdict: true solver hardness at the nonlinear-arithmetic wall — no implementation fix is currently cost-effective

## Reproduction (develop post-#1592)

Full GO02-D01 specimen (`percentileAt` calling `pick` with a clamped
division index): machine-code TV inconclusive after ~33s, escalation
budget exhausted. R1 and the vocabulary extension did **not** resolve it.

## Isolation ladder (all on the same binary)

| probe | shape | result | time |
|---|---|---|---|
| p1 | `(n*pct+99)/100 - 1` alone, n<1000 | accepted | 25.8s |
| p2 | + nested clamp conditionals | accepted | 43.4s |
| p3 | + `n == 0` branch, unbounded n | accepted | 66.9s |
| p5 | call mechanics only (`pick(n, 0)`) | accepted | 0.1s |
| p6 | full shape incl. call, n < 100 | accepted | 44.5s |
| p8 | full shape incl. call, n < 2^31 | **inconclusive** | 33.0s |
| full | original specimen, unbounded n | **inconclusive** | 33.2s |

## What is exonerated

1. **Call composition.** `pick` matches as an uninterpreted call site on
   both sides exactly as designed; call mechanics cost 0.1s in isolation
   (p5), and the full shape including the call is accepted when the
   input domain is small (p6).
2. **Branch/clamp structure.** Nested conditionals around the division
   add wall time but are provable (p2, p3).
3. **Missing converter vocabulary.** R1 + xor coverage are in place and
   firing; the query reaches the solver tiers with full operator support.

## Root cause

The dividend of the constant division is `n*pct + 99` — a product of
**two variables**. The magic-multiplier encoding multiplies the dividend
by the magic constant, producing a cubic nonlinear term `M·n·pct`. The
resulting query sits in nonlinear integer arithmetic beyond the reach of
both the BV tiers (bit-blasting 64-bit nonlinear multiplication) and the
Int re-encoding tier (QF_NIA at this width). Input width dominates
exactly as in TS02-D05: n < 100 (7 bits) proves in 44s, n < 2^31 does
not prove at all within the 30s BV + 20s Int escalation budgets.

R1 helps linear magic structures (dividend linear in one variable —
`M·x` is linear). Here the dividend is already nonlinear before the
magic multiply, so neither tier linearizes the query.

## Why this is not the divisor-sweep case

The `sweep_equal_terms` machinery substitutes dividend terms it can
prove globally equal within the Int tier. Proving the source dividend
`n*pct+99` equal to its LLVM-encoded counterpart *is* the same nonlinear
problem — the sweep cannot circularly bootstrap it.

## Options considered

1. **Congruence/cut decomposition** (substitute the dividend as a fresh
   variable on both sides before the magic proof): this is the correct
   structural fix — the magic division of a fresh variable is linear and
   trivially provable, and the dividend equality is a much simpler
   arithmetic problem — but it requires cross-side structural alignment
   of subterm computations, the same multi-day project previously
   backlogged after the TS02-D05 congruence prototype. The cost/benefit
   is unchanged: one specimen does not justify it.
2. **Larger escalation budgets**: rejected — 33s is already the worst
   wall-clock in the pipeline, and p3 shows marginal queries can cost
   67s even when they succeed; scaling budgets scales worst-case cost
   for every consumer.
3. **Consumer guidance** (the honest resolution): contracts whose
   division dividends are products of two variables sit at the NIA wall.
   Narrowing input domains helps only when the bound is genuinely small
   (7 bits proven, 31 bits not), so unlike TS02-D05 the realistic fix is
   restructuring — e.g. precomputing the percentile index in a separate
   atom whose contract states the clamped bounds, letting the division
   proof isolate — though even that cannot escape the nonlinear core,
   and consumers should expect honest inconclusive here.

## Recommendation

Record as a structural solver-hardness limit. No verification-semantic
change is sound or cost-effective today; revisit if the congruence
decomposition project is ever funded. The specimen corpus should treat
GO02-D01 machine-TV inconclusive as the expected honest outcome rather
than a coverage gap.
