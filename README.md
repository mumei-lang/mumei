# Mumei

Mumei is a formal-verification toolchain and proof-driven language for checking contracts in `.mm` programs. It provides Z3-backed verification, inspectable evidence, and optional native-code artifacts.

## Ecosystem — this repository: mumei

Across the ecosystem, LLMs, agents, and adapters propose; Mumei Core + Z3, the Lean kernel, and explicit acceptance rules decide; the demo measures results and never strengthens evidence. See the canonical [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md).

| Repository | Role | Decision boundary |
| --- | --- | --- |
| `mumei` | Core language, Z3 verifier, compiler, and evidence producers. | Mumei Core + Z3 decide solver obligations; LLMs, agents, and adapters propose inputs. |
| `mumei-agent` | Agent workflows and source/spec adapters that produce candidate contracts and repair proposals. | Agents and LLMs propose; explicit acceptance rules govern evidence admission. |
| `mumei-lean` | Bridge that translates selected obligations into Lean statements for kernel checking. | The Lean kernel decides theorem validity; adapters propose translated obligations. |
| `mumei-demo` | Reproducible evaluation lanes for contracts, audits, and migration evidence. | Measures recorded results; never strengthens or promotes evidence. |

## Trust boundary

**Guarantees:** supported `.mm` contracts are checked against the verifier's modeled semantics, with outcomes and limitations represented in reports and certificates.

**Does not guarantee:** arbitrary program correctness, complete modeling of runtime/FFI behavior, or semantic equivalence merely because an artifact or external proof is present. Review the [acceptance contract](docs/VERIFICATION_NATIVE.md) before treating evidence as trusted.

## Quick start

Install a release, then try the checked-in contract examples:

```bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash
mumei verify std/contracts.mm
mumei inspect-contract std/contracts.mm --format json
mumei inspect-source-hir std/contracts.mm --format json
```

## Capabilities

- **Contract verification:** parses `.mm` contracts and discharges supported obligations with Z3; v0.7.7 strengthens solver-backed checks for control flow, calls, effects, and arithmetic.
- **Inspection and assurance:** `inspect-contract`, `inspect-source-hir`, and `inspect-claim-graph` expose bounded, read-only views; certificates support strict integrity checks and opt-in evidence-generation pins.
- **Native artifacts:** emits LLVM and proof artifacts; Native Bundle and Machine TV tooling checks pinned, explicitly scoped artifact relationships rather than general semantic equivalence.
- **Integrations:** provides CLI, MCP, language-server, standard-library, and agent-facing workflows for gradual adoption.

## Documentation

- **Start:** [Onboarding](docs/ONBOARDING.md) · [Adoption guide](docs/ADOPTION_GUIDE.md)
- **Use:** [CLI](docs/CLI.md) · [Examples](docs/EXAMPLES.md) · [MCP](docs/MCP.md)
- **Reference:** [Language](docs/LANGUAGE.md) · [Generated CLI reference](docs/CLI_REFERENCE.md)
- **Trust & design:** [Verification-Native boundary](docs/VERIFICATION_NATIVE.md) · [Proof certificates](docs/PROOF_CERTIFICATE.md)
- **Project:** [Roadmap](docs/CROSS_PROJECT_ROADMAP.md) · [Changelog](docs/CHANGELOG.md)

The complete categorized guide is in [docs/README.md](docs/README.md).

## License

[Apache-2.0](LICENSE)
