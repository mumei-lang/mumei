# Producer-side edge-classification metadata: stable contract, ownership, and versioning

Date: 2026-12-03
Issue: mumei#1660
Inputs: mumei-demo#493 prototype, mumei-audit-consumer-pilot#44 consumer cross-check,
`mumei-demo/scripts/evidence_edges.py` consumer-pinned taxonomy.

## Scope

Cross-repo inventory and design only. No implementation is widened in this slice.
Nothing here makes producer metadata independent evidence: every field discussed is
`producer_declared` by construction, and a consumer that ignores all of it must lose
nothing it has today.

## 1. Cross-repo inventory: where classification could be emitted

### mumei core (this repository)

| artifact | schema/status today | edge-metadata fit |
|---|---|---|
| `.proof-cert.json` proof certificates | `schema/proof-cert.schema.json` | **canonical owner candidate** for atom-level verification edges — the cert is already the object consumers pin |
| verification evidence descriptor | `schema/verification-evidence.schema.json` ("common evidence v1") | owner candidate for verification-run edges |
| native bundle manifest | emitted by `mumei native-bundle build` | owner candidate for bundle composition edges |
| machine-TV verdict descriptors | embedded in native-object acceptance (`schema/native-object-acceptance.schema.json`) | owner candidate for translation-validation edges |
| producer signature envelope | `schema/producer-signature.schema.json` | **must stay metadata-free**: it is raw evidence (a signature), not an evidence-chain manifest; adding classification inside the signed payload changes what is signed |
| Lean escalation bundles / bridge certificates | external (mumei-lean) | out of scope for this contract version |

### mumei-agent

| artifact | fit |
|---|---|
| migration-execution output (`*.migration-execution.json`) | owner candidate for extraction/migration edges — already carries `evidence_blockers` and weak-artifact markers |
| audit evidence artifact (action output) | owner candidate for audit edges |
| `forge_log.json` | **metadata-free**: raw operational log, not a manifest |
| heal/extract intermediate artifacts | **metadata-free**: transient pipeline data |

### mumei-demo

| artifact | fit |
|---|---|
| evidence packs (`*/evidence/pack.json`) | owner candidate per pack — the easter3 prototype already demonstrates additive optional fields here |
| `scenario.json` files | **metadata-free**: scenario wiring is not evidence |
| chain-evidence reports | consumer-side outputs; not producer metadata homes |

### consumer-pilot inputs

| artifact | fit |
|---|---|
| `PINNED_SOURCE.json` | consumer-owned acquisition record — **never** a producer metadata home |
| vendored pack bytes | read-only mirrors; classification travels inside the pack itself |

## 2. Canonical ownership rule

**One owner artifact per artifact family.** The owner is the artifact a consumer already
pins by digest. Metadata must not be duplicated across sibling files: duplication creates
the conflict problem the contract exists to prevent. If two artifacts disagree about the
same edge, the consumer fails closed — therefore the contract forbids the situation
structurally rather than adjudicating it.

- Verification edges → the proof certificate or verification-evidence descriptor (whichever
  the consumer pins; today that is the descriptor for chains, the cert for atoms).
- Bundle composition edges → the native bundle manifest only.
- Migration/audit edges → the migration-execution or audit evidence artifact only.
- Demo evidence packs → the pack manifest only (never the vendored copy, never README).

## 3. Vocabulary alignment without upgrade

The vocabulary is consumer-pinned in `mumei-demo/scripts/evidence_edges.py`. Producer
emission must use the same strings with the same meanings, but **the vocabulary's owner
remains the consumer taxonomy**; core/agent emitters treat it as a dependency to track,
not a thing they define. Renaming or splitting a class is a taxonomy-version event (§4),
never a unilateral producer decision. Producer metadata can never upgrade an independently
established edge — a field describing an edge is itself `producer_declared` regardless of
the class string it carries.

## 4. Compatibility and versioning rules

1. **Additive optional fields never bump schema versions.** A field absent means
   `not_established` — never failure, never evidence.
2. **Unknown vocabulary fails closed.** A consumer meeting a class string outside its
   pinned taxonomy treats the artifact's metadata as unsupported, not as a new class.
3. **Vocabulary changes are taxonomy-version events.** Consumers pin a taxonomy version;
   producers declare the taxonomy version they emit against. Mismatched versions degrade
   to structural-only checking (the pre-metadata baseline), never to failure of
   previously passable evidence.
4. **No universal schema bump.** Each owner artifact family versions independently;
   a pack format change does not imply a proof-cert change.
5. **Backward compatibility requirement:** a consumer that implements no metadata
   cross-check must produce bit-identical verdicts to today on the same inputs.

## 5. Mismatch semantics (contract-level, consumer-enforced)

| producer claim vs consumer-established class | verdict | consumer behavior |
|---|---|---|
| same class | agree | pass |
| strictly weaker | agree_conservative | pass with note |
| strictly stronger | producer_overclaim | **fail** |
| outside pinned vocabulary | unsupported | **fail closed** |
| terminal absence class as positive claim | invalid claim | **fail** |
| absent | not_established | pass with note |
| malformed metadata (unparseable, wrong type) | malformed | **fail closed** — malformed evidence is never partially creditworthy |

Strength ordering (weakest to strongest): `assumed_correspondence` < `producer_declared` <
`content_identity` < `finite_observation` < `translation_validation` < `semantic_equality`.
`unsupported`/`not_established` are terminal absence classes, not strengths.

## 6. Metadata-free artifacts (explicit)

Raw evidence must stay raw: producer signatures, machine object files, execution logs,
proof-store internals, vendored consumer copies, scenario wiring, transient pipeline
artifacts. The rule of thumb: if the artifact is itself the thing being verified rather
than a statement about verification, it carries no classification.

## 7. Implementation sequence (recommended)

1. **mumei core**: additive `edge_classification` optional block in the verification-evidence
   descriptor schema (no version bump), emitted only for edges the descriptor already
   describes; unit tests pin unknown-class passthrough and absence.
2. **mumei-agent**: same additive block in migration-execution output, limited to
   extraction/migration edges; the existing `evidence_blockers` vocabulary stays unchanged.
3. **mumei-demo**: extend the easter3 prototype pattern to the ymd2ord pack; add a
   cross-repo vocabulary-drift test pinning demo expectations against the consumer taxonomy
   file. The chain-evidence lane stays metadata-free until 1-2 stabilize.
4. **consumer-pilot**: adopt metadata cross-checking for ymd2ord mirroring the easter3
   implementation; add taxonomy-version pinning.
5. Only after 1-4 have operated: evaluate whether native bundle manifests need their own
   emission, as a separate schema decision with its own compatibility analysis.

Each step is its own issue and PR; none requires the others to land first except 3 before
4 within the demo/consumer pair.

## 8. What this design deliberately does not do

- No producer-controlled reclassification of consumer evidence, at any strength.
- No schema bump anywhere in this slice.
- No claim that producer metadata is independent evidence — it is `producer_declared`
  input whose entire value is semantic drift detection.
- No implementation beyond the already-merged easter3 reference prototype.
