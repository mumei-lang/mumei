# Three-layer evidence outcome projection

`schema/evidence-outcome-projection.schema.json` defines
`mumei.evidence-outcome-projection/v1.1`, the small mumei-owned slice of the
cross-repo outcome projection contract tracked by #1826, while retaining the
unchanged v1 shape as a legacy validation subset. The schema is a
representation contract only. It does not verify implementation correctness,
find implementation defects, approve a change, accept a release, prove host or
semantic equivalence, prove producer authenticity, or turn a finite replay,
hash equality, or an external tool exit code into deductive proof.

The mumei slice intentionally covers representative mappings for
`mumei verify` exit/result states, `mumei verify` atom result states,
`mumei verify-cert` certificate states, the mumei-agent audit evidence tiers
listed below, and migration `ready_for_human_review` packaging. It does not
change mumei-agent, mumei-lean, or mumei-demo producers, does not implement
their broader mappings, and does not complete #1826.

## Three layers that must not be flattened

A conforming projection separates these layers:

1. **Row/claim facts** (`row_facts`): facts about an already pinned evidence
   row and its proposition. `source_artifact_id` links the row to a declared
   artifact without replacing artifact/lane execution facts. Producer-local
   detail is preserved in
   `producer_detail`; the projection does not replace the producer's local
   vocabulary. When one producer field is insufficient, `local_outcome` may be
   a composite key such as
   `status=failed/outcome_class=refuted/failure_type=postcondition_violated`
   formed from verbatim producer fields; those raw field values remain in the
   preserved producer detail fields. This preservation is intentionally not
   unlimited verbatim capture: store only the minimum non-secret outcome detail
   needed for mapping drift detection. Credential values, credential-bearing
   environment assignments, and environment dumps must be omitted or replaced
   by redacted/presence markers. If a secret value itself is needed for
   interpretation, the projection is not safely representable and the consumer
   must fail closed.
2. **Artifact/lane execution facts** (`artifact_lane_facts`): whether lanes
   ran and whether expected artifacts existed, were missing before rows were
   generated, or contained malformed bytes. Missing artifacts, input errors,
   operational failures, partial lanes, blocked lanes, and fallback routing
   are not row-level claim outcomes.
3. **Consumer evaluation** (`consumer_evaluation`): mapping, binding,
   freshness, validation, independence, policy, trust admission, and policy
   effects as evaluated by the consumer. These are not producer facts.
   `mapping_state` describes row/claim producer-detail mapping; artifact and
   lane facts remain separately recorded even when no row mapping applies.

This separation is deliberate: an expected artifact missing before any row
exists is artifact state `missing_before_row_generation`, malformed bytes
found during validation are artifact state `malformed_bytes` plus consumer
`validation_outcome=rejected_malformed`, and an internal verifier error is a
lane `operational_failure`. None of those is negative evidence about a pinned
claim row.

## Proposition-relative positive and negative

`positive` means the row supports its pinned proposition. `negative` means
the row refutes that pinned proposition. Every row therefore carries a
`pinned_proposition` identity and statement; an outcome cannot float free of
the exact proposition it supports or refutes. Positive and negative do
**not** automatically mean implementation correctness or an
implementation-defect verdict. A verifier
counterexample can be proposition-refuting evidence while still requiring the
consumer's separate defect/policy interpretation. Conversely,
`unsupported`, `out_of_scope`, `not_checked`, `unknown`, missing evidence,
stale evidence, malformed evidence, and operational failure are not evidence of
implementation correctness and are not evidence of defect absence.

The row field `outcome_meaning` is fixed to
`proposition_relative_support_refutation`. Fields such as
`implementation_correctness`, `defect_verdict`, `approval`, or
`production_acceptance` are outside the schema and fail closed as unknown
fields.

## Composite facts instead of single-choice flattening

Production mechanisms, production causes, not-established reasons, failure
classes, and policy effects are arrays. A certificate-backed positive row can
therefore simultaneously record `checker_adjudication`, `certificate_recheck`,
and `hash_equality` without claiming that hash equality itself is deductive
proof. An inconclusive row can preserve both `solver_unknown` and
`solver_timeout` when the producer detail is composite. No arbitrary
precedence rule selects one cause and discards the rest.

Evidence scope is separate from outcome:

- `universal_within_declared_model`: universal evidence only inside the
  declared model/profile and assumptions;
- `finite_witness`: a finite witness, such as a counterexample that refutes
  a universal proposition;
- `finite_observation`: finite runtime/test observation;
- `bounded` or `partial`: explicitly bounded or partial evidence;
- `none` / `not_checked`: no usable evidence or no check performed.

Finite or partial evidence is not promoted to universal correctness evidence.
`manual_review_package` may record that review material was packaged, but it is
not sufficient content evidence for a `positive` or `negative` row by itself;
future human-review evidence needs a separate careful vocabulary and consumer
attestation rather than promotion through packaging. A finite witness can
refute a pinned universal proposition without becoming an implementation-defect
verdict. Conversely, generic `status=failed` is
ambiguous in the current producer vocabulary: it can accompany a
postcondition witness, a solver-inconclusive failure, or an input/encoding
failure. Only the detailed verification-report composite
`status=failed/outcome_class=refuted/failure_type=postcondition_violated` is
mapped to proposition-relative `negative`; coarse `status=failed` remains
`unsupported` for a pinned correctness proposition.

## Trust declarations and consumer-side evaluation

`trusted` rows are `trust_declared`, not positive correctness evidence. A
trust declaration can be recorded as a producer fact, but trust admission is
a consumer decision. The same separation applies to independence, freshness,
policy acceptance, and validation.

`evaluation_basis` makes this boundary machine-checkable. Evaluated consumer
results cannot be based on `producer_declaration`:

- accepted/rejected validation requires consumer schema validation, consumer
  artifact validation, or a verifier recheck;
- matched/mismatched binding requires consumer-recomputed binding;
- current/stale freshness requires consumer-recomputed freshness;
- independence/correlation evaluation requires consumer-independent checking
  or third-party attestation;
- policy disposition requires the consumer policy engine;
- trust admission requires consumer trust policy.

Therefore a producer may preserve strings such as “independent”, “fresh”,
“policy accepted”, or “trust admitted” in `producer_detail`, but those
strings cannot self-certify the corresponding consumer-side evaluation. The
regression fixtures include both the non-promoting valid projection and
invalid self-certified evaluation shapes.

`validation_outcome=accepted` means structural/verifier/artifact validation
acceptance only. It is not policy acceptance, trust admission, correctness
approval, or production acceptance. `consumer_artifact_validation` records
that artifact presence, shape, or byte validation formed the basis; it still
says nothing about proposition correctness.

## Required provenance and fail-closed handling

Every projection carries:

- `shared_taxonomy_version` (`mumei.evidence-outcome-taxonomy/v1.1` for the
  current audit/migration slice). That identifier pins the synchronized closed
  enum vocabulary in the projection and mapping schemas plus the meanings in
  this document;
- projection `schema_version` (`mumei.evidence-outcome-projection/v1.1` for
  projections using the current registry);
- producer artifact schema version;
- producer tool name/version;
- producer semantics version;
- mapping revision;
- consumer policy revision.

Consumers must also apply cross-field consistency checks that JSON Schema
cannot express: `artifact_id`, `lane_id`, `row_id`, and `proposition_id`
must be unique within a projection; a row's `source_artifact_id` must name a
declared artifact in `present` state; and a pinned mapping revision must cover
the preserved producer-local detail before that detail is interpreted.
Consumers fail closed when:

- producer-local detail has no entry in the pinned mapping revision
  (`mapping_state=fail_closed_unknown_producer_detail`);
- the taxonomy, projection schema, producer artifact schema, mapping
  revision, or consumer policy revision is unsupported
  (`fail_closed_unsupported_version`, or rejection before projection when the
  projection itself cannot be decoded);
- bytes or fields are malformed (`fail_closed_malformed_projection` or
  `validation_outcome=rejected_malformed`);
- required provenance or layer fields are absent or unknown fields attempt to
  smuggle in implementation verdicts, approval, or trust admissions.

A fail-closed mapping state cannot simultaneously have accepted validation,
accepted policy disposition, or admitted trust.

## Representative mumei mapping

`tests/fixtures/outcome-projection/mumei_mapping.json` is the versioned
representative mapping registry (`mumei.core-outcome-map/v1.1`) validated by
`schema/evidence-outcome-mapping.schema.json`. The label
`mumei.verify-report/v1` is this contract's pin for the current report schema
documented in `docs/REPORT_SCHEMA.md`; proof-certificate provenance uses the
artifact lines `mumei.proof-cert/v1.0` and `mumei.proof-cert/v1.1`, matching
the certificate `version` semantics documented in `docs/PROOF_CERTIFICATE.md`.
The audit/migration slice pins `mumei.audit-findings/v1` and
`mumei.migration-execution/v1` as producer artifact identities; it registers
their outcome projection semantics without changing the mumei-agent producer.
The top-level registry owner remains `mumei`, while audit/migration state
entries carry the per-state producer override `mumei-agent` so fixture
provenance cannot silently confuse the two tools.
Top-level producer artifact provenance identifies the primary producer artifact
for the projection, while each artifact entry carries its own schema version
for row binding. The current upstream verify output does not version the
module-summary and per-atom report shapes as separate artifacts;
`mumei.verify-report/v1` is therefore only this contract's conservative pin
for the documented report family. Splitting those artifact identities is
#1819/#1827-side follow-up work, and detail outside the representative mapping
must fail closed rather than be coerced into the nearest state. Each mapping
row-mapping entry also pins the producer artifact schema versions whose shape
it may interpret, so report and proof-certificate identities are not
interchangeable even when their local status strings overlap.

### `mumei verify` exit and aggregate result states

Exit codes and aggregate JSON statuses are primarily lane/artifact facts, not
per-claim evidence rows. They determine representative lane execution/failure
state only; whether a concrete lane produced row facts remains a fact of that
lane and is not inferred from the exit code. The mapping covers exit codes `0`
through `5` and aggregate summary statuses `passed`, `failed`, `inconclusive`,
`unverifiable`, `input_error`, and `internal_error`. `unverifiable` is the
special run status for an inconclusive run with unverifiable atoms and no
failed atoms. Aggregate `passed` and the
verification-report `status=success` string are different vocabularies and are
not interchangeable. Exit-code lane detail therefore carries only the exit
state; report or aggregate status detail must use their distinct state kinds:

| Producer state | Projection treatment |
| --- | --- |
| exit `0` / aggregate `passed` | lane completed; positive support requires pinned atom rows |
| exit `1` / aggregate `failed` | lane completed; negative support requires pinned atom rows |
| exit `2` | usage error lane state |
| exit `3` / aggregate `inconclusive` or `unverifiable` | partial/inconclusive lane state, not defect absence |
| exit `4` / aggregate `input_error` | input/extraction lane failure |
| exit `5` / aggregate `internal_error` | operational lane failure |

### `mumei verify` report-result states

Verification-report rows use the actual report fields `status`,
`outcome_class`, and, when present, `failure_type`. These states belong to the
`mumei.verify-report/v1` artifact identity. Report `status=success` is not an
aggregate `json_status`; aggregate summary output uses `passed` for the
corresponding verified run. These states must not be reinterpreted as
proof-certificate atom statuses or aggregate verdicts.

| Report-result detail | Row projection |
| --- | --- |
| `status=success/outcome_class=passed` | proposition-relative `positive`, universal within the declared model |
| `status=failed/outcome_class=refuted/failure_type=postcondition_violated` | proposition-relative `negative` with finite witness scope |
| `status=failed` without sufficient outcome/failure detail | `unsupported`; never automatic negative evidence |

### `mumei verify --proof-cert` atom statuses

These atom statuses belong to proof-certificate artifacts emitted during
verification. The mapping registry scopes them to `mumei.proof-cert/v1.0` and
`mumei.proof-cert/v1.1`; the same local status string in a verify-report
artifact is outside the mapping and must fail closed rather than borrow the
certificate interpretation.

| Certificate atom status | Row projection |
| --- | --- |
| `verified` | proposition-relative `positive`, universal within the declared model |
| `failed` | `unsupported` without verification-report outcome/failure detail; never automatic negative evidence |
| `skipped` | `not_checked`; no correctness or defect-absence evidence |
| `trusted` | `trust_declared`; a trust declaration, not positive correctness evidence |
| `escalation_candidate` | `not_established`, partial/inconclusive |
| `unknown` | `not_established`, partial/inconclusive |
| `unverifiable` | `out_of_scope`; outside the checked model, not defect absence |

### `mumei verify-cert` states

| Certificate state | Row projection |
| --- | --- |
| `proven` | proposition-relative `positive`; composite checker/certificate/hash evidence |
| `trusted` | `trust_declared`, not positive correctness evidence |
| `changed` | `not_established` because the source/certificate binding mismatches |
| `dependency_changed` | `not_established` because dependency freshness/binding is uncertain |
| `dependency_unchecked` | `not_established` because dependency freshness was not checked |
| `stale_translator` | `not_established` stale bridge evidence |
| `unproven` | `not_established`; not automatic proposition refutation |
| `axiom_rejected` | `not_established` because bridge evidence was rejected |
| `missing` | `not_established` missing evidence, not proposition refutation |

Certificate recheck and hash equality are binding/evidence-chain mechanisms.
They do not regenerate deductive proof by themselves and do not erase the
original proof assumptions or trust boundaries.

### audit evidence tiers

Audit tiers are producer-local evidence-provenance states, not severity or CI
acceptance verdicts. The registry keeps that distinction proposition-relative
and separates extraction/environment lane failure from row-level findings:
`unsupported_extraction` and `environment` rows are extraction-coverage or
operational facts, while lane `lane_state` extraction/environment failures
remain artifact/lane execution facts.
`mumei.audit-findings/v1` is the pinned artifact identity for these rows.
Audit tier detail is row-only: `audit_evidence_tier` must not be copied into
lane producer detail, and `evidence_tier` / `verification_basis` are valid only
on audit tier row detail, never on verify/verify-cert rows or non-audit lanes.
The fixture semantics version is the upstream fail-closed tier validation contract
`mumei.audit-tier-validation/v1`; the canonical effective runtime/evidence
identity remains #1819/#1827 follow-up work. Rows preserve `evidence_tier` and
`verification_basis` as non-secret producer detail, and the consumer
consistency oracle rejects missing, mismatched, or contradictory tier/basis
metadata using the same fail-closed compatibility matrix instead of guessing
which field is authoritative. Bare tier states remain conservative; composite
`tier/verification_basis=...` states are registered only where the preserved
basis justifies the more precise mechanism and scope. When such a composite is
registered, a row carrying that basis must use it exactly; bare use of the
basis, suffix mismatch, tier mismatch, or unregistered composite detail fails
closed rather than borrowing the nearest tier interpretation.

| Audit tier | Projection treatment |
| --- | --- |
| `verified_defect_evidence` | proposition-relative `negative` with bounded scope and checker adjudication; `verified_defect_evidence/verification_basis=z3` uses the more precise finite-witness solver composite; never an implementation-defect verdict beyond the pinned proposition |
| `llm_hypothesis` | `unsupported` for an implementation correctness proposition; the bare state is mechanism-conservative, while `llm_hypothesis/verification_basis=z3` registers composite `llm_influenced_extraction` plus `solver_model_witness` detail without flattening |
| `spec_quality` | lane-summary operational fact, `out_of_scope` for implementation correctness |
| `unsupported_extraction` | lane-summary extraction-coverage fact, `out_of_scope` for implementation correctness; never defect evidence or defect absence |
| `environment` | lane-summary operational environment fact, `out_of_scope` for implementation correctness; nothing about the implementation was learned |
| `spec_refinement_candidate` | reserved lane-summary state, `out_of_scope` for implementation correctness |

The `llm_hypothesis/verification_basis=z3` fixture records solver-backed
checking over an LLM-influenced extraction as multiple mechanisms and causes.
It does not become verified defect evidence because the extraction chain
itself is unverified; a bare `llm_hypothesis` without that basis does not
claim solver-backed checking either. Producer strings claiming independence, freshness, policy
acceptance, or trust admission remain producer detail only; consumer-side
evaluation stays unavailable/not-evaluated unless independently established.

### migration execution readiness

`ready_for_human_review` in `mumei.migration-execution/v1` is reviewer-ready
packaging for generated `.mm` evidence. Migration execution detail is lane-only
and must not be copied into row producer detail. Structurally it is a completed lane
carrying the `manual_routing` failure/routing class: completion means only that
the packaging lane ran, never that a pinned proposition is correct or approved.
The migration fixture uses that artifact contract as its conservative
producer-semantics label because the canonical effective configuration identity
remains #1819/#1827 follow-up work. It is a lane/artifact state, not a
positive row, approval, correctness evidence, adequacy judgment, semantic
equivalence claim, or production acceptance. The registry therefore maps it to
a completed packaging lane with no row fact. Blocked and operational migration
states are outside this slice unless their producer-local detail is registered
in a later mapping revision.

The representative mapping uses `checker_adjudication` where the producer state
establishes a checker outcome but does not expose enough detail to distinguish
solver deduction, Lean discharge, certificate delegation, or another checker
mechanism. More specific mechanisms may be used only when the preserved
producer detail actually establishes them; otherwise the consumer must leave
the detail unmapped or fail closed.

## Additive-compatible and breaking changes

A change is additive-compatible only when every existing required field and
taxonomy value keeps its prior meaning for a consumer that explicitly supports
both versions. Minor versioning does **not** mean a v1-only consumer can read
a v1.1 artifact: because the schema and taxonomy are closed, a v1-only
consumer must reject the v1.1 version identifiers rather than parse them and
coerce unfamiliar values into a nearest enum.

The audit/migration slice required closed-vocabulary and closed-structure
extensions, so it is explicitly minor-versioned as:

- projection schema `mumei.evidence-outcome-projection/v1.1`;
- mapping schema `mumei.evidence-outcome-mapping/v1.1`;
- shared taxonomy `mumei.evidence-outcome-taxonomy/v1.1`;
- mapping revision `mumei.core-outcome-map/v1.1`.

The v1.1 extensions are the audit command/state kinds, migration execution
state kind, `llm_influenced_extraction`, structured audit `evidence_tier` /
`verification_basis` producer detail, and per-state producer-tool overrides in
the mapping registry. They do not change the interpretation of the v1
verify/verify-cert entries. A v1 projection or v1 registry that uses only the
old fields, values, and `mumei.core-outcome-map/v1` remains a valid legacy
subset under the v1.1 schemas. Conversely, a v1-labelled artifact that carries
v1.1 commands, state kinds, fields, mechanisms, or per-state producer overrides
is version-inconsistent and fails closed even if the unified v1/v1.1 JSON
Schema can structurally parse it. Revision consistency is also conditional on
content: a v1.1 projection or registry may pin `mumei.core-outcome-map/v1`
only when it uses solely the legacy v1 subset. Any audit/migration command or
state kind, structured audit detail, `llm_influenced_extraction`, per-state
producer override, or audit/migration producer artifact identity requires
`mumei.core-outcome-map/v1.1`, including when the extension appears only in
lane producer detail. Version and revision consistency are therefore required
consumer-side consistency rules in addition to JSON Schema validation.

Adding a required field, adding a field that changes interpretation, relying
on unknown fields, or adding closed taxonomy vocabulary without a versioned
consumer-visible compatibility boundary is breaking even if the producer
considers the field optional.

Breaking changes include:

- changing the meaning of `positive`, `negative`, trust declarations, or
  evidence scopes;
- removing or renaming existing taxonomy values or required fields;
- widening a single-value field into an incompatible shape;
- changing layer ownership so producer facts and consumer evaluations merge;
- changing required provenance semantics;
- changing a mapping revision's interpretation of an existing producer-local
  state;
- changing the projection schema or taxonomy version in a way the consumer
  does not support.

Old consumers must fail closed when they see an unsupported projection schema
version, taxonomy version, producer artifact schema version, mapping revision,
consumer policy revision, or unknown producer-local detail. They must not
guess a nearest enum value, apply a precedence rule, or treat unsupported /
out-of-scope / not-checked states as correctness evidence or defect absence.
If additional producer detail changes the evidence mechanism, scope, or cause
but the pinned mapping revision does not encode that detail, the consumer must
also fail closed instead of using the coarse state as a closest match.

## Boundary with related work

This document does not implement the semantic/effective runtime configuration
or evidence identity pinning work in #1819/#1827. The fixtures use
`mumei.verifier-policy/79`, the verifier-policy generation currently mixed
into proof hashes, as a conservative producer-semantics provenance label. This
is not the canonical semantic/effective configuration identity; that identity
remains owned by #1819/#1827. The audit/migration slice is registry-only and
does not change mumei-agent or mumei-demo producers. Mappings for the broader
mumei-lean harness taxonomy and mumei-demo evidence-matrix states remain #1826
follow-up work.
