---
layout: default
title: "Tutorial 2: Triage and Repro"
description: "Read failure_triage, judge repair candidates, and replay a counterexample."
---

# Tutorial 2: Triage and repro

Previous: [Scalar contracts](01-scalar-contracts.md) ·
Next: [State-transition mapping](03-state-transition-mapping.md)

## 1. Read `failure_triage`

A refuted run prints a triage block. `--json` carries the same information under
`structured_feedback.failure_triage`. Save as `withdraw.mm`:

<!-- mumei-verify: withdraw.mm exit=1 --emit repro -->
```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

```sh
mumei verify withdraw.mm --json
```

Excerpt of `structured_feedback.failure_triage`:

<!-- mumei-json: withdraw.mm /structured_feedback/failure_triage -->
```json
{
  "category": "contract_violation",
  "outcome_class": "refuted",
  "weakening_warning": false,
  "repair_candidates": [
    {
      "clause": "amount <= balance",
      "kind": "add_precondition",
      "validation": "validated",
      "weakens_contract": false
    }
  ]
}
```

- `outcome_class`: what the solver run means. `refuted` comes with concrete inputs.
- `validated`: the atom verified with the candidate applied. It does **not** show
  that existing callers satisfy the new precondition, or that you intended it.
- Nothing edits your source. You decide whether to apply a candidate.

## 2. Heed `[review-only, weakens contract]`

Here the body is off by one. Save as `weak.mm`:

<!-- mumei-verify: weak.mm exit=1 -->
```mumei
atom increment_negative(x: i64) -> i64
    requires: x < 0;
    ensures: result < 0;
    effects: [];
    body: x + 1;
```

```sh
mumei verify weak.mm
```

<!-- mumei-output: weak.mm -->
```text
counterexample inputs for 'increment_negative': x = -1
`(result < 0) || (x == -1)` [review-only, weakens contract]
```

This "repair" carves the failing input out of the guarantee. It is not validated,
and applying it promises callers less. Fix the body, or tighten `requires`
(`x < -1`) if `-1` was never a legal input.

## 3. Emit a repro

Using `withdraw.mm` from step 1:

```sh
mumei verify withdraw.mm --emit repro --report-dir reports
mumei verify reports/withdraw.repro.mm   # exits 1 again
```

`reports/withdraw.repro.json` records the inputs, violated clause, fidelity and
model profile:

<!-- mumei-json: reports/withdraw.repro.json -->
```json
{
  "schema": "mumei.counterexample_repro/v1",
  "atom_name": "withdraw",
  "violated_clause": "result >= 0",
  "minimized_inputs": { "amount": "1", "balance": "0" },
  "fidelity": "exact"
}
```

`reports/withdraw.repro.mm` pins those inputs as constants:

<!-- mumei-output: reports/withdraw.repro.mm -->
```text
atom repro_withdraw() -> i64
ensures: result >= 0;
body: (0 - 1);
```

A replay checks **one input** under the recorded model profile. It is not a
proof: a passing replay never shows the absence of bugs. Details:
[CLI reference for replay](../CLI.md#replay-a-scalar-counterexample).
