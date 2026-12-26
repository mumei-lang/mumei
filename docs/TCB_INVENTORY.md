# Claim-graph trusted-base inventory

## Purpose and boundary

The claim-graph TCB inventory makes the infrastructure relied on by each
disclosed edge status inspectable and provides a repeatable source-size
baseline. It is descriptive metadata only: it does not create a verification
verdict, establish a new trust decision, or change certificate, grade, policy,
or routing behavior.

The hand-authored, versioned inventory is
[`inventory/claim-graph-tcb.v1.json`](../inventory/claim-graph-tcb.v1.json).
Its boundary is the existing read-only `mumei.refinement-claim-graph/v1`
projection. Component paths name the repository code, external repositories,
tools, or platform boundaries relevant to the listed status; they are not a
proof that a producer or tool is authentic.

## How to read the inventory

`components` assigns each component an ID, kind, short description, and
implementation paths. `trusted_base_mapping` ties the existing trusted-base
strings to those component IDs. Each edge lists the components associated with
its `checked` and `assumed` status. The `unchecked`, `unsupported`, and
`inconsistent` lists are empty by design: they identify an absence, boundary,
or conflict, not an additional verification claim.

The table below is generated from the edge mappings in the inventory:

| From → to | Checked components | Assumed components |
| --- | --- | --- |
| `source_atom` → `hir` | `mumei.parser`, `mumei.resolver`, `mumei.hir_lowering`, `mumei.source_hir_checker` | `mumei.parser`, `mumei.resolver`, `mumei.hir_lowering`, `mumei.source_hir_checker` |
| `hir` → `solver_obligation` | — | `mumei.parser`, `mumei.resolver`, `mumei.hir_lowering`, `mumei.core_semantics_classifier`, `mumei.smt_encoding`, `tool.z3` |
| `solver_obligation` → `kernel_obligation` | `mumei.proof_cert_loader`, `mumei.kernel_statement_matcher`, `lean.exporter`, `tool.lean_kernel` | `mumei.proof_cert_loader`, `lean.translator`, `lean.exporter`, `tool.lean_kernel` |
| `hir` → `mir` | `mumei.chain_coverage_loader`, `mumei.native_bundle_record`, `producer.chain_coverage_matrix`, `producer.hir_mir` | `mumei.chain_coverage_loader`, `mumei.native_bundle_record`, `producer.chain_coverage_matrix`, `producer.hir_mir` |
| `source_atom` → `llvm_ir` | `mumei.chain_coverage_loader`, `mumei.llvm_emitter`, `producer.chain_coverage_matrix`, `producer.llvm_tv`, `tool.llvm`, `tool.z3` | `mumei.chain_coverage_loader`, `mumei.llvm_emitter`, `producer.chain_coverage_matrix`, `producer.llvm_tv`, `tool.llvm`, `tool.z3` |
| `llvm_ir` → `object_code` | `mumei.chain_coverage_loader`, `mumei.llvm_emitter`, `platform.linker_loader_os_hardware`, `producer.chain_coverage_matrix`, `producer.native_acceptance`, `tool.llvm`, `tool.z3` | `mumei.chain_coverage_loader`, `mumei.llvm_emitter`, `platform.linker_loader_os_hardware`, `producer.chain_coverage_matrix`, `producer.native_acceptance`, `tool.llvm`, `tool.z3` |
| `source_atom` → `machine_code` | `mumei.chain_coverage_loader`, `mumei.llvm_emitter`, `platform.linker_loader_os_hardware`, `producer.chain_coverage_matrix`, `producer.machine_lift`, `tool.llvm`, `tool.z3` | `mumei.chain_coverage_loader`, `mumei.llvm_emitter`, `platform.linker_loader_os_hardware`, `producer.chain_coverage_matrix`, `producer.machine_lift`, `tool.llvm`, `tool.z3` |
| `machine_code` → `instruction_observables` | `mumei.chain_coverage_loader`, `platform.linker_loader_os_hardware`, `producer.chain_coverage_matrix`, `producer.independent_semantics` | `mumei.chain_coverage_loader`, `platform.linker_loader_os_hardware`, `producer.chain_coverage_matrix`, `producer.independent_semantics` |
| `object_code` → `runtime_observation` | `mumei.native_bundle_record`, `mumei.runtime_observation_projection`, `platform.linker_loader_os_hardware` | — |

The HIR-to-solver edge is never `checked`: the Core semantics classifier
projects an admitted obligation as `assumed`, and an excluded obligation as
`unsupported`. Its `checked` mapping is therefore empty. Chain-cell
`assumed` mappings describe the producer/consumer boundary declared by the
inventory; the current chain-cell projection maps `verified` to `checked`,
`unknown`/`unchecked` to `unchecked`, and `not_applicable` to `unsupported`.
The supplied matrix producer is listed separately because its authenticity is
not established by the projection. The source-HIR checker currently emits
`checked`, `unchecked`, `unsupported`, or `inconsistent`; its `assumed` entry
records the same component boundary but is not currently reachable.

The size measurement counts repository `.rs` files and nonblank lines for
`mumei_code` components. It deduplicates files both within a component and
across the components of each edge/status. `external_repo`, `external_tool`,
and `platform` components are listed by ID but are not assigned source sizes.
Tests check component/path references, emitted edge pairs, and the schema
budget against the repository.

## Baseline measurement

The baseline below was measured from the R5 branch commit shown by the script.
Rerun it for each release candidate and record the per-edge totals and active
schema count alongside the previous release's values.

```text
<!-- R5 baseline output is inserted after the inventory/script commit. -->
```

## Schema-family budget

`schema_budget.max_active` is the active schema-family ceiling, and the
inventory lists the exact files matching `schema/*.schema.json`. Adding a
schema file requires either retiring/deprecating an existing active family
without increasing the budget, or raising `max_active` and adding a
`budget_history` entry with the consolidation reason. A schema marked
`deprecated` does not count as active; it is outside the budget only after the
file is removed. Non-schema files such as
`schema/bridge_lemma_catalog.json` are not part of the count.
