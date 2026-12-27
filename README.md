# Mumei

Mumei uses Z3 to verify contracts against modeled semantics and report counterexamples and evidence.

- [L0–L4 learning and documentation path](https://mumei-lang.github.io/mumei/docs/README.html#learning-and-documentation-path)
- [Browser Playground walkthrough](https://mumei-lang.github.io/mumei/docs/README.html#l1-try-browser-playground)

## Verify a contract

Install with [Homebrew](https://brew.sh/), or see [other installation options](docs/CLI.md#installation).

```sh
brew install mumei-lang/mumei/mumei
```

Save this as `withdraw.mm`:

```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

```sh
mumei verify withdraw.mm
```

1. **Inspect the counterexample.** With `balance = 0` and `amount = 1`, the result violates `result >= 0`. The report labels the scope: this run models `i64` as unbounded integers, not machine arithmetic.
2. **Repair the contract.** If overdrafts are invalid caller inputs, add `&& amount <= balance` to `requires`. Keep the postcondition unchanged.
3. **Re-verify and inspect the evidence.** Run the same command again. Check that `withdraw` is verified within the declared scope. The result does not establish machine-level overflow safety or correctness outside the contract.

## Go deeper

- [CLI guide](docs/CLI.md) · [Full command and option reference](docs/CLI_REFERENCE.md)
- [Replay a scalar counterexample](docs/CLI.md#replay-a-scalar-counterexample) with `--emit repro`, or open the Failure Explainer from the **Verification** CodeLens in [VS Code](editors/vscode/README.md).
- [Adopter decision pack](docs/ADOPTER_DECISION_PACK.md) · [State-transition model interoperability](docs/MODEL_INTEROP.md)
- [Language guide](docs/LANGUAGE.md) · [Scalar examples](https://mumei-lang.github.io/mumei/docs/scalar-examples/) · [Examples](docs/EXAMPLES.md) · [Evidence and trust boundary](docs/VERIFICATION_NATIVE.md)
- [Docs site](https://mumei-lang.github.io/mumei/) · [Paper](https://mumei-lang.github.io/mumei/paper/)

[Apache-2.0](LICENSE)
