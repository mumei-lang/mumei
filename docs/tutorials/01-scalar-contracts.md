---
layout: default
title: "Tutorial 1: Scalar Contracts"
description: "In 10 minutes: write a contract, read a counterexample, fix it, and verify within scope."
---

# Tutorial 1: Scalar contracts (10 minutes)

Next: [Triage and repro](02-triage-and-repro.md)

You need a `mumei` binary ([onboarding](../ONBOARDING.md)). In a source checkout,
`cargo run -- verify <file>` works too.

## 1. State the contract

- `requires`: what the caller must guarantee.
- `ensures`: what the atom must guarantee. `result` is the return value.

Save as `withdraw.mm`:

<!-- mumei-verify: withdraw.mm exit=1 -->
```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

## 2. Verify and read the counterexample

```sh
mumei verify withdraw.mm
```

The command exits `1`. Among its output:

<!-- mumei-output: withdraw.mm -->
```text
outcome: refuted
violated clause: ensures `result >= 0`
counterexample inputs for 'withdraw': amount = 1, balance = 0
`amount <= balance` [validated for this atom; review caller impact]
```

Withdrawing `1` from a balance of `0` satisfies `requires` but returns `-1`.

## 3. Fix

The missing rule is "you cannot withdraw more than you have". Add it to
`requires`; leave `ensures` as it was. Save as `withdraw_fixed.mm`:

<!-- mumei-verify: withdraw_fixed.mm exit=0 -->
```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0 && amount <= balance;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

```sh
mumei verify withdraw_fixed.mm
```

It exits `0`:

<!-- mumei-output: withdraw_fixed.mm -->
```text
'withdraw': verified ✅ [scope: i64=int/unbounded, f64=exact-rational, effects=none]
verified within the declared scope
not established: runtime behavior outside the solver model
```

## 4. What "verified" means here

- **Proved:** for all inputs satisfying `requires`, `result >= 0`.
- **Shifted to the caller:** `amount <= balance`. `requires` is not a runtime check.
- **Not covered:** `i64` is modeled as an unbounded integer, so this run says
  nothing about machine overflow. See [Language Reference](../LANGUAGE.md) and
  [Verifier Specification](../VERIFIER_SPEC.md).
