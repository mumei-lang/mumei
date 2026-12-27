---
layout: default
title: "Mumei Documentation"
description: "Categorized guide to Mumei language, verifier, evidence, artifacts, and project documentation."
mermaid: true
---

# Mumei Documentation

## Learning and documentation path

Start at the layer that answers your question. The full reference and categorized index remain available below.

| Layer | What you want to do | Start here |
| --- | --- | --- |
| **L0 Decision** | Decide whether Mumei fits your use case and what its evidence can establish. | [Adopter Decision Pack](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTER_DECISION_PACK.md) |
| **L1 Try** | Inspect a counterexample and a repaired contract before installing anything. | [Browser Playground walkthrough](#l1-try-browser-playground) · [Shareable scalar examples](https://mumei-lang.github.io/mumei/docs/scalar-examples/) |
| **L2 Task guide** | Verify a contract, replay a counterexample, audit existing code, map a state model, or set up CI. | [CI-checked Mumei tutorials](#tutorials) · [Mumei Agent: audit and fix Go, Rust, Python, TypeScript, and Solidity](https://github.com/mumei-lang/mumei-agent/blob/develop/docs/tutorials/multi-language-audit.md) · [Model interoperability](https://github.com/mumei-lang/mumei/blob/develop/docs/MODEL_INTEROP.md) · [Troubleshooting and CI setup](https://github.com/mumei-lang/mumei/blob/develop/docs/TROUBLESHOOTING.md) · [CI and dev container templates](https://github.com/mumei-lang/mumei/tree/develop/templates) |
| **L3 Reference** | Look up exact commands, language semantics, and evidence labels. | [CLI reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md) · [Language guide](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) · [Assurance rendering](https://github.com/mumei-lang/mumei/blob/develop/docs/ASSURANCE_RENDERING.md) |
| **L4 Architecture/research** | Understand the verifier, its trust boundary, and how selected inconclusive obligations reach Lean. | [Architecture](https://github.com/mumei-lang/mumei/blob/develop/docs/ARCHITECTURE.md) · [Verification-native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) · [Lean escalation policy](https://github.com/mumei-lang/mumei/blob/develop/docs/SPEC_GUIDE.md#lean-escalation-policy) · [Mumei Lean: runnable Lean 4 proof case](https://github.com/mumei-lang/mumei-lean/blob/develop/README.md#try-it) · [Research and analysis](https://github.com/mumei-lang/mumei/tree/develop/docs/analysis) |

### L1 Try: Browser Playground

1. Open the [Browser Playground](https://mumei-lang.github.io/mumei/docs/playground/) and select **Balance guard (withdraw) → Refuted**. Read the counterexample, the suggested precondition `amount <= balance`, and **What is NOT established**.
2. Select **Repaired** and compare the result within the declared scope. The browser shows recorded results for the presets; edits are not verified in static mode.

![Playground showing the refuted withdraw preset, its counterexample, suggested precondition, and evidence limits](https://mumei-lang.github.io/mumei/docs/assets/playground-preview.png)

To verify your own edits on Linux or macOS, run `python3 scripts/playground_local_server.py` from a Mumei checkout with `mumei` installed. Open the localhost URL it prints and select **Verify locally**.

## Ecosystem

```mermaid
%%{init: {"flowchart": {"wrappingWidth": 240}}}%%
flowchart TB
  dev["<b>Developer or AI coding agent</b><br/>[Person]"]
  subgraph eco["Mumei ecosystem [Software System]"]
    agent["<b>mumei-agent</b><br/>[Container: Python CLI, MCP]<br/>Proposes: audit, extract-spec, migrate, heal"]
    core["<b>mumei</b><br/>[Container: Rust CLI, Z3]<br/>Decides .mm contracts"]
    lean["<b>mumei-lean</b><br/>[Container: Python, Lean 4]<br/>Decides selected Z3 unknowns"]
    demo["<b>mumei-demo</b><br/>[Container: scenarios, benchmarks]<br/>Measures; never strengthens evidence"]
  end
  llm["<b>LLM provider</b><br/>[External System, optional]"]
  ci["<b>Consumer or CI</b><br/>[External System]<br/>verify-cert, claims"]
  dev -- "existing code or spec" --> agent
  dev -- ".mm contracts" --> core
  agent -- "candidate .mm" --> core
  agent -. "generation, repair" .-> llm
  core -- "unknown obligations" --> lean
  lean -- "lean_verified" --> core
  core -- "counterexample → heal" --> agent
  core -- "proof certificate" --> ci
  demo -. "measures" .-> core
  classDef person fill:#08427b,stroke:#073b6f,color:#fff
  classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
  classDef ext fill:#999999,stroke:#8a8a8a,color:#fff
  class dev person
  class agent,core,lean,demo container
  class llm,ci ext
  style eco fill:none,stroke:#444,stroke-dasharray:5 5
```

Zoom in or out: [C4 context, container and component views](https://github.com/mumei-lang/mumei/blob/develop/docs/ARCHITECTURE.md#c4-views).

Agents propose; Core + Z3, Lean, and explicit acceptance rules decide; the demo measures without strengthening evidence. See the canonical [Verification-Native boundary](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md).

| Repository | Role | Authority | Start here when |
| --- | --- | --- | --- |
| **[`mumei`](https://github.com/mumei-lang/mumei)** | Language, Z3 verifier, compiler, proof certificates and evidence checks | Decides: Core + Z3 and explicit acceptance rules | you write or verify `.mm` contracts |
| [`mumei-agent`](https://github.com/mumei-lang/mumei-agent) | Audit, specification extraction, generation, repair and verifier orchestration (CLI and MCP) | Proposes: candidates and observations only | you start from existing code or a natural-language spec |
| [`mumei-lean`](https://github.com/mumei-lang/mumei-lean) | Lean 4 backend for obligations Z3 leaves `unknown` | Decides selected obligations: Lean kernel, then Mumei acceptance | Z3 returns `unknown`, or you want a dual check |
| [`mumei-demo`](https://github.com/mumei-lang/mumei-demo) | Reproducible scenarios, benchmark lanes and negative controls | Measures: never strengthens evidence | you want evidence of what works and what does not |

### Trust boundary

**Guarantees:** Supported `.mm` contracts are checked against modeled semantics; reports and certificates record outcomes and limits.

**Does not guarantee:** arbitrary program correctness, full runtime/FFI modeling, or semantic equivalence from an artifact or external proof. See the [acceptance contract](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md).

This index assigns every top-level Markdown document in `docs/` to one category. The [analysis](https://github.com/mumei-lang/mumei/tree/develop/docs/analysis) and [evidence](https://github.com/mumei-lang/mumei/tree/develop/docs/evidence) directories contain dated records, measurements, and supporting artifacts.

## Getting started

- [Documentation hub](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md) — This categorized index of the Mumei documentation.
- [Adopter Decision Pack](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTER_DECISION_PACK.md) — Fit, costs, evidence limits, and a 10-minute pilot.
- [Adoption Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md) — Minimal safe defaults, first-contract selection, and cross-repository adoption options.
- [Initial Deterministic-Logic Adoption Profile](https://github.com/mumei-lang/mumei/blob/develop/docs/BEACHHEAD_PROFILE.md) — Candidate domains, audit-language tiers, exclusion rules, and the Lane D measurement baseline.
- [Claude Code Quickstart](https://github.com/mumei-lang/mumei/blob/develop/docs/CLAUDE_CODE_QUICKSTART.md) — Setup and usage guidance for Claude Code.
- [Onboarding Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) — Move from existing code or natural-language requirements toward `.mm` contracts.
- [Troubleshooting](https://github.com/mumei-lang/mumei/blob/develop/docs/TROUBLESHOOTING.md) — CI and dev container starters, first-run setup, and verification scope.
- [Language tutorial](https://github.com/mumei-lang/mumei/blob/develop/docs/instruction.md) — English tutorial for Mumei language concepts and usage.

## Tutorials

Short, progressive walkthroughs. CI runs their Mumei examples.

1. [Scalar contracts](https://github.com/mumei-lang/mumei/blob/develop/docs/tutorials/01-scalar-contracts.md) — From counterexample to scoped verification in 10 minutes.
2. [Triage and repro](https://github.com/mumei-lang/mumei/blob/develop/docs/tutorials/02-triage-and-repro.md) — Read `failure_triage`, judge repair candidates, and replay a counterexample.
3. [State-transition mapping](https://github.com/mumei-lang/mumei/blob/develop/docs/tutorials/03-state-transition-mapping.md) — Map TLA+/Quint models to atoms, with explicit proof boundaries.

## Using the tools

- [Architecture](https://github.com/mumei-lang/mumei/blob/develop/docs/ARCHITECTURE.md) — Compiler stages from parsing through verification and code generation.
- [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) — Common commands and CLI workflows.
- [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) — `.mm` examples and verification test-suite reference.
- [Scalar Beachhead Examples](https://mumei-lang.github.io/mumei/docs/scalar-examples/) — Shareable browser examples ([source files](https://github.com/mumei-lang/mumei/tree/develop/examples/scalar_beachhead)) showing refuted → repaired → verified within scope.
- [Browser Playground](https://mumei-lang.github.io/mumei/docs/playground/) — Preset and shareable `.mm` examples with static snapshots, plus live verification through an optional [local runner](https://github.com/mumei-lang/mumei/blob/develop/scripts/playground_local_server.py).
- [Editors](https://github.com/mumei-lang/mumei/blob/develop/docs/EDITORS.md) — Editor setup for Mumei language-server support.
- [LSP Diagnostic Data](https://github.com/mumei-lang/mumei/blob/develop/docs/LSP_DIAGNOSTIC_DATA.md) — Diagnostic and CodeLens data contract shared by editors.
- [LSP Integration](https://github.com/mumei-lang/mumei/blob/develop/docs/LSP_INTEGRATION.md) — Language-server features and integration details.
- [MCP Integration](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md) — MCP server setup, tools, and agent integration.
- [Meta-Architect](https://github.com/mumei-lang/mumei/blob/develop/docs/META_ARCHITECT.md) — Architectural analysis and interface-refactoring workflow.
- [Emitter Plugin Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/PLUGIN_GUIDE.md) — Implement and install an external code-generation emitter.
- [Diagnostics](https://github.com/mumei-lang/mumei/blob/develop/docs/DIAGNOSTICS.md) — Diagnostic structure and multi-span reporting.
- [Diagnostic Fix Catalog](https://github.com/mumei-lang/mumei/blob/develop/docs/DIAGNOSTIC_FIX_CATALOG.md) — Interpret structured feedback and select repair actions.
- [Verification Patterns](https://github.com/mumei-lang/mumei/blob/develop/docs/PATTERNS.md) — Practical patterns for writing verifiable programs.
- [State-Transition Model Interoperability](https://github.com/mumei-lang/mumei/blob/develop/docs/MODEL_INTEROP.md) — Map TLA+/Quint state invariants and actions to Mumei atom contracts.
- [Feature Matrix](https://github.com/mumei-lang/mumei/blob/develop/docs/FEATURES.md) — Current language, verifier, emitter, and tooling feature inventory.
- [Standard Library](https://github.com/mumei-lang/mumei/blob/develop/docs/STDLIB.md) — Standard-library modules and their interfaces.
- [Toolchain](https://github.com/mumei-lang/mumei/blob/develop/docs/TOOLCHAIN.md) — CLI commands, package management, and CI/release workflow.
- [Memory Requirements](https://github.com/mumei-lang/mumei/blob/develop/docs/MEMORY_REQUIREMENTS.md) — Stack-reservation behavior in sandboxed deployments.
- [Naming Conventions](https://github.com/mumei-lang/mumei/blob/develop/docs/NAMING.md) — Rules for CLI flags and environment-variable names.

## Reference (generated)

- [CLI Option Reference](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI_REFERENCE.md) — Generated list of visible commands, arguments, options, defaults, and accepted values.
- [Environment Variable Reference](https://github.com/mumei-lang/mumei/blob/develop/docs/ENV_REFERENCE.md) — Generated reference for user, integration, installation, and build variables.
- [Standard Library Metrics](https://github.com/mumei-lang/mumei/blob/develop/docs/STDLIB_METRICS.md) — Generated measurements of standard-library proof health.

## Language & verifier semantics

- [Language Reference](https://github.com/mumei-lang/mumei/blob/develop/docs/LANGUAGE.md) — Mumei types, generics, traits, ownership, async, effects, and contracts.
- [Proof-Friendly Specification Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/SPEC_GUIDE.md) — Write specifications in fragments suited to reliable solver checking.
- [Verifier Specification](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFIER_SPEC.md) — Decisions, phase contracts, trust modes, outcomes, and exit codes for `mumei verify`.
- [Canonical Contract Inspection](https://github.com/mumei-lang/mumei/blob/develop/docs/CANONICAL_CONTRACT.md) — Meaning of the elaborated contract exposed by `mumei inspect-contract`.
- [Core Source Semantics](https://github.com/mumei-lang/mumei/blob/develop/docs/CORE_SOURCE_SEMANTICS.md) — Versioned meaning and fail-closed boundary for the pure scalar source subset.
- [Concurrency](https://github.com/mumei-lang/mumei/blob/develop/docs/CONCURRENCY.md) — Structured concurrency model and verification strategy.
- [Effect Trace Profile](https://github.com/mumei-lang/mumei/blob/develop/docs/EFFECT_TRACE_PROFILE.md) — Versioned format for finite effect-event traces.
- [FFI](https://github.com/mumei-lang/mumei/blob/develop/docs/FFI.md) — Foreign-function interfaces, extern declarations, and trusted boundaries.
- [Capability Security](https://github.com/mumei-lang/mumei/blob/develop/docs/CAPABILITY_SECURITY.md) — Evaluation of the parameterized effect capability model.
- [Cross-Spec Verification](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_SPEC_GUIDE.md) — Compare contracts, invariants, and dependency structure across atoms.
- [Contract Erosion](https://github.com/mumei-lang/mumei/blob/develop/docs/EROSION.md) — Compare candidate contracts against a baseline to detect weakening.
- [Trusted Atoms](https://github.com/mumei-lang/mumei/blob/develop/docs/TRUSTED_ATOMS.md) — Reviewed contract boundaries delegated to runtime or external proof backends.
- [Option and Capability Taxonomy](https://github.com/mumei-lang/mumei/blob/develop/docs/OPTION_CAPABILITY_TAXONOMY.md) — Static option/effect taxonomy contract.
- [Option Surface Mapping](https://github.com/mumei-lang/mumei/blob/develop/docs/OPTION_SURFACE_MAPPING.md) — Producer-local mapping of declared CLI and configuration options.
- [Verifier Plugin Contract](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFIER_PLUGIN_CONTRACT.md) — Contract and current implementation notes for verifier plugins.

## Evidence, trust & acceptance

- [Verification-Native Architecture](https://github.com/mumei-lang/mumei/blob/develop/docs/VERIFICATION_NATIVE.md) — Cross-project ownership, trust boundaries, and evidence-acceptance contract.
- [Proof Certificate Format](https://github.com/mumei-lang/mumei/blob/develop/docs/PROOF_CERTIFICATE.md) — Certificate records, trusted imports, chains, and registry flow.
- [Claim Book](https://github.com/mumei-lang/mumei/blob/develop/docs/CLAIMBOOK.md) — Read-only report of checked contracts, assumptions, grades, and evidence freshness.
- [Assurance Classification](https://github.com/mumei-lang/mumei/blob/develop/docs/ASSURANCE_CLASSIFICATION.md) — Certificate metadata for termination, progress, vacuity, reachability, and resource boundaries.
- [Refinement Claim Graph](https://github.com/mumei-lang/mumei/blob/develop/docs/REFINEMENT_CLAIM_GRAPH.md) — Read-only projection of disclosed refinement evidence.
- [Claim-Graph TCB Inventory](https://github.com/mumei-lang/mumei/blob/develop/docs/TCB_INVENTORY.md) — Trusted infrastructure and reachable-status inventory for claim graphs.
- [Evidence Outcome Projection](https://github.com/mumei-lang/mumei/blob/develop/docs/EVIDENCE_OUTCOME_PROJECTION.md) — Separate projection of claim, execution, and consumer-evaluation facts.
- [Assurance Matrix](https://github.com/mumei-lang/mumei/blob/develop/docs/ASSURANCE_MATRIX.md) — Canonical assurance rows, states, scope, and consumer rules.
- [Assurance Rendering](https://github.com/mumei-lang/mumei/blob/develop/docs/ASSURANCE_RENDERING.md) — Persona-specific projection contract for machine, practitioner, and adopter surfaces.
- [Artifact Identity](https://github.com/mumei-lang/mumei/blob/develop/docs/ARTIFACT_IDENTITY.md) — Freshness keys and comparison of loaded evidence against regenerated results.
- [Charter](https://github.com/mumei-lang/mumei/blob/develop/docs/CHARTER.md) — Human-owned requirements and the gate's signature/refinement checks.
- [Contract Controls](https://github.com/mumei-lang/mumei/blob/develop/docs/CONTROLS.md) — Mutant-based checks that contracts reject selected implementation changes.
- [Environment Premise Ledger](https://github.com/mumei-lang/mumei/blob/develop/docs/ENVIRONMENT_PREMISE_LEDGER.md) — Record environmental conditions on which evidence depends.
- [Execution Log](https://github.com/mumei-lang/mumei/blob/develop/docs/EXECUTION_LOG.md) — Hash-chained record of completed verification passes.
- [Producer Key Rotation](https://github.com/mumei-lang/mumei/blob/develop/docs/KEY_ROTATION.md) — Operational convention for rotating evidence-signing keys.
- [MCP Tool Contract](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP_TOOL_CONTRACT.md) — Canonical tool contract shared by the Mumei MCP servers.
- [Report Schema](https://github.com/mumei-lang/mumei/blob/develop/docs/REPORT_SCHEMA.md) — JSON structure emitted by `mumei verify`.
- [Structured Feedback Schema](https://github.com/mumei-lang/mumei/blob/develop/docs/STRUCTURED_FEEDBACK_SCHEMA.md) — Loss-vector format used by verifier feedback and repair loops.
- [Zero-Human Challenge](https://github.com/mumei-lang/mumei/blob/develop/docs/ZERO_HUMAN_CHALLENGE.md) — Compiler-side account of verification evidence in autonomous code generation.

## Native artifacts & correspondence

- [HIR-to-LLVM Correspondence Design](https://github.com/mumei-lang/mumei/blob/develop/docs/DESIGN_HIR_LLVM_CORRESPONDENCE.md) — Investigation of correspondence from HIR to LLVM IR.
- [LLVM-to-Object Correspondence Design](https://github.com/mumei-lang/mumei/blob/develop/docs/DESIGN_LLVM_OBJECT_CORRESPONDENCE.md) — Staged design and implementation notes for LLVM/object correspondence.
- [Machine TV IR Model](https://github.com/mumei-lang/mumei/blob/develop/docs/DESIGN_MACHINE_TV_IR_MODEL.md) — Design comparison of Machine TV LLVM-IR models.
- [Object Acceptance Design](https://github.com/mumei-lang/mumei/blob/develop/docs/DESIGN_OBJECT_ACCEPTANCE.md) — Object-translation acceptance producer and current schema behavior.
- [Object Translation Correspondence Design](https://github.com/mumei-lang/mumei/blob/develop/docs/DESIGN_OBJECT_TRANSLATION_CORRESPONDENCE.md) — Proposed correspondence and validation boundary for object translation.
- [Extern Memory Footprints](https://github.com/mumei-lang/mumei/blob/develop/docs/EXTERN_MEMORY_FOOTPRINT.md) — Schema for memory effects reached through extern-function arguments.
- [Ensures Lemma Export](https://github.com/mumei-lang/mumei/blob/develop/docs/LEMMA_EXPORT.md) — Design-only trigger specification for exporting ensures lemmas.
- [Machine TV Array Admission](https://github.com/mumei-lang/mumei/blob/develop/docs/MACHINE_TV_ARRAY_PARAMETER_ADMISSION.md) — Design for admitting a bounded constant-index array subset.
- [Machine TV Independent Semantics](https://github.com/mumei-lang/mumei/blob/develop/docs/MACHINE_TV_INDEPENDENT_SEMANTICS.md) — Pilot for independent Machine TV semantics evidence.
- [Machine TV Memory Profile Expansion](https://github.com/mumei-lang/mumei/blob/develop/docs/MACHINE_TV_MEMORY_PROFILE_EXPANSION.md) — Design and probe inventory for lifter memory profiles.
- [Obligation ID Trial](https://github.com/mumei-lang/mumei/blob/develop/docs/OBLIGATION_ID_POC.md) — Read-only trial separating path identity from query identity.
- [Semantic Correspondence Format](https://github.com/mumei-lang/mumei/blob/develop/docs/SEMANTIC_CORRESPONDENCE_FORMAT.md) — Producer format for a bounded pure-i64 comparison fragment.
- [Source-to-HIR Correspondence](https://github.com/mumei-lang/mumei/blob/develop/docs/SOURCE_HIR_CORRESPONDENCE.md) — Bounded, read-only source-to-HIR representation profile.
- [Transformation-Edge Vocabulary](https://github.com/mumei-lang/mumei/blob/develop/docs/TRANSFORMATION_EDGE_VOCABULARY.md) — Versioned vocabulary for relations between compilation stages.

## Design notes & studies

- [Structural Recursion over ADTs](https://github.com/mumei-lang/mumei/blob/develop/docs/ADT_STRUCTURAL_RECURSION_DESIGN.md) — Design for structural-recursion termination evidence.
- [Array Fold Expressiveness Analysis](https://github.com/mumei-lang/mumei/blob/develop/docs/ARRAY_FOLD_SPEC_EXPRESSIVENESS_ANALYSIS.md) — Analysis of expressiveness gaps in array-fold specifications.
- [Capability Model Study](https://github.com/mumei-lang/mumei/blob/develop/docs/CAPABILITY_MODEL_STUDY.md) — Study of an object-based alternative to parameterized effects.
- [HIR-Centred Emitter Design](https://github.com/mumei-lang/mumei/blob/develop/docs/HIR_EMITTER_DESIGN.md) — Migration design for using HIR across built-in and plugin emitters.
- [Nonlinear Solver Hardness](https://github.com/mumei-lang/mumei/blob/develop/docs/NONLINEAR_SOLVER_HARDNESS_ANALYSIS.md) — Investigation of solver difficulty for nonlinear constraints.
- [Partial Proof Splitting Design](https://github.com/mumei-lang/mumei/blob/develop/docs/P3_PARTIAL_PROOF_SPLITTING_DESIGN.md) — Proposal for partial-proof splitting and window expansion.
- [Spec Health Timeout Study](https://github.com/mumei-lang/mumei/blob/develop/docs/SPEC_HEALTH_TIMEOUT_STUDY.md) — Investigation of hard timeouts for specification solver checks.
- [Native Bundle Verification Snapshot Analysis](https://github.com/mumei-lang/mumei/blob/develop/docs/analysis-verify-bundle-snapshot.md) — Read-only analysis of snapshot consistency during bundle verification.

## Project (roadmap, changelog, release)

- [Cross-Project Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/CROSS_PROJECT_ROADMAP.md) — Canonical priority and status record for the Mumei ecosystem.
- [Roadmap](https://github.com/mumei-lang/mumei/blob/develop/docs/ROADMAP.md) — Mumei-local implementation checkpoints and current status.
- [Changelog](https://github.com/mumei-lang/mumei/blob/develop/docs/CHANGELOG.md) — Released and unreleased changes.
- [Release Readiness](https://github.com/mumei-lang/mumei/blob/develop/docs/RELEASE_READINESS.md) — Checklist for preparing a patch release.
- [Release Verification](https://github.com/mumei-lang/mumei/blob/develop/docs/RELEASE_VERIFICATION.md) — Independent verification steps for published release archives.
- [Benchmark Results](https://github.com/mumei-lang/mumei/blob/develop/docs/BENCHMARK_RESULTS.md) — Historical time-series results for the verification pipeline.
- [Evaluation Suite](https://github.com/mumei-lang/mumei/blob/develop/docs/EVALUATION_SUITE.md) — Time-series results for the documented evaluation suite.
- [Session Plans](https://github.com/mumei-lang/mumei/blob/develop/docs/SESSION_PLANS.md) — Sequential implementation plans and acceptance criteria.
