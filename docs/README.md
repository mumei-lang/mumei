---
layout: default
title: "Mumei Documentation"
description: "Categorized guide to Mumei language, verifier, evidence, artifacts, and project documentation."
---

# Mumei Documentation

This index assigns every top-level Markdown document in `docs/` to one category. The [analysis](analysis/) and [evidence](evidence/) directories contain dated records, measurements, and supporting artifacts.

## Getting started

- [Documentation hub](README.md) — This categorized index of the Mumei documentation.
- [Adoption Guide](ADOPTION_GUIDE.md) — Minimal safe defaults, first-contract selection, and cross-repository adoption options.
- [Claude Code Quickstart](CLAUDE_CODE_QUICKSTART.md) — Setup and usage guidance for Claude Code.
- [Onboarding Guide](ONBOARDING.md) — Move from existing code or natural-language requirements toward `.mm` contracts.
- [Language tutorial](instruction.md) — English tutorial for Mumei language concepts and usage.

## Using the tools

- [Architecture](ARCHITECTURE.md) — Compiler stages from parsing through verification and code generation.
- [CLI](CLI.md) — Common commands and CLI workflows.
- [Examples](EXAMPLES.md) — `.mm` examples and verification test-suite reference.
- [Editors](EDITORS.md) — Editor setup for Mumei language-server support.
- [LSP Diagnostic Data](LSP_DIAGNOSTIC_DATA.md) — Diagnostic and CodeLens data contract shared by editors.
- [LSP Integration](LSP_INTEGRATION.md) — Language-server features and integration details.
- [MCP Integration](MCP.md) — MCP server setup, tools, and agent integration.
- [Meta-Architect](META_ARCHITECT.md) — Architectural analysis and interface-refactoring workflow.
- [Emitter Plugin Guide](PLUGIN_GUIDE.md) — Implement and install an external code-generation emitter.
- [Diagnostics](DIAGNOSTICS.md) — Diagnostic structure and multi-span reporting.
- [Diagnostic Fix Catalog](DIAGNOSTIC_FIX_CATALOG.md) — Interpret structured feedback and select repair actions.
- [Verification Patterns](PATTERNS.md) — Practical patterns for writing verifiable programs.
- [Feature Matrix](FEATURES.md) — Current language, verifier, emitter, and tooling feature inventory.
- [Standard Library](STDLIB.md) — Standard-library modules and their interfaces.
- [Toolchain](TOOLCHAIN.md) — CLI commands, package management, and CI/release workflow.
- [Memory Requirements](MEMORY_REQUIREMENTS.md) — Stack-reservation behavior in sandboxed deployments.
- [Naming Conventions](NAMING.md) — Rules for CLI flags and environment-variable names.

## Reference (generated)

- [CLI Option Reference](CLI_REFERENCE.md) — Generated list of visible commands, arguments, options, defaults, and accepted values.
- [Environment Variable Reference](ENV_REFERENCE.md) — Generated reference for user, integration, installation, and build variables.
- [Standard Library Metrics](STDLIB_METRICS.md) — Generated measurements of standard-library proof health.

## Language & verifier semantics

- [Language Reference](LANGUAGE.md) — Mumei types, generics, traits, ownership, async, effects, and contracts.
- [Proof-Friendly Specification Guide](SPEC_GUIDE.md) — Write specifications in fragments suited to reliable solver checking.
- [Verifier Specification](VERIFIER_SPEC.md) — Decisions, phase contracts, trust modes, outcomes, and exit codes for `mumei verify`.
- [Canonical Contract Inspection](CANONICAL_CONTRACT.md) — Meaning of the elaborated contract exposed by `mumei inspect-contract`.
- [Core Source Semantics](CORE_SOURCE_SEMANTICS.md) — Versioned meaning and fail-closed boundary for the pure scalar source subset.
- [Concurrency](CONCURRENCY.md) — Structured concurrency model and verification strategy.
- [Effect Trace Profile](EFFECT_TRACE_PROFILE.md) — Versioned format for finite effect-event traces.
- [FFI](FFI.md) — Foreign-function interfaces, extern declarations, and trusted boundaries.
- [Capability Security](CAPABILITY_SECURITY.md) — Evaluation of the parameterized effect capability model.
- [Cross-Spec Verification](CROSS_SPEC_GUIDE.md) — Compare contracts, invariants, and dependency structure across atoms.
- [Contract Erosion](EROSION.md) — Compare candidate contracts against a baseline to detect weakening.
- [Trusted Atoms](TRUSTED_ATOMS.md) — Reviewed contract boundaries delegated to runtime or external proof backends.
- [Option and Capability Taxonomy](OPTION_CAPABILITY_TAXONOMY.md) — Static option/effect taxonomy contract.
- [Option Surface Mapping](OPTION_SURFACE_MAPPING.md) — Producer-local mapping of declared CLI and configuration options.
- [Verifier Plugin Contract](VERIFIER_PLUGIN_CONTRACT.md) — Contract and current implementation notes for verifier plugins.

## Evidence, trust & acceptance

- [Verification-Native Architecture](VERIFICATION_NATIVE.md) — Cross-project ownership, trust boundaries, and evidence-acceptance contract.
- [Proof Certificate Format](PROOF_CERTIFICATE.md) — Certificate records, trusted imports, chains, and registry flow.
- [Claim Book](CLAIMBOOK.md) — Read-only report of checked contracts, assumptions, grades, and evidence freshness.
- [Assurance Classification](ASSURANCE_CLASSIFICATION.md) — Certificate metadata for termination, progress, vacuity, reachability, and resource boundaries.
- [Refinement Claim Graph](REFINEMENT_CLAIM_GRAPH.md) — Read-only projection of disclosed refinement evidence.
- [Claim-Graph TCB Inventory](TCB_INVENTORY.md) — Trusted infrastructure and reachable-status inventory for claim graphs.
- [Evidence Outcome Projection](EVIDENCE_OUTCOME_PROJECTION.md) — Separate projection of claim, execution, and consumer-evaluation facts.
- [Artifact Identity](ARTIFACT_IDENTITY.md) — Freshness keys and comparison of loaded evidence against regenerated results.
- [Charter](CHARTER.md) — Human-owned requirements and the gate's signature/refinement checks.
- [Contract Controls](CONTROLS.md) — Mutant-based checks that contracts reject selected implementation changes.
- [Environment Premise Ledger](ENVIRONMENT_PREMISE_LEDGER.md) — Record environmental conditions on which evidence depends.
- [Execution Log](EXECUTION_LOG.md) — Hash-chained record of completed verification passes.
- [Producer Key Rotation](KEY_ROTATION.md) — Operational convention for rotating evidence-signing keys.
- [MCP Tool Contract](MCP_TOOL_CONTRACT.md) — Canonical tool contract shared by the Mumei MCP servers.
- [Report Schema](REPORT_SCHEMA.md) — JSON structure emitted by `mumei verify`.
- [Structured Feedback Schema](STRUCTURED_FEEDBACK_SCHEMA.md) — Loss-vector format used by verifier feedback and repair loops.
- [Zero-Human Challenge](ZERO_HUMAN_CHALLENGE.md) — Compiler-side account of verification evidence in autonomous code generation.

## Native artifacts & correspondence

- [HIR-to-LLVM Correspondence Design](DESIGN_HIR_LLVM_CORRESPONDENCE.md) — Investigation of correspondence from HIR to LLVM IR.
- [LLVM-to-Object Correspondence Design](DESIGN_LLVM_OBJECT_CORRESPONDENCE.md) — Staged design and implementation notes for LLVM/object correspondence.
- [Machine TV IR Model](DESIGN_MACHINE_TV_IR_MODEL.md) — Design comparison of Machine TV LLVM-IR models.
- [Object Acceptance Design](DESIGN_OBJECT_ACCEPTANCE.md) — Object-translation acceptance producer and current schema behavior.
- [Object Translation Correspondence Design](DESIGN_OBJECT_TRANSLATION_CORRESPONDENCE.md) — Proposed correspondence and validation boundary for object translation.
- [Extern Memory Footprints](EXTERN_MEMORY_FOOTPRINT.md) — Schema for memory effects reached through extern-function arguments.
- [Ensures Lemma Export](LEMMA_EXPORT.md) — Design-only trigger specification for exporting ensures lemmas.
- [Machine TV Array Admission](MACHINE_TV_ARRAY_PARAMETER_ADMISSION.md) — Design for admitting a bounded constant-index array subset.
- [Machine TV Independent Semantics](MACHINE_TV_INDEPENDENT_SEMANTICS.md) — Pilot for independent Machine TV semantics evidence.
- [Machine TV Memory Profile Expansion](MACHINE_TV_MEMORY_PROFILE_EXPANSION.md) — Design and probe inventory for lifter memory profiles.
- [Obligation ID Trial](OBLIGATION_ID_POC.md) — Read-only trial separating path identity from query identity.
- [Semantic Correspondence Format](SEMANTIC_CORRESPONDENCE_FORMAT.md) — Producer format for a bounded pure-i64 comparison fragment.
- [Source-to-HIR Correspondence](SOURCE_HIR_CORRESPONDENCE.md) — Bounded, read-only source-to-HIR representation profile.
- [Transformation-Edge Vocabulary](TRANSFORMATION_EDGE_VOCABULARY.md) — Versioned vocabulary for relations between compilation stages.

## Design notes & studies

- [Structural Recursion over ADTs](ADT_STRUCTURAL_RECURSION_DESIGN.md) — Design for structural-recursion termination evidence.
- [Array Fold Expressiveness Analysis](ARRAY_FOLD_SPEC_EXPRESSIVENESS_ANALYSIS.md) — Analysis of expressiveness gaps in array-fold specifications.
- [Capability Model Study](CAPABILITY_MODEL_STUDY.md) — Study of an object-based alternative to parameterized effects.
- [HIR-Centred Emitter Design](HIR_EMITTER_DESIGN.md) — Migration design for using HIR across built-in and plugin emitters.
- [Nonlinear Solver Hardness](NONLINEAR_SOLVER_HARDNESS_ANALYSIS.md) — Investigation of solver difficulty for nonlinear constraints.
- [Partial Proof Splitting Design](P3_PARTIAL_PROOF_SPLITTING_DESIGN.md) — Proposal for partial-proof splitting and window expansion.
- [Spec Health Timeout Study](SPEC_HEALTH_TIMEOUT_STUDY.md) — Investigation of hard timeouts for specification solver checks.
- [Native Bundle Verification Snapshot Analysis](analysis-verify-bundle-snapshot.md) — Read-only analysis of snapshot consistency during bundle verification.

## Project (roadmap, changelog, release)

- [Cross-Project Roadmap](CROSS_PROJECT_ROADMAP.md) — Canonical priority and status record for the Mumei ecosystem.
- [Roadmap](ROADMAP.md) — Mumei-local implementation checkpoints and current status.
- [Changelog](CHANGELOG.md) — Released and unreleased changes.
- [Release Readiness](RELEASE_READINESS.md) — Checklist for preparing a patch release.
- [Release Verification](RELEASE_VERIFICATION.md) — Independent verification steps for published release archives.
- [Benchmark Results](BENCHMARK_RESULTS.md) — Historical time-series results for the verification pipeline.
- [Evaluation Suite](EVALUATION_SUITE.md) — Time-series results for the documented evaluation suite.
- [Session Plans](SESSION_PLANS.md) — Sequential implementation plans and acceptance criteria.
