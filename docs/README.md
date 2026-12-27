---
layout: default
title: "Mumei Documentation"
description: "Categorized guide to Mumei language, verifier, evidence, artifacts, and project documentation."
---

# Mumei Documentation

This index assigns every top-level Markdown document in `docs/` to one category. The [analysis](https://github.com/mumei-lang/mumei/tree/develop/docs/analysis) and [evidence](https://github.com/mumei-lang/mumei/tree/develop/docs/evidence) directories contain dated records, measurements, and supporting artifacts.

## Getting started

- [Documentation hub](https://github.com/mumei-lang/mumei/blob/develop/docs/README.md) — This categorized index of the Mumei documentation.
- [Adoption Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ADOPTION_GUIDE.md) — Minimal safe defaults, first-contract selection, and cross-repository adoption options.
- [Initial Deterministic-Logic Adoption Profile](https://github.com/mumei-lang/mumei/blob/develop/docs/BEACHHEAD_PROFILE.md) — Candidate domains, audit-language tiers, exclusion rules, and the Lane D measurement baseline.
- [Claude Code Quickstart](https://github.com/mumei-lang/mumei/blob/develop/docs/CLAUDE_CODE_QUICKSTART.md) — Setup and usage guidance for Claude Code.
- [Onboarding Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/ONBOARDING.md) — Move from existing code or natural-language requirements toward `.mm` contracts.
- [Language tutorial](https://github.com/mumei-lang/mumei/blob/develop/docs/instruction.md) — English tutorial for Mumei language concepts and usage.

## Using the tools

- [Architecture](https://github.com/mumei-lang/mumei/blob/develop/docs/ARCHITECTURE.md) — Compiler stages from parsing through verification and code generation.
- [CLI](https://github.com/mumei-lang/mumei/blob/develop/docs/CLI.md) — Common commands and CLI workflows.
- [Examples](https://github.com/mumei-lang/mumei/blob/develop/docs/EXAMPLES.md) — `.mm` examples and verification test-suite reference.
- [Editors](https://github.com/mumei-lang/mumei/blob/develop/docs/EDITORS.md) — Editor setup for Mumei language-server support.
- [LSP Diagnostic Data](https://github.com/mumei-lang/mumei/blob/develop/docs/LSP_DIAGNOSTIC_DATA.md) — Diagnostic and CodeLens data contract shared by editors.
- [LSP Integration](https://github.com/mumei-lang/mumei/blob/develop/docs/LSP_INTEGRATION.md) — Language-server features and integration details.
- [MCP Integration](https://github.com/mumei-lang/mumei/blob/develop/docs/MCP.md) — MCP server setup, tools, and agent integration.
- [Meta-Architect](https://github.com/mumei-lang/mumei/blob/develop/docs/META_ARCHITECT.md) — Architectural analysis and interface-refactoring workflow.
- [Emitter Plugin Guide](https://github.com/mumei-lang/mumei/blob/develop/docs/PLUGIN_GUIDE.md) — Implement and install an external code-generation emitter.
- [Diagnostics](https://github.com/mumei-lang/mumei/blob/develop/docs/DIAGNOSTICS.md) — Diagnostic structure and multi-span reporting.
- [Diagnostic Fix Catalog](https://github.com/mumei-lang/mumei/blob/develop/docs/DIAGNOSTIC_FIX_CATALOG.md) — Interpret structured feedback and select repair actions.
- [Verification Patterns](https://github.com/mumei-lang/mumei/blob/develop/docs/PATTERNS.md) — Practical patterns for writing verifiable programs.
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
