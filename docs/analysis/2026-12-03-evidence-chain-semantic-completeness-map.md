# Evidence-chain semantic completeness map

Date: 2026-12-03
Issue: mumei#1664
Cross-references: design contract #1661 (`docs/analysis/2026-12-03-producer-edge-metadata-contract.md`),
emission step 1 #1663 (`docs/analysis/2026-12-03-verification-evidence-edge-classification.md`).

This map classifies, per core artifact family, which verification relationships are
**evidenced**, which are **assumed**, which are **producer-declared only**, and which are
**absent/unsupported** — in the consumer-pinned vocabulary with its strength ordering
(`assumed_correspondence` < `producer_declared` < `content_identity` < `finite_observation`
< `translation_validation` < `semantic_equality`). Nothing here promotes producer-declared
claims into independent evidence; "established" always means *by the artifact as it exists
today*, not by an idealized reading.

## Family 1: proof-cert (`.proof-cert.json`, `schema/proof-cert.schema.json`)

Canonical owner for: atom-level Z3 verification outcomes.

| edge | current class | notes |
|---|---|---|
| digest/identity | `content_identity` | `certificate_hash`, per-file sha — consumer-recomputable |
| verdict | `producer_declared` | `all_verified` and per-atom outcomes are the verifier's own declaration; nothing independent discharges them |
| source-correspondence | `assumed_correspondence` | the cert binds file digests, but that the *verified semantics* correspond to the source is trusted-parser/encoder territory (cert states versions, not proof) |
| translation-validation | absent | proof-certs predate machine-TV binding; no object correspondence inside |
| dependency/composition | `content_identity` for inputs, verdict composition producer-declared | package fields pin names/versions; cross-cert composition is not itself evidenced |
| external evidence | absent | no TSA/sigsum/witness binding inside the cert |
| absent/unsupported | semantic_equality (kernel-checked) — explicitly not claimed; Lean escalation is a separate artifact family | |

Notable: `additionalProperties: true` in the schema — extensions do not fail closed,
which weakens malformed-evidence behavior relative to the descriptor family.

## Family 2: verification-evidence descriptor (`schema/verification-evidence.schema.json`)

Canonical owner for: standalone verification-relationship representation (post-#1663 the
owner of producer edge-classification emission).

| edge | current class | notes |
|---|---|---|
| digest/identity | `content_identity` | subject/specification sha256 |
| verdict | `producer_declared` | `result`/`execution` are self-report; now explicitly classified as such by `edge_classification.verdict` |
| source-correspondence | `assumed_correspondence` | declared in-band since before the metadata work; now machine-readable |
| translation-validation | `translation_validation` for the object-acceptance emission path; bounded, producer-computed | consumer re-validation is a separate question |
| dependency/composition | absent | descriptor is single-obligation; composition is the list envelope's concern |
| external evidence | absent | |
| absent/unsupported | `semantic_equality` unsupported by design; malformed input fails closed (`additionalProperties: false`) | |

## Family 3: native bundle manifest / evidence (`src/commands/native_bundle/`)

Canonical owner for: bundle composition and native execution evidence.

| edge | current class | notes |
|---|---|---|
| digest/identity | `content_identity` | object/IR sha256 pins |
| verdict | `producer_declared` | acceptance verdicts are self-report; `edge_classification` deliberately absent pending sequence step 5 |
| source-correspondence | `assumed_correspondence` | IR↔source link is inherited assumption |
| translation-validation | `translation_validation` | the machine-TV object↔IR correspondence is the family's core evidence — but bounded (finite input classes, register-convention assumptions explicit in scope bounds) |
| dependency/composition | `content_identity` for artifact paths; composition semantics producer-declared | no machine-readable edge metadata yet |
| external evidence | absent in-core; sigsum witnessing exists demo-side as separate chain evidence | |
| absent/unsupported | unbounded deductive proof (explicitly excluded in exclusions) | |

## Family 4: machine-TV / native-object acceptance (`schema/native-object-acceptance.schema.json`)

Canonical owner for: object↔IR translation-validation verdicts.

| edge | current class | notes |
|---|---|---|
| digest/identity | `content_identity` | llvm_sha256/object_sha256, evidence_fingerprint |
| verdict | `producer_declared` | `accepted` is the lifter's own verdict |
| source-correspondence | n/a (not this family's edge) | |
| translation-validation | `translation_validation` | the schema is exactly this; honest scoping via `checks_performed`/`checks_not_performed` — the *consumer* must read both lists |
| dependency/composition | absent | |
| external evidence | absent | |
| absent/unsupported | whole-program correspondence (per-function bounded scope), host ABI final semantics | |

Gap note: `checks_not_performed` is the honesty surface but there is no consumer-side
convention pinning that a consumer actually evaluated it — consumers can accept the
verdict while ignoring the negative space.

## Family 5: producer signature (`schema/producer-signature.schema.json`)

Canonical owner for: producer-authenticity binding. **Raw evidence, metadata-free by design
(see #1661).**

| edge | current class | notes |
|---|---|---|
| digest/identity | `content_identity` | subject_digest binding to signed bytes |
| verdict | n/a — signatures assert authenticity, not correctness | |
| source-correspondence | n/a | |
| translation-validation | n/a | |
| dependency/composition | absent | |
| external evidence | `finite_observation` at most | signature verifies key-controlled production at a time; key provenance/trust is itself absent — no key registry binding in-core |
| absent/unsupported | producer honesty (a valid signature over false claims is still valid) — correctly not claimed anywhere, but easy to misread as stronger than it is | |

## Family 6: proof-store / cache (`mumei-core/src/resolver/proof_store.rs`)

Canonical owner for: incremental re-verification avoidance. **Operational cache, not an
evidence artifact at all** — its content must never be read as evidence.

| edge | current class | notes |
|---|---|---|
| all edges | `not_established`/absent by design | cache hits replicate prior verdicts; policy versioning (`VERIFIER_POLICY_VERSION`, #1640) is the trust boundary, pinned as producer-declared configuration |
| risk | a cache hit surfacing in output indistinguishable from fresh verification would be a semantic gap — currently the verifier reports cache provenance in output (`reason: cached`), which is the honest shape | |

## Family 7: execution-chain (`src/commands/execution_log.rs`)

Canonical owner for: ordered execution-event journaling.

| edge | current class | notes |
|---|---|---|
| digest/identity | `content_identity` | hash-chained append-only log — chain integrity is consumer-recomputable |
| verdict | `producer_declared` | events are self-report of the executing producer |
| source-correspondence | n/a | |
| translation-validation | n/a | |
| dependency/composition | `content_identity` for chain linkage | |
| external evidence | absent in-core; sigsum witnessing of chain heads is demo-side | chain head ↔ witness binding is the strongest currently-unowned edge |
| absent/unsupported | execution-finality (log completeness — absence of events is invisible to the chain itself) | |

## Semantic gaps, ordered by adoption impact

1. **Verdict independence gap (highest impact).** Every verdict edge in every family is
   `producer_declared`: a single producer-binary compromise or defect fabricates the entire
   chain. Adoption impact: a consumer asked to trust mumei evidence currently trusts the
   producer binary for everything except bit-identity. This is the gap the consumer-pilot
   reruns partially cover for verification only, with no coverage for machine-TV verdicts
   or bundle acceptance.
2. **Negative-space blindness gap.** machine-TV honesty lives in `checks_not_performed` and
   scope bounds, but no consumer-side convention forces evaluation of the negative space.
   Adoption impact: consumers can silently treat bounded translation-validation as unbounded.
3. **External-evidence unbinding gap.** sigsum/TSA witnessing exists only demo-side, and the
   witness↔artifact binding is not owned by any core artifact. Adoption impact: timestamped
   existence evidence cannot travel with the artifact family it witnesses.
4. **Composition-semantics gap.** Bundle composition and multi-cert composition are
   producer-declared with no machine-readable edges; digest-level identity exists per part
   but the composition claim ("these parts form this whole") is unevidenced.
5. **Source-correspondence assumption depth.** `assumed_correspondence` for parser/encoder
   trust is honestly labeled but structurally load-bearing everywhere; no incremental path
   exists to strengthen any slice of it.

## Follow-up issue proposals

### Proposal A — consumer re-validation harness for machine-TV acceptance verdicts (gap 1/2)
- Owner artifact: `native-object-acceptance` descriptor (consumer-side harness, no schema change).
- Compatibility: additive consumer tooling; producer emission unchanged; absent harness means
  `not_established` exactly like the consumer-pilot verification rerun.
- Negative controls: tampered object bytes, truncated `checks_not_performed`, verdict flip,
  stale build_id binding.
- Explicitly does not establish: unbounded correspondence, host ABI semantics.

### Proposal B — witness-binding extension point in verification-evidence descriptors (gap 3)
- Owner artifact: verification-evidence descriptor, additive optional `external_witnesses`
  array (digests of witness statements + their own provenance), no version bump per the
  additive-optional rule.
- Compatibility: absence is `not_established`; unknown witness types pass through
  structurally for consumer fail-closed handling — mirroring the edge_classification rules.
- Negative controls: witness digest mismatch, witness overclaim (witness statements are
  `finite_observation` and must never upgrade verdict edges), malformed witness entries
  fail closed.

### Proposal C — composition edge declarations in native bundle manifests (gap 4)
- Owner artifact: native bundle manifest, additive optional `composition` block declaring
  part-of edges with their classes (`content_identity` for digest-pinned parts,
  `producer_declared` for assembly claims).
- Compatibility: evaluated only after sequence steps 1-4 stabilize (per #1661 step 5);
  absence degrades to today's behavior.
- Negative controls: missing part digest, composition cycle, part reclassification attempt.

## Non-goals and explicit distinctions

- This map is **semantic completeness evidence**, not adoption or specification-quality
  evidence: a complete map entry does not mean the underlying specification is adequate,
  the contracts non-vacuous, or the evidence sufficient for any adoption decision.
- No schema, verdict, hash or emission behavior changes are proposed or made in this issue.
- Producer-declared remains producer-declared everywhere above; nothing in the follow-up
  proposals creates independent evidence by declaration.
- Acceptance-rate/acceptance-count framing is excluded: gaps are ordered by adoption impact,
  and closing them is not expected to increase any acceptance metric.
