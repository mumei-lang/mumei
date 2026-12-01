# Structural recursion over recursive ADTs: design for sound termination evidence

Status: design proposal (docs-only PR). Context: issue #1522 follow-up, stage (3)
of the fail-closed recursion plan. Related: PR #1543 (the `NeedsDecreases`
soundness gate), PR #1545 (`verified_merge_sort` measure), issue #1544
(cache invalidation).

## Problem

Recursive functions over algebraic data types — the canonical example is
`list_len` recursing on the tail of a `Cons` cell — cannot participate in
congruent recursive contracts today:

1. Enum-typed parameters are an *unsupported shape* for the congruent
   machinery (`member_unsupported_reason` covers the shapes it cannot
   encode), so adding `decreases` does not make them eligible.
2. Even if it did, there is no measure syntax over ADT structure a user
   could write: the natural measure (the depth/size of the data) is not an
   integer expression of the parameters.
3. The #1543 gate deliberately does not fire for unsupported shapes, so
   these atoms keep the legacy treatment. But review of that PR established
   that the legacy path is not demonstrably circularity-free: the encoding
   skips the callee-ensures assumption only while the callee's contract is
   already being instantiated, which is not the case for a self-call inside
   the atom's own body. Unsupported-shape recursion may therefore depend on
   circular reasoning in exactly the same way; today's fixtures simply do
   not exploit it.

So the current state is a soundness debt with the worst of both worlds:
recursion that is *actually* terminating by construction cannot be verified
soundly, while its unsound verification continues to produce evidence.

## Key observation

Structural recursion on ADTs terminates by construction. Algebraic data
type values are finite trees; a recursive call whose recursive argument is
a strict substructure of the input value (e.g. `tail` obtained by matching
`L::Cons(_, tail)`) cannot recurse infinitely, because each call descends
to a strictly smaller finite tree. No numeric measure is needed: the
well-foundedness comes from the data structure itself, as in Coq/Agda/Lean
structural recursion.

## Design options

### Option A: substructure-based termination admission (recommended)

Extend the recursion analysis to admit a cycle-internal call as terminating
when **every** recursive call in the cycle passes, for at least one
recursive-ADT parameter, an argument that is a *strict substructure* of the
caller's corresponding parameter — where substructure is established
syntactically through `match` bindings:

- `tail` bound by matching `L::Cons(_, tail)` on parameter `l` is a strict
  substructure of `l`.
- Nested matches chain: a substructure of a substructure is still one.
- Any other argument shape (the parameter itself, a reconstructed value, a
  different variable) fails the check.

Atoms admitted this way get congruent-style treatment: the callee contract
may be assumed at the recursive call because termination no longer depends
on a numeric measure — the induction hypothesis is justified by
well-founded descent on the finite tree. The termination obligation per
recursive call collapses to the syntactic substructure check, performed
statically rather than in Z3.

A per-call check alone is not sufficient: if each call may shrink a
*different* parameter, a cycle can ping-pong — `(2, 1) → (1, 2) → (2, 1)`
satisfies "some argument shrinks at every call" without ever terminating.
The analysis must therefore fix, per SCC, a single tracked parameter
position (or a fixed lexicographic order over positions) and require the
strict-substructure descent on that position at **every** recursive call
inside the cycle.

Soundness argument: the logic is exactly the justification structural
recursion has in type theory; the only implementation risk is the
substructure analysis being too loose, so the check must err on the side of
rejection.

Blast radius: recursive ADT atoms that do not fit the pattern (recursion on
reconstructed values, or any non-structural recursion) remain on the legacy
path — which should then be re-evaluated honestly (see open question
below). Note that multiple recursive calls combining results — e.g.
recursing into both children of a binary tree and adding the outcomes — do
satisfy the substructure rule, since every call descends; if the initial
implementation excludes them anyway, that exclusion is a conservative
implementation-scope constraint, not a termination requirement, and must be
documented as such.

### Option B: user-written size measures

Add a builtin `size(x)` measure function over ADT values so users can write
`decreases: size(l)`. This keeps the existing numeric-measure machinery but
requires encoding ADT sizes in Z3 — significant new encoding work, since
the verifier currently has no depth/size model for enum values. Level-
skipping recursion (e.g. descending to a grandchild) is already covered by
Option A's nested-match chaining, so it is not a differentiator. Option B's
real advantage is recursion whose descent is semantically valid but not
syntactically visible — for example recursing on a reconstructed value that
is provably smaller but not a match-bound substructure — at the price of a
solver-checked size model. The common case is structural anyway.

### Option C: fail closed on all non-congruent cycles

The maximally honest near-term option: admit that unsupported-shape legacy
recursion is unproven circular reasoning and reject it, accepting the
feature regression for recursive ADTs (test fixtures like
`test_recursive_adt_positive.mm` would fail) until Option A lands. Not
recommended as the end state, but it is the correct posture if the legacy
path cannot be bounded — see the open question.

## Recommendation

Adopt Option A as the design direction, implemented in stages:

1. Substructure analysis pass over the atom body collecting, per recursive
   call, whether a strict-substructure argument exists for some recursive
   ADT parameter. Pure source analysis, no solver — mirrors how
   `recursive_scc` already works.
2. SCC eligibility gains a new variant (or the `Unsupported` reason is
   refined) so that all-structural cycles become eligible for congruent
   contracts without a numeric measure.
3. Regression pins, aligned with the staging above: `list_len`-style
   structural recursion verifies soundly. What happens to non-structural
   recursion depends on how the open question below is settled, and the
   pins must match that decision: failing the substructure check is not the
   same as rejecting verification. If the legacy path is confirmed circular
   and gated first, recursion on reconstructed values (`L::Cons(x, tail)`
   passed instead of `tail`) and same-argument ADT self-calls fail closed;
   if the legacy path is kept temporarily, those cases merely stay
   ineligible for congruent treatment and the pins assert the absence of
   circular contract assumption instead of a hard failure.

## Open question the implementation must settle

Whether the legacy treatment for *remaining* non-structural recursive ADT
cycles is circular in practice, and if so whether it must fail closed even
before Option A lands. The review evidence on #1543 (the
`recursive_instance` mechanism) strongly suggests circularity is possible
for any non-congruent cycle regardless of shape. If confirmed, the correct
sequencing is: land the gate extension first (fail closed on unsupported
shapes too), then re-admit structural recursion through Option A — never
leaving a window where circular reasoning produces verification evidence.

## Implementation outcome (2026-11-30)

Implemented in the accompanying PR in simplified form, after probe evidence
established a fact the original design missed: **the legacy encoding is
already sound for terminating recursion**. Structural descent means the
recursion terminates, and assuming the callee contract at the recursive call
is then exactly ordinary induction — no congruent `rec_fn` machinery is
needed for these atoms. The implementation therefore consists of:

1. Extending the fail-closed gate to every non-congruent cycle (scalar,
   unsupported-shape, async — circularity probe-verified across all three
   with impossible-postcondition self-calls), and
2. Admitting cycles where every recursive call passes a strict substructure
   at one fixed parameter position — the syntactic check described in
   Option A — purely as a gate-side admission, with the legacy encoding
   unchanged.

Re-probe results: structural `list_len` verifies, same-argument ADT
self-calls and async `max_unroll` circular self-calls fail closed, and the
pre-existing positive ADT fixtures pass unchanged. Non-structural recursive
ADT cycles fail closed until further design work.

## Provenance

Written under the standing instruction to proceed with recommended
decisions (「途中判断対応は全て推奨対応で進めてください」), as stage (3) of
the parent-approved staged plan for issue #1522.
