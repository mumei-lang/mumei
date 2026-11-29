# Nested branch composition in verification: architecture, measured limits, and directions

Date: 2026-11-30. Scope: code investigation plus probe measurements of how
nested `if`/`else` composition behaves in the Z3 verifier — path explosion,
havoc interaction, and branch-condition independence (issue #1514 long-term
item). Analysis only; no implementation changes.

## 1. Architecture: ite-merge values with path-condition-aware check sites

Source-level verification does **not** path-split. The encoding is a hybrid
(`mumei-core/src/verification/translator/expr.rs`):

- **Value encoding: exact ite-merge.** Both branches of an `if` are
  translated on isolated clones of the variable environment, then merged
  pointwise per variable as `ite(cond, then_val, else_val)`. The result
  value is `cond.ite(t, e)`. Because the merge is pointwise and exact,
  value correlations across nested branches are fully preserved — there is
  no path explosion in the control-flow sense and no precision loss for
  plain integer/boolean values.
- **Check sites: path-condition aware.** A `path_cond_stack` accumulates
  the enclosing branch guards (`c` for then, `¬c` for else, compositional
  across nesting). Callee `requires` checks, division/shift domain checks,
  termination obligations, and loop-invariant base cases inside branches
  all assert the accumulated guards in the solver query before checking
  the obligation. So a call under `if x >= 0` may rely on `x >= 0` to
  satisfy the callee precondition.
- **Side-table merging by agreement.** Type bindings, struct/enum binding
  types, and local lambda resolutions survive the merge only where both
  branches agree; a disagreeing lambda rebind is dropped (post-branch
  calls then fail closed rather than picking one side).

## 2. Probe evidence (all probes run with caches disabled)

### 2.1 Correctness — the composition is precise where it matters

| Probe | Shape | Result | Reading |
|---|---|---|---|
| p2dead | inner branch infeasible (`x > 5` outer, `x < 5` inner) calls a callee whose `requires` is unsatisfiable in context | **success** | requires check is vacuously correct on infeasible paths — guards accumulate compositionally |
| p3corr | nested branches yielding 0/1, `ensures: result == 1 \|\| result == 0` | **success** | ite-merge preserves exact value correlation |
| p3corrneg | same shape, wrong postcondition `result == 1` | **failed** | non-vacuity: the check is not trivially satisfied |
| p5loop | `while` with invariant nested two levels deep | **success** | path conditions reach loop-invariant base cases as designed |
| p6shadow | variable reassigned to a violating value on one nested path | **failed** | per-variable ite-merge tracks each path exactly |

### 2.2 The hard limit: stack overflow at modest nesting depth

Realistic linear-text nesting (`if x > k { <nested> } else { 0 }`, source
size linear in depth):

| depth | result |
|---|---|
| 10 | success (0.07s) |
| 12 | **stack overflow (abort)** for then-branch nesting with the inner result used in arithmetic |
| 20 | **stack overflow** even for pure tail-position then-nesting |
| 50 | **stack overflow for pure arithmetic nesting with no branches at all** |

The crash is not branch-specific: it is the general recursion depth of the
parser/translator chain on the 8 MiB main-thread stack. Nested branches hit
it early because each `if` level recurses through several large frames
(expr → stmt → branch-env cloning). **Any deeply nested real-world code —
state-machine validators, decoder chains — reaches this wall far before any
solver-side complexity matters**, and the failure mode is an opaque abort
(SIGABRT, no diagnostic), not a verification error.

### 2.3 Term-growth stress in reuse-heavy shapes

A worst-case shape where each nesting level reuses the inner result in both
branches (source size itself exponential, so partially confounded):

| depth | wall time |
|---|---|
| 10 | 0.25s |
| 12 | 1.38s |
| 14 | 13.8s |

The control shape (nesting in the else-tail without reuse) stays flat
(~0.2s at depth 24) when it does not crash. Reading: when values flow
through many merge points and are reused afterwards, the ite DAG depth
compounds per level; Z3 then works on deeply nested ite chains. The solver
scaling is better than naive path enumeration (no 2^n path blowup for
realistic shapes) but reuse-heavy value webs do degrade superlinearly.

## 3. What is exact, what is lost

**Exact**: integer/boolean values and their correlations across arbitrary
nesting; feasibility of check-site obligations; per-variable merge precision.

**Lost or degraded**:

1. **Type/lambda agreement merging.** Control-flow-dependent type
   refinement and lambda resolution survive only where both branches
   agree — a deliberate fail-closed trade, but a precision ceiling for
   branch-dependent higher-order or typed code.
2. **No encode-time dead-branch pruning.** Infeasible inner branches are
   still fully translated and merged; correctness is recovered at check
   sites through the guards, but the encoding cost is paid regardless.
3. **The recursion-depth wall** (section 2.2) — practical composition depth
   is capped far below what the value encoding could otherwise handle.

## 4. Improvement directions (not implemented)

Ordered by leverage:

1. **Kill the stack overflow first.** Either run verification on a
   large-stack worker thread (the standard Rust fix — `std::thread::Builder::stack_size`,
   used by many compilers), or make the hot expr/stmt translation paths
   explicitly defunctionalized/iterative for the deep cases. The thread
   fix is small and mechanical; the abort-into-diagnostics conversion
   (depth guard with a clean error) is the minimum viable alternative.
2. **Depth guard with a real error message.** Even before raising the
   limit, a nesting-depth check that reports "expression nesting too deep
   at …" instead of SIGABRT is a correctness-of-UX fix.
3. **Encode-time feasibility pruning.** Cheap syntactic contradiction
   detection on accumulated guards (`x > 5` vs `x < 5`) could skip
   translating dead inner branches entirely, saving solver work on
   branch-heavy defensive code.
4. **Reuse-shape term compression.** If real workloads hit the 2.3 cliff,
   consider introducing fresh intermediate symbols at merge points
   (AIG-style structural hashing / let-binding the merges) to keep the
   DAG shallow instead of nesting ite chains.

## 5. Honest caveats

- The 2.3 measurement is partially confounded by exponential source size;
   it evidences a real solver-stress regime, not a user-reachable linear-text
   scenario. The linear-text wall is the stack overflow, which hits first.
- Probes are single atoms on one machine; treat absolute times as indicative.
- Havoc interaction beyond the loop-invariant base case (e.g. loops whose
  bodies themselves contain nested branch merges) was not probe-covered and
  is a candidate for a follow-up.
