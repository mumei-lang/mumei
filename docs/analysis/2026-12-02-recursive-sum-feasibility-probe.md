# Gap B Option 2 feasibility probe — recursive-sum refinement: NEGATIVE

Date: 2026-12-02. Timeboxed feasibility probe of Option 2 from
`2026-12-02-sum-quantifier-admission-scoping.md` (recursive-sum refinement as
a library pattern + sugar lowering of `sum(k,...)`), focused on the flagged
risk: vacuity under uninterpreted call-site modeling.

**Verdict: not feasible as scoped.** The "no encoder change" premise is false,
and the vacuity risk is structural rather than incidental. Probes below.

## Probe results (current develop)

| probe | shape | verify | native-bundle admission |
|---|---|---|---|
| rec0 | recursive atom, no `decreases`, trivial contract | fails (missing termination evidence — correct, non-vacuous) | passes admission; rejected at source verification |
| rec1 | same atom **with** `decreases: n` | **passes** | **rejected at admission**: "unsupported or invalid module source" |
| nonrec | array param, no recursion | passes | passes admission |

The decisive rows:

1. **`decreases` itself is outside the admission profile** — line 4178 of
   `semantic_contract.rs` rejects any atom carrying `decreases`, `invariant`,
   `max_unroll`, `trace_id`, clause modes/labels, covers or spec metadata
   ("semantic modes, assumptions or annotations outside profile"). The *only*
   form of recursion the verifier can soundly reason about is exactly the form
   admission refuses. Option 2 was premised on the recursive pattern being
   "inside today's profile"; it is not.

2. **The vacuity question answers itself structurally.** Suppose admission
   were widened for `decreases`. The bounded encoder models call sites as
   uninterpreted `mumei_call_<name>` functions. The recursive contract
   `result == parts[k-1] + sum_rec(parts, k-1)` then encodes the recursive
   call as an opaque application. A bounded, non-inductive encoding has
   exactly two outcomes:
   - the recursive occurrence is constrained by nothing (no unfolding) →
     the postcondition is unprovable (sound but useless), or
   - the contract is assumed at the recursive site to prove itself →
     circular/vacuous (useless and unsound-looking).
   There is no middle ground without an induction principle, which the
   bitvector bounded encoder does not have and cannot cheaply acquire —
   `decreases` gives termination, not inductiveness of the encoding.

3. Verify-side recursion working (rec1 passes) does not transfer: the verify
   path reasons over mathematical Int with its own recursion handling; the
   native-bundle encoder is the bitvector leaf model where the same trick is
   unavailable.

## Cost re-estimate for Option 2 as it actually stands

- admit `decreases`/`max_unroll` annotation family (encoder-visible
  termination measures — new profile surface)
- design a bounded unfolding discipline for recursive calls with cap +
  per-depth guards — *this is the same encoding machinery as Option 1(b)'s
  cap-dependent unrolling*, now with recursion-depth instead of range width
- vacuity pins: prove the unrolling is not circular at every cap
- sugar lowering of `sum` into the recursive shape, plus the sugar⟂recursion
  equivalence proof obligations

Total: converges to Option 1(b)'s cost (1.5–3 weeks) *plus* the recursion
machinery, strictly dominated. Option 2's apparent cheapness was an artifact
of the wrong premise.

## Updated recommendation

1. **Close the Option 2 line of investigation** — negative result, no further
   probe spend justified.
2. The choice is now binary: Option 1(b) cap-bounded unrolling of the
   quantifier (1.5–3 weeks, solver-pressure risk, Int/BV divergence pins) or
   Option 3 defer. Given one bench case (PY02-D05, 59/71) plus non-loop
   quantified-aggregate contracts as the total benefit, **defer remains the
   recommendation**; revisit if quantified-aggregate contracts become a
   recurring authoring need in consumer pilots.
3. Sugar lowering has no independent value: lowering to a recursive shape the
   encoder cannot admit changes nothing.

Probe artifacts: `/tmp/rec0.mm`, `/tmp/rec1.mm`, `/tmp/nonrecfull.mm` on the
authoring session VM; all reproducible in under a minute against develop.
