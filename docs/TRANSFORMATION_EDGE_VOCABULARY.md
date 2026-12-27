# Transformation-edge vocabulary v1

`mumei.transformation-edge/v1` is a schema-versioned projection vocabulary for
relations between source, HIR, MIR, LLVM IR, object code, linked executables,
machine code and execution observables. It is implemented by
`mumei-core/src/transformation_edge.rs` and represented by
`schema/transformation-edge.schema.json`.

The first slice is deliberately a **common vocabulary plus projection layer**.
It does not introduce a universal IR, does not change producer bytes, does not
change producer-internal meaning, and does not change any verification verdict,
certificate, acceptance decision or machine-TV coverage.

## Boundary

A projected edge is representation metadata only. Even when its status is
`checked`, the edge does **not** mean that all machine code was verified, that
semantic equivalence is established outside the recorded profile, that the
producer is authentic, or that ABI/runtime/OS/loader behavior is covered. The
exact boundary string is pinned in the schema and in every projected record:

> transformation-edge projection metadata only: it reclassifies producer-disclosed edges without rerunning or upgrading verification, establishing semantic equivalence, validating all machine code, authenticating producers, or promoting certificates, acceptance or grades.

`consumer_recheck` is separate from `status`: an edge can record a producer-side
checked result while no consumer-side recheck is available, and a recheck can
be available even when the producer-side cell remains unchecked or unsupported.
Availability means that an existing consumer CLI can independently rerun or
compare the cell-scoped evidence; it does not mean that rerun succeeds,
upgrades the edge, or validates anything outside the edge profile. When a
recheck is unavailable, `procedure` is explicit null and `reason` says why.

## Common vocabulary

| Field | Values / rule |
|---|---|
| `relation_kind` | `equivalence`, `refinement`, `conservative_approximation`, `identity`, `observation` |
| `status` | `checked`, `assumed`, `unchecked`, `unsupported`, `inconsistent` |
| `bounded_profile` | Recorded profile, or explicit null when the source surface does not record one |
| `input_domain` | Recorded input domain, or explicit null when unavailable |
| `evidence` | Pinned evidence report `kind`/`sha256`/`entry` when the source surface discloses one, otherwise explicit null |
| `excluded_behavior` | Behavior outside the edge's scope; empty only means none was disclosed |
| `failure_mapping` | Optional failure dispositions, ledger references, and finite execution metadata; absent on older or unannotated edges |
| `backend` | Toolchain name plus explicit nullable compiler/LLVM/Z3/target identities |
| `consumer_recheck` | `available` with a procedure, or `unavailable` with null procedure and reason; chain-coverage availability additionally carries schema-versioned `linkage` metadata |
| `from` / `to` | Edge node labels; `sha256` records a digest-shaped content or artifact identity disclosed by the source surface (its exact binding is defined by that surface), while `identity` preserves a non-digest logical output identity such as an obligation id. Both are explicit null when absent |
| `projection.legacy` | The producer vocabulary this edge was projected from |

### Failure mapping and execution evidence

An annotated edge lists one disposition each for `trap`, `kill`,
`exhaustion` (of target execution resources, not verifier budget), `panic`,
`abort`, and `no_response`. Each disposition gives a reason and one
classification: `abnormal_termination` or `incomplete_execution` when modeled,
and `model_unsupported` (no relevant model), `unmappable` (no faithful
correspondence), or `check_unimplemented` (no check in this projection) otherwise.
No classification maps a failure to success. On the machine-lift edge, the
producer's exact `division_trap` exclusion with a pinned machine-TV report
reference is `model_unsupported`; it is not
an observed trap or a new check. An omitted table does not imply that failure
behavior was checked.

`environment_premise_ids` refer by exact ID to the associated environment
premise ledger. The surface identifies its ledger and evidence entries; schema
validation does not resolve them or establish that the premises hold. A null
`success_witness` records that successful completion was not witnessed.
`event_occurrences` record individual observed events separately: a request
may be observed even when the run immediately fails, and no occurrence is a
general progress claim. A new `finite_execution` surface is always an
`observation` and must attach the table. It can be `checked` only with an
explicit profile, input domain, and positive execution witness. The surface
must check the witness's actual completion.

### Evidence bindings

Endpoint digest bindings remain surface-defined rather than a new claim:
object-acceptance projections reuse the descriptor's pinned LLVM/object
artifact digests for `llvm_ir` and `object_code` endpoints; semantic-contract
projections reuse the sidecar's source/specification/HIR/MIR content digests
where the edge names those nodes; chain-coverage v1 cells do not carry endpoint
digests, so their projected endpoint digests are explicit null. Source→HIR
correspondence projections use the source atom content hash and compiler-local
HIR fingerprint generated by the read-only correspondence checker. A digest in an
endpoint binds only what the source surface already pinned. Chain-coverage
`evidence` references are preserved as evidence-report identities only; they
do not authenticate the report producer or make the matrix itself a recheck
procedure. `entry` is an opaque surface-local key (for example an atom,
obligation or symbol), not a trusted filesystem path. Projection never invents
instance identity that the source cell does not carry: a chain-coverage edge
must therefore be consumed together with the matrix row key or pinned evidence
entry it was projected from; the v1 edge is not a standalone replacement for
the matrix.

When a chain-coverage cell has an existing consumer-side CLI replay, the edge
may carry `consumer_recheck.linkage` with schema version
`mumei.chain-cell-recheck-linkage/v1`. The linkage records the matrix row key,
matrix cell, exact pinned evidence kind/digest/entry, native-bundle build ID,
matrix source-closure digest (`source_closure_sha256`, copied from the matrix
`source_sha256` field; for multifile bundles this is the merged closure source
digest) plus any multifile source-input member digests, a closed procedure
kind, a command template and the canonical comparison the consumer must
perform; the comparison is bound to the procedure kind and pinned entry rather
than being a free-form approval or acceptance decision. The member pins
preserve the original input closure composition without inventing a new
identity key. Claim Book consumption rechecks both member digests and the
closure by rebuilding it through the same multifile admission/preparation
route as the producer for multifile inputs. The linkage does not re-key rows
or evidence entries: LLVM rows use `<atom>_source_to_llvm_user_body`,
while machine, independent-semantics and acceptance rows use the object symbol
already used by the matrix (`__mumei_user_main` for atom `main`, otherwise the
atom name).
A row/entry mismatch, malformed digest, missing artifact or outside-profile
input is inconsistent or fail-closed input, never a `checked` recheck result.
The linkage is an index into detailed evidence and existing CLI behavior, not
a replacement for an acceptance decision, matrix-wide correctness, deductive
proof, producer authenticity or all-machine-code validation.

`relation_kind` describes the intended scoped relationship only; `status`
describes the evidence state for that relationship. In v1 those words mean:

| Term | Meaning |
|---|---|
| `equivalence` | behavioral correspondence in both directions within the recorded profile/domain |
| `refinement` | the target implements or refines the source within the recorded profile/domain |
| `conservative_approximation` | a deliberately conservative model or placement approximation; exclusions name the gap |
| `identity` | structural or compiler-local identity metadata, never semantic equivalence by itself |
| `observation` | a relation to execution or instruction observables rather than a complete machine model |
| `checked` | the source surface records positive scoped evidence for the edge claim |
| `assumed` | a producer-disclosed or pinned claim is carried without independent replay |
| `unchecked` | no positive scoped evidence is recorded |
| `unsupported` | the edge is outside the supported profile/domain |
| `inconsistent` | the source surface explicitly records conflicting or inconsistent evidence |

A `checked` status is still bounded by the exact profile, domain, exclusions,
assumptions, backend identity, evidence pin when present and boundary in the same
edge.

Unknown JSON fields, unknown enum values, malformed digests, inconsistent
recheck availability, empty legacy provenance, duplicate JSON object keys and
overclaim-shaped fields such as `verification_verdict` or
`all_machine_code_verified` fail closed.

## Surface projections

Horizon 1/2 project four surfaces without changing their producer artifacts:

| Source surface | Projection entry point | Legacy examples | Common projection |
|---|---|---|---|
| Native object acceptance (`mumei.native-evidence-acceptance/v1`/`v2`) | `project_object_acceptance_edge` | `checked_*`, `unchecked_not_translation_validated` | `checked`, `unchecked`, `unsupported` or `inconsistent` according to the explicit validation table; known object/LLVM relations become `refinement`, `equivalence` or `conservative_approximation` |
| Semantic-contract sidecar (`mumei.semantic-contract/v1`) | `project_semantic_contract_edge` | `disclosed_not_independently_validated`, `compiler_local_fingerprint_not_equivalence`, `not_executed_by_extractor`, `unchecked_not_translation_validated` | `assumed`, `unchecked`, `unsupported` or `inconsistent` according to the explicit validation table; extraction/lowering relations become `identity`, `refinement`, `equivalence` or `conservative_approximation` |
| Chain coverage matrix (`mumei.chain-coverage/v1`) | `project_chain_coverage_cell` | `verified`, `unknown`, `unchecked`, `not_applicable` | `checked`, `unchecked` or `unsupported`; transformation cell names select the edge and relation kind |
| Source→HIR correspondence (`mumei.source-hir-correspondence/v1`) | generated by `inspect-source-hir` | `source_hir_pure_scalar_lowering`, `deterministic_source_hir_comparison` | `checked`, `unchecked`, `unsupported` or `inconsistent`; the bounded pure scalar profile fixes `identity` for `source_atom -> hir` |

The only v1 `checked_*` validation methods are
`checked_hir_llvm_model_correspondence`,
`checked_llvm_ir_object_model_correspondence`,
`checked_object_link_correspondence` and
`checked_source_machine_tv_within_profile`. In object-acceptance descriptors
they can project to `checked` only with the descriptor's recorded outcome or
validated source-machine-TV consistency. In semantic-contract sidecars the
same strings only name the method declared by the native profile; because the
sidecar carries no per-edge outcome, they project to `unchecked` rather than
`checked`. A future producer string such as `checked_<new-method>` is unknown
vocabulary and fails closed until the projection table and migration rule are
updated.

Source→HIR correspondence edges are generated from fresh read-only checker
results rather than reclassified producer-disclosed artifacts. Their endpoint
digests bind the source atom content and compiler-local HIR representation
only; the canonical elaborated contract hash is carried in the enclosing
correspondence evidence record, not as a semantic-equivalence identity.

Semantic contracts do not have a separate input-domain field; their projection
uses the first input-representability assumption as `input_domain` and keeps
it in `assumptions` as well.

Important mapping rules:

- object-acceptance `checked_*` means `checked` only inside the descriptor's
  recorded object/profile boundary and outcome model;
- semantic-contract `checked_*` method names remain `unchecked` because the
  sidecar does not carry their outcomes;
- sidecar `disclosed_not_independently_validated` means `assumed`, not checked;
- compiler-local HIR/MIR fingerprints remain `unchecked` identity metadata,
  never semantic equivalence;
- the chain-coverage `source` cell is not projected: it pins source-proof
  evidence rather than disclosing a transformation relation, so the projection
  API rejects it instead of fabricating a `source_atom -> specification` edge;
- chain-coverage `verified` on evidence-backed TV/acceptance cells means
  `checked` only for that cell's own scoped claim, and only when the cell also
  carries pinned evidence, a bounded profile, and an input domain; missing
  positive-evidence scope is malformed projection input rather than a checked
  edge;
- chain-coverage digest pins identify artifact bytes, not producer intent or
  truth, so chain projections carry explicit unverified-producer assumptions;
- chain-coverage recheck availability is procedure availability only. It is
  limited to cell/evidence pairs the existing CLI can replay (`llvm_tv` through
  `recheck-evidence`, ordinary machine/independent observables through
  `recheck-machine-tv`, and object acceptance through
  `recheck-object-acceptance`); HIR/MIR compiler-local identity, missing
  evidence and object/machine profiles without a corresponding CLI admission
  remain `unavailable` with explicit reasons. Single-writable-loan matrices also
  remain unavailable: current matrix production does not pin loan object
  acceptance, and the pinned artifact set does not determine a unique existing
  replay path for that admission. Evidence kinds that do not match the
  row/cell binding are inconsistent projection input, not an availability state;
- chain-coverage `unknown` and `unchecked` both project to `unchecked` because
  neither is positive scoped evidence; the legacy value remains in
  `projection.legacy.status`;
- `not_applicable` / `outside_profile` projects to `unsupported`, never to
  `checked` or `assumed`.

## Fail-closed migration and compatibility rules

The legacy artifacts remain byte-compatible: no field is renamed or removed in
`mumei.native-evidence-acceptance`, `mumei.semantic-contract` or
`mumei.chain-coverage`. Consumers that do not use the projection see no change.
Consumers that do use it must apply these rules:

1. exact schema version `mumei.transformation-edge/v1` is required;
2. relation and validation strings are mapped only through the explicit tables
   implemented in core;
3. unknown positive relation or validation vocabulary is a projection error,
   not an unchecked edge;
4. explicit unsupported and outside-profile vocabulary is represented as
   `status: unsupported` and must carry an explicit exclusion or legacy reason;
   it is never treated as unknown positive vocabulary;
5. inconsistent input is represented as `status: inconsistent` when the source
   surface explicitly says so, otherwise malformed input is rejected;
6. a missing profile/domain is explicit null, not a fabricated unrestricted
   domain; for a chain-coverage `verified` cell that absence also makes the
   positive projection inconsistent input because a checked chain cell must be
   scoped and evidence-backed;
7. legacy strings stay available under `projection.legacy` for audit and
   migration, but consumers must not treat them as a second competing status
   vocabulary.

## Non-goals for v1

- no universal IR;
- no CPU, OS, loader or ABI completeness model;
- no expansion of machine-TV coverage;
- no Claim Book grade promotion;
- no inference from one edge to a whole chain;
- no claim that object acceptance covers runtime observation semantics.

Later integration may connect these projections to Claim Book upper summaries,
but that composition must preserve the same per-edge boundaries rather than
collapsing them into a single verified/not-verified badge.

The separate [Refinement Claim Graph v1](REFINEMENT_CLAIM_GRAPH.md) composes
disclosed source-HIR, verifier-encoding and chain-coverage edges as a
read-only report; it does not promote a whole-chain verdict or establish
semantic equivalence or compiler correctness.
