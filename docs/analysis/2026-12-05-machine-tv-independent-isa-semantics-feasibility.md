# Machine-TV independent ISA semantics pilot — feasibility investigation

Date: 2026-12-05
Status: docs-first investigation/scoping only; implementation prohibited

## Boundary

This document examines public structure inside `mumei-lang/mumei` only. It does not touch external repositories, implement a semantics, execute new validation, or claim correctness, adequacy, translation correctness, semantic preservation, authenticity, defect absence, or outcome quality.

## Current connection points

The existing implementation already has a narrow structural seam:

1. `mumei-emit-llvm/src/machine_tv.rs` disassembles x86-64 bytes into `Instruction { offset, mnemonic, operands }` records.
2. The same file interprets those instructions into solver-visible `MachineState` transitions. The ISA semantics are therefore embedded in the Machine-TV implementation rather than exposed as an independently replaceable artifact.
3. `mumei-emit-llvm/src/machine_tv_cpu_differential.rs` compares Machine-TV behavior with CPU-observed states for selected programs. This is a useful differential oracle, but hardware behavior is not itself an independent formal ISA semantics.
4. `mumei-emit-llvm/src/translation_validation.rs` validates source/HIR against LLVM IR for explicitly admitted pure scalar subsets. This stage is upstream of native object/machine comparison and has a different semantic gap.
5. `src/commands/native_bundle.rs`, `src/commands/native_bundle/evidence.rs`, and `schema/native-object-acceptance.schema.json` expose native evidence boundaries through `build_id`, `llvm_sha256`, `object_sha256`, `evidence_fingerprint`, checked/unchecked scopes, and function outcomes.

The strongest structural connection point is the boundary between disassembly output and state-transition encoding. A second is the evidence descriptor boundary, where a future semantics implementation/version pin could be recorded without changing what the evidence proves.

## Present independence gap

The current design does not provide two independent ISA semantics implementations. The decoder produces a small textual instruction surface, then the same Machine-TV lane both parses and interprets it. CPU-differential checks can catch implementation divergence on executed cases, but they do not provide a shared formal semantics contract or exhaustive cross-check.

The `Instruction` shape is also not yet a stable ISA-level contract: mnemonic/operand strings are convenient for the current interpreter but are not a normalized encoding of machine bytes, addressing modes, operand widths, flags, memory ordering, or control-flow semantics.

## Structural options

| option | design | strengths | costs/risks |
|---|---|---|---|
| A. explicit internal semantics interface | define a versioned instruction-stream/semantics interface consumed by the existing Machine-TV lane | smallest architectural change; creates a testable seam | still one producer unless a second implementation is written |
| B. dual independent encoders inside repo | keep the current optimized encoder and add a deliberately simple reference encoder for the same admitted instruction subset | practical cross-check without external repositories | same repo ownership limits independence; divergence triage may be costly |
| C. external formal ISA semantics adapter | connect to an independently maintained formal x86-64 semantics through evidence files | strongest conceptual independence | external dependency/versioning/trust boundary; explicitly out of scope for this investigation |
| D. CPU-differential-only pilot | extend existing hardware comparison without a formal semantics contract | cheap incremental assurance | coverage-bounded; hardware oracle is not a formal ISA specification |
| E. certify decoder output first | replace mnemonic/operand strings with a normalized bounded instruction encoding before any semantics pilot | makes downstream comparisons reproducible | does not itself supply semantics |

## Recommended pilot scope

Recommended first slice: **E plus B**.

1. Freeze a narrow x86-64 integer/control-flow subset already admitted by Machine-TV.
2. Define a versioned instruction-stream contract that preserves exact machine bytes, offsets, instruction length, mnemonic class, operand structure, width, flags affected/read, memory operands, and control-flow kind. Unsupported forms fail closed.
3. Introduce an explicit semantics interface for state transition outcomes.
4. Cross-check the existing interpreter against a simple reference encoder over deterministic small programs and mutation cases.
5. Report only agreement/divergence/unknown/outside-profile over exact instruction streams. Do not promote agreement to translation correctness.

A future external formal-semantics adapter (option C) can be evaluated only after this internal contract exists; otherwise there is no stable boundary to connect.

## Candidate evidence additions

Any later implementation should consider adding, behind schema versioning:

- instruction-stream contract version;
- semantics implementation id/version/digest or source revision;
- machine byte digest and object digest;
- admitted instruction subset digest;
- cross-check outcome counts by class;
- divergence reproduction artifact references;
- explicit unchecked semantics dimensions.

These are identity/process evidence only. They must not be represented as semantic correctness or producer authenticity.

## Feasibility conclusion

A pilot is structurally feasible because the disassembly-to-state-transition seam already exists. The blocking design gap is not compute feasibility but lack of a normalized instruction-stream contract and a second semantics implementation. The recommended path is an internal narrow-slice pilot first, keeping external formal semantics as a later optional adapter.

## Non-goals

Do not claim machine-code correctness, translation preservation, ISA completeness, hardware equivalence, semantic correctness, authenticity, defect absence, or outcome quality from this scoping or from future cross-check agreement alone.
