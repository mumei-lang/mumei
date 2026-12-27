---
layout: default
title: "Tutorial 3: State-Transition Mapping"
description: "Map a TLA+/Quint Init, Next and Inv to Mumei atoms, and know what that does not prove."
---

# Tutorial 3: State-transition mapping

Previous: [Triage and repro](02-triage-and-repro.md)

Mumei does not read TLA+ or Quint. You translate by hand, then Mumei checks the
atoms you wrote. Background: [model interoperability](../MODEL_INTEROP.md).

## 1. The model

A semaphore with two permits. `held` counts permits in use.

```tla
EXTENDS Integers
VARIABLE held
Init    == held = 0
Acquire == held < 2 /\ held' = held + 1
Release == held > 0 /\ held' = held - 1
Next    == Acquire \/ Release
Inv     == held \in 0..2
```

The same model in Quint:

```quint
module semaphore {
  var held: int
  action init = held' = 0
  action acquire = all { held < 2, held' = held + 1 }
  action release = all { held > 0, held' = held - 1 }
  action step = any { acquire, release }
  val inv = 0 <= held and held <= 2
}
```

## 2. The mapping

| Model | Mumei |
| --- | --- |
| `Init` | An atom returning the initial value; `ensures` states `Init` and `Inv(result)`. |
| Each disjunct of `Next` | One atom. The argument is `held`, `result` is `held'`. |
| Action guard | `requires`, together with `Inv(held)`. |
| Primed assignment | The `body`, and `result == ...` in `ensures`. |
| `Inv` | Bounds on the argument in `requires` and on `result` in `ensures`. |

## 3. Forget a guard

Save as `release_unguarded.mm`:

<!-- mumei-verify: release_unguarded.mm exit=1 -->
```mumei
atom release(held: i64) -> i64
    requires: held >= 0 && held <= 2;
    ensures: result == held - 1;
    ensures: result >= 0 && result <= 2;
    effects: [];
    body: held - 1;
```

<!-- mumei-output: release_unguarded.mm -->
```text
violated clause: ensures `result >= 0 && result <= 2`
counterexample inputs for 'release': held = 0
`(result >= 0 && result <= 2) || (held == 0)` [review-only, weakens contract]
```

Releasing with nothing held gives `held' = -1`. Do not take the suggested
exception: it gives up `Inv`.

## 4. The full mapping

Add the model's guard (`held > 0`). Save as `semaphore.mm`:

<!-- mumei-verify: semaphore.mm exit=0 -->
```mumei
atom init_held() -> i64
    requires: true;
    ensures: result == 0;
    ensures: result >= 0 && result <= 2;
    effects: [];
    body: 0;

atom acquire(held: i64) -> i64
    requires: held >= 0 && held <= 2 && held < 2;
    ensures: result == held + 1;
    ensures: result >= 0 && result <= 2;
    effects: [];
    body: held + 1;

atom release(held: i64) -> i64
    requires: held >= 0 && held <= 2 && held > 0;
    ensures: result == held - 1;
    ensures: result >= 0 && result <= 2;
    effects: [];
    body: held - 1;
```

```sh
mumei verify semaphore.mm
```

<!-- mumei-output: semaphore.mm -->
```text
'init_held': verified
'acquire': verified
'release': verified
```

## 5. Epistemic boundaries

**Established:** the initial value satisfies `Inv`, and each atom preserves it
for one step taken with its guard true, under unbounded integers and no effects.

**Not established:**

- That your atoms match the TLA+/Quint model. A guard stricter than the model's,
  or a missing action, can still verify.
- That the running system only calls an atom when its guard holds (`requires` is
  not a runtime check).
- Atomicity and interleaving: two concurrent `acquire` calls reading the same
  `held` are outside this proof.
- Liveness, fairness and deadlock freedom. Check those in TLC or Quint.
- Machine-integer behavior of the host implementation.
