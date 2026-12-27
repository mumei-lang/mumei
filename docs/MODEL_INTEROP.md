---
layout: default
title: "State-Transition Model Interoperability"
description: "Map TLA+/Quint state invariants and actions to verified Mumei atoms."
---

# State-transition model interoperability

Keep the system model in TLA+ or Quint. Use Mumei to check the implementation
of individual transitions against contracts derived from that model. This is a
manual mapping, not a model import or an equivalence check.

## Map a bounded counter

Start at `0` and allow increments only below `3`. The explicit `Next` action is
disabled at `3`.

```tla
EXTENDS Integers
VARIABLE n
Init == n = 0
Inc  == n < 3 /\ n' = n + 1
Next == Inc
Inv  == n \in 0..3
```

In Quint, the corresponding `init` and `step` are actions and `inv` is a predicate:

```quint
module boundedCounter {
  var n: int
  action init = n' = 0
  action step = all { n < 3, n' = n + 1 }
  val inv = 0 <= n and n <= 3
}
```

| Model | Mumei contract |
| --- | --- |
| `Init` / `init` | `init_counter()` returns the initial state. Its `ensures` checks `result == 0` and `Inv(result)`, the base case. |
| `Inv` / `inv` | Write `n >= 0 && n <= 3` in the transition's `requires` for the old state and the same bounds on `result` in `ensures` for the new state. |
| `Next` / `step` | For each action, put its enabling guard (`n < 3`) alongside `Inv(n)` in `requires`. Put the update (`result == n + 1`) and `Inv(result)` in `ensures`. The argument is the old `n`; `result` represents `n'`. For multiple actions, map each disjunct separately and include unchanged fields in its postcondition. |

From the repository root, run:

```sh
mumei verify examples/model_interop/bounded_counter_refuted.mm
mumei verify examples/model_interop/bounded_counter_verified.mm
```

The [refuted version](../examples/model_interop/bounded_counter_refuted.mm)
omits the guard. It accepts `n = 3` and returns `4`, violating `result <= 3`
(exit `1`). The [repaired version](../examples/model_interop/bounded_counter_verified.mm)
adds the model's guard without weakening the postcondition (exit `0`). The
caller must establish the guard before calling; `requires` is not a runtime
guard, nor does this atom implement stuttering at `3`.

## What the proof covers

The verified initializer establishes the invariant, and the verified increment
preserves it for one enabled step under Mumei's default unbounded-integer
model with no effects. To lift this to system safety, check that concrete
initial states satisfy `Init` under the state mapping and every concrete step
maps to `Next` or allowed stuttering. Check state representation, guard enforcement,
updates, and whether actual runtime interleavings preserve the step semantics.
If claiming equivalence rather than one-way refinement, check correspondence in
both directions. Mumei does not perform these checks here. Single-step proofs
do not establish fairness, progress, or distributed-protocol liveness; check
those separately in the system model and justify their implementation assumptions.
