# Self-call verification gap (issue #1522): cause analysis and fix design

Date: 2026-11-30. Status: fixed in the accompanying PR.

## Reproduction

```text
atom constructor(same_token: bool, owner_zero: bool) -> bool
    requires: true;
    ensures: same_token == true => result == false;
    body: {
        constructor(same_token, owner_zero)
    }
```

Before the fix this verified as `success`. The postcondition is false for
`same_token == true`: the body is a same-argument self-call, which never
produces a value — it certainly cannot evidence `result == false`. The
stronger probe `atom helper(x: i64) -> i64 ... ensures: result > x; body:
helper(x)` also verified, and `result > x` is unsatisfiable for *any* total
function, so the circular reasoning accepts literally impossible contracts.

## Cause analysis

The verifier has two treatments for calls into a recursive call cycle (SCC):

1. **Congruent recursive contracts** — when every SCC member declares
   `decreases` and the shape is supported, cycle-internal calls become
   `rec_fn#` applications with a per-call termination obligation
   `0 <= M_A && M_B(args) < M_A`. This is sound: the callee contract is only
   assumed for *strictly decreasing* measure values (the induction
   hypothesis). Empirically, the repro with `decreases: 0` added is correctly
   refuted with `termination_measure_violation`.
2. **Legacy treatment** — atoms on a cycle that do not take the congruent
   path. For the scalar `NeedsDecreases` shape, the call encoding assumed the
   callee's own contract at the call site. Since the contract being assumed
   is the very one being proven, this is circular reasoning: the ensures
   clause constrains the call result, the body returns that result, and the
   postcondition check passes trivially. The only surface signal was a
   severity-`hint` diagnostic (`recursive_contract_needs_decreases`), which
   never affects the verdict.

The unsupported-shape legacy path (arrays/structs/`ref mut`/consumes) is
treated differently in this PR for pragmatic blast-radius reasons, but note
an important caveat surfaced in review: the legacy direct-call encoding
(`expr.rs` around the `recursive_instance` check) skips the callee-ensures
assumption only while the callee's own contract is already being
instantiated. Atoms verified outside such an instantiation — the usual case
for a self-call in one's own body — may still pick up circular assumptions
even on unsupported shapes. The unsupported-shape tests pass because their
fixtures carry weak `ensures` clauses that do not exploit circularity, not
because the encoding is fresh. Tightening the unsupported-shape boundary
(structural recursion on ADTs, measure-bearing recursion over supported
shapes) is follow-up design work tracked separately; this PR establishes
the gate for the scalar `NeedsDecreases` shape where the circularity was
demonstrated, and ordering fixes ensure atoms the congruent machinery could
never handle are not wrongly rejected.

## Fix design

Fail closed at verification time in `verify_inner_impl`: when the atom is on
a recursive call cycle, the congruent-recursive setup did not engage
(`current_scc` unset), and the SCC eligibility is `NeedsDecreases`, return a
verification error explaining that recursion without termination evidence
cannot be verified, and that every cycle member needs a `decreases` clause.
Unsupported shapes remain ungated because their fresh-result encoding is
sound.

The boundary matches the soundness argument exactly: the gate fires only
where circular contract assumption can occur. Atoms that merely *call into*
a cycle from outside (e.g. `use_q`) are not gated — they already fail closed
through the callee's own encoding.

## Behavior changes

- Self-calls and mutual recursion without `decreases` on every member:
  previously could verify (unsound) — now a hard verification error.
- Contract-edge-only cycles (recursive call inside a quantified `requires`
  clause): previously `unknown` for the cycle atom — now `failed` with the
  same gate message. Still fail-closed; the verdict is more honest because
  the cause is identified instead of inconclusive. The caller outside the
  cycle (`use_q`) keeps its `unknown` verdict through the unsupported
  quantified-contract encoding.

## Regression pins

- `test_self_call_without_decreases_fails_closed` — the issue #1522 repro.
- `test_self_call_impossible_postcondition_fails_closed` — `result > x` via
  self-call.
- `test_mutual_recursion_without_decreases_fails_closed` — two-member cycle.
- Non-vacuity: all three fixtures verified `success` before the fix
  (reproduced on origin/develop), so the pins discriminate the fix.
- Legitimate recursion with `decreases` still verifies
  (`test_tri_with_decreases_verifies` and the rest of the decreases suite,
  75/75 passing); `std/contracts.mm` smoke-verifies clean.
