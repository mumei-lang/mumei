# Mumei

Mumei is a proof-driven language and verifier for `.mm` contracts, with Z3-backed checks and evidence-bearing artifacts.
Unsupported cases remain inconclusive rather than being treated as proofs.

[Docs site](https://mumei-lang.github.io/mumei/) · [Paper](https://mumei-lang.github.io/mumei/paper/)

## A first contract

```mumei
atom increment(n: i64) -> i64
    requires: n >= 0;
    ensures: result > n;
    effects: [];
    body: n + 1;
```

Running this atom through `mumei verify` reports it verified and exits successfully. A second atom with `ensures: false;` is rejected as an inconsistent specification (`ensures_unsat`) before a solver proof attempt. With a satisfiable but incorrect postcondition such as `ensures: result == n;`, the same body produces a validated counterexample with `n = 0`.

```mumei
atom impossible(n: i64) -> i64
    requires: n >= 0;
    ensures: false;
    effects: [];
    body: n + 1;
```

## Ecosystem

Across the ecosystem, LLMs, agents, and adapters propose; Mumei Core + Z3, the Lean kernel, and explicit acceptance rules decide; the demo measures results and never strengthens evidence. See the canonical [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md).

| Repository | Role | Authority | Start here when |
| --- | --- | --- | --- |
| **[`mumei`](https://github.com/mumei-lang/mumei)** | Language, Z3 verifier, compiler, proof certificates and evidence checks | Decides: Core + Z3 and explicit acceptance rules | you write or verify `.mm` contracts |
| [`mumei-agent`](https://github.com/mumei-lang/mumei-agent) | Audit, specification extraction, generation, repair and verifier orchestration (CLI and MCP) | Proposes: candidates and observations only | you start from existing code or a natural-language spec |
| [`mumei-lean`](https://github.com/mumei-lang/mumei-lean) | Lean 4 backend for obligations Z3 leaves `unknown` | Decides selected obligations: Lean kernel, then Mumei acceptance | Z3 returns `unknown`, or you want a dual check |
| [`mumei-demo`](https://github.com/mumei-lang/mumei-demo) | Reproducible scenarios, benchmark lanes and negative controls | Measures: never strengthens evidence | you want evidence of what works and what does not |

## Trust boundary

**Guarantees:** supported `.mm` contracts are checked against the verifier's modeled semantics, with outcomes and limitations represented in reports and certificates.

**Does not guarantee:** arbitrary program correctness, complete modeling of runtime/FFI behavior, or semantic equivalence merely because an artifact or external proof is present. Review the [acceptance contract](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) before treating evidence as trusted.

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

### Language

- `atom` declarations pair `requires` and `ensures` with a body; refined types and generic parameters add checked constraints.
- Traits can declare algebraic laws, which the verifier checks for implementations.
- Effects include temporal state transitions; ownership, borrowing, and structured-concurrency checks reject supported misuse.

### Verification

- `mumei verify` discharges supported contract obligations with Z3 and reports counterexamples for failed postconditions.
- Solver `unknown` stays inconclusive; `mumei verify --escalate-lean` can route eligible obligations to mumei-lean.
- Structured diagnostics keep specification contradictions and unsupported cases distinct from successful proofs.

### Evidence and acceptance

- `mumei verify --proof-cert` emits proof certificates; `mumei verify-cert` can enforce `--toolchain-pin`, `--evidence-pin`, and `--runtime-policy`.
- `mumei claims` builds the Claim Book; opt-in `--require-dual-checker <LEAN_CERT> <SHA256>` requires both checker results.
- `mumei inspect-contract`, `mumei inspect-source-hir`, and `mumei inspect-claim-graph` expose read-only contract, representation, and claim views.

### Native artifacts

- `mumei build --emit llvm-ir` emits LLVM IR; `--emit c-header` emits C headers.
- `mumei native-bundle` supports a restricted pure-i64 bundle; `mumei native-bundle recheck-machine-tv` checks a bounded profile, not a verified compiler or general semantic equivalence.

### Tooling

- `mumei lsp` starts the language server, and `mumei repl` opens the interactive shell; this repository also ships an MCP server.
- `mumei add` manages local package dependencies, `mumei publish` publishes to the local registry, and `mumei doc` generates docs from source comments.

## Starting from existing code

You do not need to write `.mm` first: [mumei-agent](https://github.com/mumei-lang/mumei-agent) can audit existing code, suggest a migration, then heal a generated `.mm` candidate.
Use its `audit` → `migrate-suggest` → `heal` flow to review findings before accepting any proposed contract or repair.
When supported source contracts are available, the deterministic extraction path needs no LLM key.

## Documentation

- **Start:** [Onboarding](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) · [Adoption guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md)
- **Use:** [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) · [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) · [MCP](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md)
- **Reference:** [Language](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) · [Generated CLI reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md)
- **Trust & design:** [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) · [Proof certificates](https://github.com/mumei-lang/mumei/blob/develop/docs/PROOF_CERTIFICATE.md)
- **Project:** [Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](https://github.com/mumei-lang/mumei/blob/develop/docs/CHANGELOG.md)

The complete categorized guide is in [docs/README.md](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md).

## License

[Apache-2.0](https://github.com/mumei-lang/mumei/blob/develop/LICENSE)
