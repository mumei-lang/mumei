# Scalar Beachhead Examples

Self-contained `.mm` pairs showing Mumei's scoped verification loop (**refuted → repaired → verified within scope**) for the scalar beachhead.

Browse interactively: [Shareable Scalar Examples](../../docs/scalar-examples/index.html) ([GitHub Pages](https://mumei-lang.github.io/mumei/docs/scalar-examples/)).

## Examples

| Example | Refuted (exit 1) | Repaired (exit 0) | Solver finding |
| --- | --- | --- | --- |
| Balance guard (`withdraw`) | [`withdraw_refuted.mm`](withdraw_refuted.mm) | [`withdraw_verified.mm`](withdraw_verified.mm) | `amount = 1, balance = 0` violates `result >= 0`; candidate `amount <= balance` |
| Nonzero divisor (`safe_div`) | [`safe_div_refuted.mm`](safe_div_refuted.mm) | [`safe_div_verified.mm`](safe_div_verified.mm) | Division by zero (`dividend = 0, divisor = 0`); candidate `denom != 0` |
| Interval bounds (`clamp`) | [`clamp_refuted.mm`](clamp_refuted.mm) | [`clamp_verified.mm`](clamp_verified.mm) | `hi = -1, lo = 0, x = -1` violates `result <= hi`; candidate `lo <= hi` |
| Contradictory spec (`discount_price`) | [`contradictory_spec_refuted.mm`](contradictory_spec_refuted.mm) | [`contradictory_spec_verified.mm`](contradictory_spec_verified.mm) | `requires` unsatisfiable (`price > 100 && price < 50`); no implementation counterexample claimed |

## Run locally

```sh
mumei verify examples/scalar_beachhead/withdraw_refuted.mm
mumei verify examples/scalar_beachhead/withdraw_verified.mm
```

To emit a counterexample replay fixture (`.repro.json` and `.repro.mm`):

```sh
mumei verify examples/scalar_beachhead/withdraw_refuted.mm --emit repro
```

## Scope and what is NOT established

- **Established (verified files):** checked contract obligations under `[scope: i64=int/unbounded, f64=exact-rational, effects=none]`.
- **Not established:** 64-bit machine overflow behavior (unless verified in bitvector mode), runtime behavior outside the solver model, host-language equivalence, or trusted/skipped/inconclusive boundaries.
- **Replay boundary (`--emit repro`):** finite counterexample replay reproduces one failing input under the recorded model profile; it is never a deductive proof.
