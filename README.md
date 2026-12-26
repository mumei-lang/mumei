# Mumei

Mumei verifies `.mm` contracts with Z3 against modeled semantics and emits machine-readable evidence.

[Docs site](https://mumei-lang.github.io/mumei/) · [Paper](https://mumei-lang.github.io/mumei/paper/)

## Why use it

- Check modeled contract semantics for every input, not only tested inputs.
- Get a concrete, validated counterexample when verification fails.
- Re-check machine-readable certificates and reports in CI or other tools.

## Ecosystem

![Mumei ecosystem: mumei-agent proposes, mumei and mumei-lean decide, mumei-demo measures](docs/assets/ecosystem.svg)

Agents propose; Core + Z3, Lean, and explicit acceptance rules decide; the demo measures without strengthening evidence. See the canonical [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md).

| Repository | Role | Authority | Start here when |
| --- | --- | --- | --- |
| **[`mumei`](https://github.com/mumei-lang/mumei)** | Language, Z3 verifier, compiler, proof certificates and evidence checks | Decides: Core + Z3 and explicit acceptance rules | you write or verify `.mm` contracts |
| [`mumei-agent`](https://github.com/mumei-lang/mumei-agent) | Audit, specification extraction, generation, repair and verifier orchestration (CLI and MCP) | Proposes: candidates and observations only | you start from existing code or a natural-language spec |
| [`mumei-lean`](https://github.com/mumei-lang/mumei-lean) | Lean 4 backend for obligations Z3 leaves `unknown` | Decides selected obligations: Lean kernel, then Mumei acceptance | Z3 returns `unknown`, or you want a dual check |
| [`mumei-demo`](https://github.com/mumei-lang/mumei-demo) | Reproducible scenarios, benchmark lanes and negative controls | Measures: never strengthens evidence | you want evidence of what works and what does not |

## Trust boundary

**Guarantees:** Supported `.mm` contracts are checked against modeled semantics; reports and certificates record outcomes and limits.

**Does not guarantee:** arbitrary program correctness, full runtime/FFI modeling, or semantic equivalence from an artifact or external proof. See the [acceptance contract](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md).

## Try it

This `withdraw` contract misses the `amount <= balance` precondition:

```mumei
atom withdraw(balance: i64, amount: i64) -> i64
    requires: balance >= 0 && amount >= 0;
    ensures: result >= 0;
    effects: [];
    body: balance - amount;
```

```bash
mumei verify withdraw.mm
```

```text
counter_example: {"amount": Number(1), "balance": Number(0)}
❌ Verification: 0 passed, 1 failed, 0 unverifiable, 0 skipped (cached), 0 Lean escalation candidate(s)
```

Add `amount <= balance` to `requires` and rerun:

```text
✅ Verification passed: 1 item(s) verified, 0 Lean escalation candidate(s)
```

`ensures: false;` is rejected as `ensures_unsat` before any proof attempt.

**Start from existing code with mumei-agent:** with `mumei` on `PATH`, audit the [Go `nth` fixture](https://github.com/mumei-lang/mumei-demo/blob/main/scenarios/no_mm_audit/buggy_nth.go); see the [full flow](https://github.com/mumei-lang/mumei-agent/blob/develop/README.md).

```bash
git clone https://github.com/mumei-lang/mumei-agent.git && cd mumei-agent && uv sync
curl -fsSLo nth.go https://raw.githubusercontent.com/mumei-lang/mumei-demo/main/scenarios/no_mm_audit/buggy_nth.go
MUMEI_BIN="$(command -v mumei)" uv run python -m agent audit --code-file nth.go --language go --format json --output report.json
jq -r '.verification_status, .verification_violations[]' report.json
```

```text
refuted
Go function `nth` can index `values[idx]` without a bounds contract (Z3 counterexample: idx=-1, len_values=0)
```

## Install

The Pages workflow publishes `scripts/install.sh` to `/install.sh`:

```bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash -s -- --version v0.7.7
```

To build from source, install LLVM 17 and Z3, then set the LLVM paths used by the Rust bindings:

```bash
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo install --path .
```

## Capabilities

| Area | Capabilities |
| --- | --- |
| Language | `atom` contracts, refinement and generic types, traits with checked laws, temporal effects, ownership, borrowing, and structured-concurrency checks. |
| Verification | `mumei verify` uses Z3 for supported obligations; counterexamples are validated, while `unknown` stays inconclusive and can escalate to Lean. |
| Evidence & acceptance | `mumei verify --proof-cert`; `mumei verify-cert` with `--toolchain-pin`, `--evidence-pin`, `--runtime-policy`; Claim Book via `mumei claims` and opt-in `--require-dual-checker <LEAN_CERT> <SHA256>`; read-only `mumei inspect-contract`, `mumei inspect-source-hir`, and `mumei inspect-claim-graph`. |
| Native artifacts | `mumei build --emit llvm-ir` and `--emit c-header`; restricted pure-i64 `mumei native-bundle`; bounded `mumei native-bundle recheck-machine-tv`, not a verified compiler or general equivalence proof. |
| Tooling | `mumei lsp`, `mumei repl`, the MCP server, `mumei add`, `mumei publish`, and `mumei doc`. |

## Documentation

- **Start/use:** [Onboarding](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) · [Adoption guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md) · [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) · [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) · [MCP](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md)
- **Reference/trust:** [Language](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) · [Generated CLI reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md) · [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) · [Proof certificates](https://github.com/mumei-lang/mumei/blob/develop/docs/PROOF_CERTIFICATE.md)
- **Project:** [Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](https://github.com/mumei-lang/mumei/blob/develop/docs/CHANGELOG.md) · [Complete docs guide](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md)

## License

[Apache-2.0](https://github.com/mumei-lang/mumei/blob/develop/LICENSE)
