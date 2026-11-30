# MAX_DEPTH = 48 gate evaluation (follow-up to the token-limit raise)

Date: 2026-11-30
Context: after raising the machine-TV bounded-profile source token limit
256 → 512 (#1588), the same question was asked of the bracket-nesting
depth gate `MAX_DEPTH = 48` in `mumei-core/src/semantic_contract.rs`:
is it an unmotivated conservative cap, and should it be raised?

## Verdict: keep 48 — no raise

Unlike the token limit, the depth gate is **not** a cost cap without
evidence; it is a stack-safety guard with a real protective function,
and there is no observed demand for a larger value.

## What the gate actually does

`MAX_DEPTH` is enforced in three places with two distinct roles:

1. `bounded_source_tokens` — admission gate on bracket nesting in the
   source text (`(`, `[`, `{` depth).
2. `source_stmt` / `source_expr` — recursion depth guards inside the
   Z3 encoding traversal, protecting against stack overflow on deeply
   nested ASTs.

Bracket depth in the source correlates directly with AST depth, which
correlates with encoder recursion depth. The two roles are coupled by
construction: the admission gate ensures the recursion guard never
fires in practice, and together they bound worst-case stack use to
what any thread — including small default-stack embedding threads —
survives.

## Demand analysis

Measured maximum bracket depth across real contracts:

- `std/*.mm` (356 atoms): deepest file is `list.mm` at depth **6**
- mumei-demo proof specimens: deepest observed depth **5**

Depth 48 already provides ~8× headroom over the deepest real contract.
The mutation-hardened specimens that motivated the token raise
(PY03-D01/D02/D06, RS01-D06) were excluded by *token count*, not
depth: their strengthened transfer-function equalities are wide, not
deep. No consumer has reported a depth-gate exclusion.

## Cost measurements (raising is cheap but pointless)

A scratch build with `MAX_DEPTH = 256` was probed with deeply nested
parenthesized arithmetic:

| nesting depth | result | accept-object time |
|---|---|---|
| 45 (under current gate) | accepted | 0.096s |
| 100 (needs raise) | accepted | 0.089s |
| 200 (needs raise) | accepted | 0.098s |

Deep nesting costs nothing measurable — verification time stays flat
because nesting adds structure, not solver hardness. The production
CLI verifies on the 256 MiB worker thread (#1557), so depth-200
recursion is far inside the safe margin.

## Risk analysis (why raising is not free)

The gate's protective value is for consumers that do **not** run on
the large-stack worker thread: library embeddings, test threads
(2 MiB default), and any downstream user of `mumei-core` as a crate.
The `source_evidence` test crash fixed in #1588 demonstrated exactly
this class: inputs admitted by a wider gate overflow small-thread
stacks even when production is unaffected. Raising 48 → 256 would
widen the adversarial input class that small-stack consumers must
survive, for zero observed benefit.

Raising would also interact with parser recursion: nested brackets
recurse in the parser before the encoder ever runs, and the parser
has no independent depth limit — the admission gate *is* the parser's
protection.

## Conclusion

The token limit and the depth limit look symmetric but are not. The
token cap excluded real, legitimate contracts (demonstrated demand,
zero protective function against anything but solver time, which the
escalation budget already caps). The depth cap excludes nothing
observed in practice and protects small-stack consumers from parse
and encode recursion overflow. Keep `MAX_DEPTH = 48`; revisit only if
a real contract hits the gate.
