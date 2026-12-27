# Refinement Claim Graph v1

## Purpose and boundary

`mumei.refinement-claim-graph/v1` is a read-only projection of disclosed
per-layer evidence. It makes the claim boundaries from source through
verification and execution inspectable without treating them as an end-to-end
compiler proof.

The report does not rerun verification or establish semantic equivalence or
compiler correctness. If a proof certificate is supplied, its structure and
freshness are checked only to project eligible kernel evidence; this does not
promote Proof Certificates, Claim Book entries, Seal Grade, Trust Inventory or
routing, and does not change verification, caching, grading or routing
decisions. Its schema is
[`schema/refinement-claim-graph.schema.json`](../schema/refinement-claim-graph.schema.json).

The trusted base is exactly:

- mumei parser, resolver and elaborator
- verifier SMT encoding of HIR obligations
- SMT solver
- LLVM code generation outside checked chain-coverage cells
- linker, loader, operating system and hardware

The per-edge component paths and schema-family budget are recorded in the
[claim-graph TCB inventory](TCB_INVENTORY.md) and its
[versioned JSON inventory](../inventory/claim-graph-tcb.v1.json).

## Nodes and edges

Each atom has two paths: `verification` and `execution`. The graph always emits
these nine edges in this order:

| # | Path | From → to | Relation | Disclosed source and status |
| --- | --- | --- | --- | --- |
| 1 | verification | `source_atom` → `hir` | copied from source-HIR correspondence | Status, bounded profile, input domain, excluded behavior, evidence and assumptions are copied from the existing source-HIR projection; the reason is its disclosed legacy reason. |
| 2 | verification | `hir` → `solver_obligation` | `refinement` | `assumed` only for atoms admitted by `mumei.core-source-semantics/v2`; otherwise `unsupported`. |
| 3 | verification | `solver_obligation` → `kernel_obligation` | `equivalence` | `unchecked` without eligible proof-certificate evidence; `assumed` for a fresh passed Lean dual check or current Lean proof with passed axiom audit; `checked` only under the kernel-statement correspondence profile described below. |
| 4 | execution | `hir` → `mir` | `identity` | The `hir_mir` chain-coverage cell. |
| 5 | execution | `source_atom` → `llvm_ir` | `equivalence` | The `llvm_tv` chain-coverage cell. |
| 6 | execution | `llvm_ir` → `object_code` | `refinement` | The `native_acceptance` chain-coverage cell. |
| 7 | execution | `source_atom` → `machine_code` | `equivalence` | The `machine_lift` chain-coverage cell. |
| 8 | execution | `machine_code` → `instruction_observables` | `observation` | The `independent_semantics` chain-coverage cell. |
| 9 | execution | `object_code` → `runtime_observation` | `observation` | `checked` only for a pinned single/module bundle and matching `accept-observations` descriptor under `mumei.runtime-observation.pinned-single-invocation/v1`; otherwise `unchecked`. |

The report reuses `RelationKind`, `EdgeStatus` and `EvidenceReference` from the
transformation-edge vocabulary. It does not define a second relation, status or
evidence vocabulary. Every edge serializes `input_domain` as a string or null
and `excluded_behavior` as an array, preserving the disclosed scope. Fixed
edges without a scope use null and an empty array.

The `core_semantics` schema accepts both v1 and v2. The
`definedness_obligations` field is optional so existing v1 reports remain
valid.

For chain-coverage edges, the report also copies the cell's assumptions,
input domain and excluded behavior alongside its status, profile and evidence.
A `checked` status therefore remains bounded by the source cell's disclosed
input domain and exclusions; it does not establish broader coverage.

For an admitted atom, edge 2 always discloses:

- verifier SMT encoding of HIR is trusted without an independent
  encoding-soundness proof.

It also discloses an assumption for each reported definedness obligation:

- `definedness obligation divisor_nonzero is checked by the verifier's division-safety check only when verification runs and passes; this graph does not establish that it did`;
- `definedness obligation i64_arithmetic_no_overflow is checked only for body arithmetic and only when verification runs with --check-i64-overflow; contract-clause arithmetic is interpreted over unbounded Int and is not checked; otherwise 64-bit wrapping runtime arithmetic is not preserved`;
- `definedness obligation signed_division_no_overflow (i64::MIN / -1) is checked only for body division and only when verification runs with --check-i64-overflow; contract-clause division is interpreted over unbounded Int and is not checked; this graph does not establish that verification ran with --check-i64-overflow`.

When no definedness obligations are present, the encoding-soundness
assumption is the only assumption on edge 2. Edge 2 remains `assumed`; the
claim graph does not promote any obligation to `checked`.

An excluded atom's edge 2 reason begins
`outside mumei.core-source-semantics/v2:` and lists its classifier exclusions.
This is an explicit limitation, not a new verification result.

## Pinned evidence inputs

`mumei inspect-claim-graph <INPUT> [--format text|json]` emits the report
without changing verification decisions. JSON includes the schema, package
version, input file, boundary, trusted base, optional pinned inputs, one graph
per atom and a summary. The text form prints the schema and boundary, each
edge, and the weakest status for each path.

An optional matrix can be supplied as a path and digest:

```text
mumei inspect-claim-graph program.mm --format json \
  --chain-coverage chain-coverage.json <SHA256>
```

The CLI uses the existing pinned chain-coverage reference helper. Invalid,
unreadable or incorrectly pinned input exits with the input-error code. When a
matrix is supplied but has no row for an atom, its five chain-cell edges are
`unchecked` and identify the matrix as the source. When no matrix is supplied,
those edges are `unchecked` with source `not_supplied`. An unrecognized cell
status is fail-closed as `unchecked`.

An optional proof certificate can also be pinned by path and SHA-256:

```text
mumei inspect-claim-graph program.mm --format json \
  --proof-cert proof-cert.json <SHA256>
```

The certificate must be a regular file within the input size cap, match its
SHA-256, and pass the proof-certificate loader's translator-version and
evidence-generation validation. Freshness is checked against the current
module for each graph atom by display name. A stale, changed, dependency-changed,
dependency-unchecked, missing or otherwise non-current entry leaves the kernel
edge `unchecked` and names the certificate status in its reason.

For a fresh certificate, a passed Z3/Lean dual check, or a `lean_verified`
result with current Lean metadata and a passed axiom audit, projects the kernel
edge as `assumed`. It includes the translator profile, an evidence reference to
the pinned certificate, the theorem name in its reason, and the assumptions
that translator correspondence is trusted and the Lean kernel/allowed axioms
passed audit. Absent or rejected Lean evidence remains `unchecked`. Without
`--proof-cert`, existing graph edge semantics are preserved and the optional
top-level `proof_cert` field is omitted.

A native bundle record and the `accept-observations --json` descriptor can be
pinned together:

```text
mumei inspect-claim-graph program.mm --format json \
  --native-bundle-record bundle/native-bundle.json <BUILD_ID> \
  --runtime-observation runtime-observation.json <SHA256>
```

Both files must be readable, valid and match their supplied digests. The
descriptor must be accepted under the single/module observation scope, have a
recorded pin envelope, report the exit-status, stdout, stderr and
runtime-observation checks, and bind to the supplied native-bundle record via
`evidence_fingerprint`. Core recomputes the current source binding and `main`
atom content hash with the native-bundle preparation path. A supplied chain
coverage matrix must name the same build. Only edge 9 for the entry atom
`main` can become `checked`; sibling atoms remain `unchecked`. Multifile
records are not supported by this profile. The command performs no execution
and does not rerun native acceptance.

The checked edge is bounded by profile
`mumei.runtime-observation.pinned-single-invocation/v1`: one no-argument
invocation with closed stdin, empty environment, executable-directory working
directory, a 30-second timeout and 65,536-byte per-channel cap, on some host
of the descriptor's recorded OS/architecture. It excludes other inputs or
invocations, historical execution, ABI/process/runtime semantics beyond the
three observed channels, and producer authenticity. Its assumptions are that
the unsigned descriptor was emitted by `mumei native-bundle
accept-observations`, and that the loader, OS and hardware are trusted. A
single finite observation is not a deductive proof of the atom contract.
Without `--runtime-observation`, the optional top-level
`runtime_observation` field is omitted and existing edge 9 output is
byte-identical.

### Kernel-statement correspondence

For an edge that F3 would already project as `assumed`, the optional
`LeanResultMetadata.kernel_statement` can refine that edge under profile
`mumei.kernel-statement-correspondence.int-scalar/v1`. Core admits only the
declared scalar-Int subset and structurally parses the recorded theorem
declaration, then compares its requires, ensures, binders, and any body
definition with the canonical expressions derived from the current atom.
`checked` means this bounded structural correspondence succeeded; Core does
not rerun Lean or verify the theorem's truth. A mismatch becomes `unchecked`.
If the source is outside the profile or the metadata is absent, the existing
F3 projection is unchanged.

The checked edge carries these assumptions:

- Lean kernel and audited axioms are trusted.
- The certificate's `kernel_statement` is the statement of the theorem the
  Lean kernel checked (bridge exporter fidelity; the generated `.lean` source
  is not re-read).
- Correspondence is structural over Lean `Int` and the verifier's unbounded
  `Int` encoding for `+`, `-`, `*`, comparisons and Boolean connectives; it
  does not establish 64-bit runtime semantics.
- The HIR-to-solver encoding is a separate edge and remains assumed.

This projection is read-only: it changes no verification verdict, certificate
status or `all_verified`, policy, Seal Grade, Trust Inventory, Claim Book, or
routing. The solver-obligation edge remains independently `assumed`; a
`checked` kernel edge is not proof promotion or compiler-correctness evidence.

Each path's `weakest` status is the maximum-ranked status among its edges:
`checked < assumed < unchecked < unsupported < inconsistent`. It summarizes
only that path's disclosed edges; it does not infer a verdict for the whole
program. `summary.edges_by_status` counts the emitted edge statuses.

## Status meanings and non-goals

- `checked`: the referenced producer projection reports a checked edge within
  its recorded scope; this is not a claim about the complete compiler.
- `assumed`: the edge depends on an explicit trusted assumption.
- `unchecked`: no qualifying evidence is consumed for that edge.
- `unsupported`: the source is outside the declared semantic boundary.
- `inconsistent`: disclosed inputs conflict under the existing projection.

In particular, `checked` cells do not imply semantic equivalence across the
entire chain. An edge status is not a proof-certificate verdict, acceptance
receipt, Seal Grade, Trust Inventory entry or routing instruction. Runtime
observation remains a finite, bounded observation, and loader, OS and
hardware remain in the trusted base.
