# Assurance rendering projection

`schema/assurance-rendering.schema.json` defines `mumei.assurance-rendering/v1`, a presentation projection of canonical assurance evidence for machine consumers, practitioners, and adoption decision-makers.

The rendering is **not** a second source of truth. `mumei.assurance-matrix/v1` remains the canonical evidence model. This contract does not add a proof grade, promotion rule, universal semantic IR, whole-program correctness claim, production approval, host-language semantics proof, or end-to-end evidence composition.

## Evidence sources and authority

1. **Assurance Matrix v1** is authoritative for row state, scope, assumptions, correspondence payload, observation payload, negative-control payload, trusted base, and `by_state` counts.
2. **Evidence Outcome Projection v1.3** may be referenced for producer row/lane/consumer facts. It does not replace matrix states.
3. **Proof certificates, reports, observations, controls, chain coverage, external checks, and trust inventories** are artifact provenance. They are inputs to the matrix, not independent verdicts in the rendering.
4. **mumei-agent audit tiers and field-effectiveness measurements** are measurements or hypotheses in their own scopes. They must not overwrite matrix states or become proof grades.

A renderer projects; it does not re-adjudicate. In particular, it must not recompute a matrix row state from `correspondence.status`, proof-certificate status, Lean metadata, field effectiveness, or an external tool exit code.

This contract does not change default `verify`, `claims`, certificate, Claim Book, or MCP output. To emit the projection as an explicit opt-in artifact alongside a Claim Book, run:

```sh
mumei claims app.mm --out-dir reports --assurance-rendering practitioner
```

Accepted `--assurance-rendering` audience values are `machine`, `practitioner`, and `adopter`. The command writes `reports/assurance-rendering.json` projected directly from the canonical `mumei.assurance-matrix/v1` while leaving existing `claimbook.json`, `CLAIMBOOK.md`, and `verify --json` outputs unchanged.

## Machine-readable shape

A rendering has these required top-level fields:

| Field | Rule |
| --- | --- |
| `schema` | exactly `mumei.assurance-rendering/v1` |
| `source_schema` | exactly `mumei.assurance-matrix/v1` |
| `audience` | `machine`, `practitioner`, or `adopter` |
| `subject_module` | repository-relative module identity, never a secret-bearing or checkout-local absolute path |
| `source` | matrix artifact reference, producer/checker/policy identities when available, and mapping revision |
| `trusted_base` | complete copy of the matrix trusted base |
| `by_state` | complete 11-state row-count map, including zero counts |
| `items` | one projected item per canonical matrix row; no silent deletion or merge |
| `boundary_notice` | explicit non-goal and non-established boundary statement |

Each item carries `subject`, `claim`, `state`, `detail`, `scope`, `freshness`, `assumptions`, `provenance`, and `presentation`. Optional canonical passthroughs are `semantic_profile`, `correspondence`, `observation`, `negative_controls`, `external_check`, `failure_context`, and row `artifacts`. Passthrough objects remain owned by their canonical schemas; the rendering does not redefine them.

`freshness` is a projection, not a new evidence state: `current` means no drift is known for the row inputs, `stale` means current inputs no longer match the recorded evidence, `unchecked` means the inputs needed for freshness are absent, and `not_applicable` means the row has no freshness identity. `certificate_integrity`, when present, preserves the Claim Book vocabulary `match`, `mismatch`, `incomparable_version`, or `absent`.

`scope.established`, `scope.non_established`, and `scope.bounds` are required arrays. A deductively established row still has non-established boundaries. `presentation.next_actions` are structured repair/evidence directions only; they are not verification results.

## Rendering profiles

| Profile | Required emphasis | Must not do |
| --- | --- | --- |
| `machine` | exact closed vocabulary, schema-valid JSON, canonical references, checker/policy identities, artifact digests, structured next actions | drop rows, infer states, accept count mismatches, treat unknown fields as v1, emit secrets or environment dumps |
| `practitioner` | concise scope-qualified explanation, counterexample reference and fidelity when present, repair direction, positive confirmation with boundaries | print a bare `verified`/`passed`, hide solver unknowns, emit `[metrics]`, Rust debug loss structures, secrets, or checkout-local paths |
| `adopter` | target use case, non-goals, integration cost, operational burden, measured effectiveness, gap counts, independent recheck path | collapse evidence to one score or pass rate, promote tests/observations/field measurements to proof, hide host/projection correspondence gaps |

## Matrix-state rendering rules

| Canonical state | Required rendering treatment |
| --- | --- |
| `deductively_established` | positive confirmation only within the attached `semantic_profile`; state that it is recorded source-contract discharge, not independent revalidation or runtime correctness |
| `bounded` | show profile, input domain, excluded behavior, assumptions, evidence reference, and consumer recheck state when present |
| `heuristic` | show mutation counts and surviving/unanalyzable mutants; `weak` or `inconclusive` controls are warnings, not success |
| `observational` | show supporting/contradicting/neutral sample counts; contradicting observations must remain visible |
| `assumed` | show trusted declarations, assumed clauses, and limiting premises as assumptions, not evidence |
| `identity_only` | show hash/input identity only; failed or inconclusive external reported outcomes must remain visible |
| `inconsistent` | show the negative evidence and its exact scope; solver counterexamples are not runtime reproductions by themselves |
| `unknown` | show as undecided, with budget/encoding/recheck next actions; never success or defect absence |
| `unsupported` | show the unsupported fragment/profile boundary; never success or defect absence |
| `stale` | show drift and refresh requirement; do not carry forward an active `semantic_profile` |
| `unchecked` | show missing inputs/stages and what evidence is needed; never success or defect absence |

`by_state` counts are row counts, not atom counts and not a pass rate.

## Mapping from existing evidence vocabularies

### Core verification outcome classes

These values may populate `failure_context`; they do not create matrix states.

| Core `outcome_class` | Rendering use |
| --- | --- |
| `passed` | positive context only when the canonical matrix row is already `deductively_established` |
| `refuted` | counterexample/repair context for a canonical negative row, normally `inconsistent` |
| `contradictory_spec` | specification-conflict context; not an implementation-defect verdict by itself |
| `vacuous` | spec-quality warning; never proof of usefulness |
| `timeout`, `resource_limit`, `unknown` | undecided context for `unknown` rows |
| `unsupported_fragment`, `encoding_error` | support-boundary context for `unsupported` or input/encoding failure rows |

Counterexample fields preserve `exact`, `bounded`, or `approximate` fidelity plus provenance. When a replayable artifact exists, `failure_context.counterexample_artifact` references it and `failure_context.replay_command` records the consumer-visible replay command. A counterexample may refute the pinned contract proposition without proving runtime reproduction or host-language implementation behavior.

### mumei-agent audit evidence tiers

| Audit tier | Rendering use |
| --- | --- |
| `verified_defect_evidence` | defect evidence only inside the pinned extraction/projection scope and artifact provenance |
| `llm_hypothesis` | unverified hypothesis; never evidence |
| `spec_quality` | quality measurement; never proof or defect evidence by itself |
| `unsupported_extraction` | extraction/support boundary |
| `environment` | operational environment fact, separated from claim evidence |
| `spec_refinement_candidate` | human-review candidate, not a verified refinement |

### Field-effectiveness classifications

Field effectiveness is projected in adoption/measured-effectiveness sections, not into matrix row states.

| Classification | Rendering use |
| --- | --- |
| `discriminating` | measured discrimination for frozen paired `.mm` projections; host/projection correspondence remains separate |
| `vacuous_or_weak` | weak-contract measurement and repair signal |
| `overstrict` | requirement/domain mismatch measurement |
| `non_discriminating` | measurement that the pair is not distinguished |
| `unsupported` | excluded or out-of-profile measurement |
| `inconclusive` | indeterminate measurement, including encoding mismatch, timeout, missing evidence, or indeterminate controls |

A field-effectiveness `passed` result must be shown with in-profile/out-of-profile denominators and the unchecked host/projection correspondence boundary.

## Consumer and versioning rules

Consumers must:

1. validate the exact schema identifier before interpretation;
2. reject unknown v1 fields instead of treating them as stable v1 keys;
3. verify that `by_state` exactly matches the row states in `items`;
4. preserve `unknown`, `unsupported`, `stale`, and `unchecked` in every aggregate view;
5. keep attached negative payloads visible under `observational`, `heuristic`, and `identity_only` states;
6. treat malformed, unfamiliar, mismatched, secret-bearing, or unverifiable input as fail-closed;
7. never infer implementation correctness, defect absence, approval, production acceptance, host equivalence, or semantic equivalence.

Producers must use additive evolution only. Existing keys cannot be renamed or removed in place. New optional fields require a new schema version such as `mumei.assurance-rendering/v1.1`; strict v1 consumers may reject them. If Assurance Matrix introduces a state outside the v1 enum, a v1 renderer cannot represent it and must fail closed rather than coerce it to a nearby state.

## Negative fixtures

`tests/fixtures/assurance-rendering/` contains positive fixtures for all three profiles and negative fixtures covering:

- missing gap-state keys and count mismatches;
- `unknown`, `unsupported`, or `unchecked` evidence promoted into success language;
- stale rows carrying an active semantic profile;
- hidden contradicting observations;
- hidden weak/inconclusive negative controls;
- hidden failed external-check outcomes.

`tests/test_assurance_rendering_schema.py` is the executable contract gate. It also mutates the valid fixtures to cover unknown schema versions, unknown additive fields under strict v1 validation, wrong mapping revisions, missing practitioner next actions, missing machine provenance, and missing or empty adopter adoption context.

## Responsibility boundary

- [#3230](https://github.com/mumei-lang/mumei/issues/3230) owns the canonical Assurance Matrix evidence contract across CLI, MCP, certificates, and reports.
- [#3239](https://github.com/mumei-lang/mumei/issues/3239) owns persona-specific usability and adoption projections of that evidence.

This document and schema belong to `#3239`. They do not redefine matrix semantics, evidence production, acceptance gates, proof certificates, Claim Book grading, or trust policy.
