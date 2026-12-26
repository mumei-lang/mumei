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
Inventory: mumei.claim-graph-tcb-inventory/v1
Commit: 8ab2a4d1422c5c8c91e2b7610b289fc0670f5b9e
Components:
  lean.exporter: external_repo
  lean.translator: external_repo
  mumei.chain_coverage_loader: 2 .rs files, 1991 nonblank lines
  mumei.core_semantics_classifier: 1 .rs files, 371 nonblank lines
  mumei.hir_lowering: 4 .rs files, 3621 nonblank lines
  mumei.kernel_statement_matcher: 1 .rs files, 868 nonblank lines
  mumei.llvm_emitter: 28 .rs files, 54128 nonblank lines
  mumei.native_bundle_record: 3 .rs files, 39115 nonblank lines
  mumei.parser: 7 .rs files, 10046 nonblank lines
  mumei.proof_cert_loader: 10 .rs files, 6495 nonblank lines
  mumei.resolver: 7 .rs files, 8282 nonblank lines
  mumei.runtime_observation_projection: 1 .rs files, 626 nonblank lines
  mumei.smt_encoding: 10 .rs files, 26805 nonblank lines
  mumei.source_hir_checker: 2 .rs files, 2758 nonblank lines
  platform.linker_loader_os_hardware: platform
  producer.chain_coverage_matrix: external_tool
  producer.hir_mir: 4 .rs files, 7783 nonblank lines
  producer.independent_semantics: 3 .rs files, 18681 nonblank lines
  producer.llvm_tv: 2 .rs files, 5145 nonblank lines
  producer.machine_lift: 2 .rs files, 30542 nonblank lines
  producer.native_acceptance: 3 .rs files, 14593 nonblank lines
  tool.lean_kernel: external_tool
  tool.llvm: external_tool
  tool.z3: external_tool
Edges by status:
  hir -> mir [checked]: 7 .rs files, 44871 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.native_bundle_record, producer.hir_mir]; external_repo=0 []; external_tool=1 [producer.chain_coverage_matrix]; platform=0 []
  hir -> mir [assumed]: 7 .rs files, 44871 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.native_bundle_record, producer.hir_mir]; external_repo=0 []; external_tool=1 [producer.chain_coverage_matrix]; platform=0 []
  hir -> mir [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  hir -> mir [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  hir -> mir [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  hir -> solver_obligation [checked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  hir -> solver_obligation [assumed]: 29 .rs files, 49125 nonblank lines; mumei_code=[mumei.core_semantics_classifier, mumei.hir_lowering, mumei.parser, mumei.resolver, mumei.smt_encoding]; external_repo=0 []; external_tool=1 [tool.z3]; platform=0 []
  hir -> solver_obligation [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  hir -> solver_obligation [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  hir -> solver_obligation [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  llvm_ir -> object_code [checked]: 33 .rs files, 70712 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.llvm_emitter, producer.native_acceptance]; external_repo=0 []; external_tool=3 [producer.chain_coverage_matrix, tool.llvm, tool.z3]; platform=1 [platform.linker_loader_os_hardware]
  llvm_ir -> object_code [assumed]: 33 .rs files, 70712 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.llvm_emitter, producer.native_acceptance]; external_repo=0 []; external_tool=3 [producer.chain_coverage_matrix, tool.llvm, tool.z3]; platform=1 [platform.linker_loader_os_hardware]
  llvm_ir -> object_code [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  llvm_ir -> object_code [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  llvm_ir -> object_code [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  machine_code -> instruction_observables [checked]: 5 .rs files, 20672 nonblank lines; mumei_code=[mumei.chain_coverage_loader, producer.independent_semantics]; external_repo=0 []; external_tool=1 [producer.chain_coverage_matrix]; platform=1 [platform.linker_loader_os_hardware]
  machine_code -> instruction_observables [assumed]: 5 .rs files, 20672 nonblank lines; mumei_code=[mumei.chain_coverage_loader, producer.independent_semantics]; external_repo=0 []; external_tool=1 [producer.chain_coverage_matrix]; platform=1 [platform.linker_loader_os_hardware]
  machine_code -> instruction_observables [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  machine_code -> instruction_observables [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  machine_code -> instruction_observables [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  object_code -> runtime_observation [checked]: 4 .rs files, 39741 nonblank lines; mumei_code=[mumei.native_bundle_record, mumei.runtime_observation_projection]; external_repo=0 []; external_tool=0 []; platform=1 [platform.linker_loader_os_hardware]
  object_code -> runtime_observation [assumed]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  object_code -> runtime_observation [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  object_code -> runtime_observation [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  object_code -> runtime_observation [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  solver_obligation -> kernel_obligation [checked]: 11 .rs files, 7363 nonblank lines; mumei_code=[mumei.kernel_statement_matcher, mumei.proof_cert_loader]; external_repo=1 [lean.exporter]; external_tool=1 [tool.lean_kernel]; platform=0 []
  solver_obligation -> kernel_obligation [assumed]: 10 .rs files, 6495 nonblank lines; mumei_code=[mumei.proof_cert_loader]; external_repo=2 [lean.exporter, lean.translator]; external_tool=1 [tool.lean_kernel]; platform=0 []
  solver_obligation -> kernel_obligation [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  solver_obligation -> kernel_obligation [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  solver_obligation -> kernel_obligation [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> hir [checked]: 20 .rs files, 24707 nonblank lines; mumei_code=[mumei.hir_lowering, mumei.parser, mumei.resolver, mumei.source_hir_checker]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> hir [assumed]: 20 .rs files, 24707 nonblank lines; mumei_code=[mumei.hir_lowering, mumei.parser, mumei.resolver, mumei.source_hir_checker]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> hir [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> hir [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> hir [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> llvm_ir [checked]: 31 .rs files, 56774 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.llvm_emitter, producer.llvm_tv]; external_repo=0 []; external_tool=3 [producer.chain_coverage_matrix, tool.llvm, tool.z3]; platform=0 []
  source_atom -> llvm_ir [assumed]: 31 .rs files, 56774 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.llvm_emitter, producer.llvm_tv]; external_repo=0 []; external_tool=3 [producer.chain_coverage_matrix, tool.llvm, tool.z3]; platform=0 []
  source_atom -> llvm_ir [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> llvm_ir [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> llvm_ir [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> machine_code [checked]: 31 .rs files, 69339 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.llvm_emitter, producer.machine_lift]; external_repo=0 []; external_tool=3 [producer.chain_coverage_matrix, tool.llvm, tool.z3]; platform=1 [platform.linker_loader_os_hardware]
  source_atom -> machine_code [assumed]: 31 .rs files, 69339 nonblank lines; mumei_code=[mumei.chain_coverage_loader, mumei.llvm_emitter, producer.machine_lift]; external_repo=0 []; external_tool=3 [producer.chain_coverage_matrix, tool.llvm, tool.z3]; platform=1 [platform.linker_loader_os_hardware]
  source_atom -> machine_code [unchecked]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> machine_code [unsupported]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
  source_atom -> machine_code [inconsistent]: 0 .rs files, 0 nonblank lines; mumei_code=[]; external_repo=0 []; external_tool=0 []; platform=0 []
```

The baseline includes **34 active schema files** against `max_active: 34`.

## Schema-family budget

`schema_budget.max_active` is the active schema-family ceiling, and the
inventory lists the exact files matching `schema/*.schema.json`. Adding a
schema file requires either retiring/deprecating an existing active family
without increasing the budget, or raising `max_active` and adding a
`budget_history` entry with the consolidation reason. A schema marked
`deprecated` does not count as active; it is outside the budget only after the
file is removed. Non-schema files such as
`schema/bridge_lemma_catalog.json` are not part of the count.
