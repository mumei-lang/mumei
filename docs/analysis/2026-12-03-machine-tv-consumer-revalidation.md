# Machine-TV consumer re-validation harness (issue #1666)

Date: 2026-12-03. Implements Proposal A of
`docs/analysis/2026-12-03-evidence-chain-semantic-completeness-map.md`:
consumer-side independent re-validation of existing machine-TV /
native-object acceptance evidence. Not coverage expansion, not
acceptance-rate chasing.

## What already existed

`native-bundle recheck-object-acceptance` already replayed a saved
`accept-object --json` descriptor against a fresh consumer-executed
object acceptance: artifact reproduction, object symbol/call-edge/link
correspondence, machine-TV evaluation, evidence-fingerprint binding,
bit-for-bit descriptor equality, optional producer-signature binding.
That machinery is the independent recomputation path; this slice did not
need to build it.

## What this slice adds

1. **Edge classification in the machine-readable recheck report.** The
   `mumei.native-object-acceptance-recheck/v1` JSON document now carries
   `edge_classification` distinguishing what the consumer establishes
   from what remains producer-declared:

   - `digest_identity` — `content_identity` / established. The consumer
     recomputes the evidence fingerprint and descriptor binding
     independently; equality is bit-for-bit.
   - `verdict_consistency` — `content_identity` / established. The saved
     descriptor fields equal the fresh recomputation exactly.
   - `fresh_recomputation` — `finite_observation` / established, with
     the explicit caveat that this is consumer-executed recomputation
     *with the same toolchain*: consistency evidence, not independence
     from shared toolchain defects.
   - `verdict_independence` — `producer_declared` / **not_established**.
     The recomputation reuses the producer toolchain, so verdict
     independence from it is honestly not established by this report.
     This is the gap the completeness map identified; closing it needs
     a second independent implementation, not more producer machinery.
   - `unbounded_correspondence` — `semantic_equality` /
     **not_established**. Bounded translation-validation never upgrades
     to unbounded semantic equality; a negative-control test pins that
     no edge in the report carries unbounded equality as established.
   - `host_abi_semantics` — `unsupported` / **not_established**.

2. **Explicit negative-space block.** `negative_space` states the
   evidence shape is bounded and names unbounded correspondence and host
   ABI semantics as not established, next to the existing
   `checks_not_performed` enumeration.

3. **Machine-readable `not_established` on inconclusive.** Previously
   the inconclusive path wrote text to stderr and exited 3; machine
   consumers had nothing parseable. With `--json` the report now emits
   `consistent: false`, `status: not_established` and per-edge
   `not_established` classifications before the exit. Absent harness
   inputs are explicit, never silent success.

## Negative controls (tests)

- `recheck_object_acceptance_rejects_verdict_flip_in_saved_descriptor` —
  producer overclaim (stronger outcome than recomputation) fails.
- `recheck_object_acceptance_rejects_truncated_checks_not_performed` —
  emptied negative space fails the equality binding.
- `recheck_object_acceptance_rejects_dropped_negative_space_entry` —
  a single dropped entry (`abi_runtime_semantics`) fails.
- `recheck_object_acceptance_rejects_tampered_object_bytes` — corrupted
  pinned object artifact fails, never silently passes.
- `recheck_object_acceptance_rejects_stale_build_id_binding` — wrong
  expected build id fails.
- `recheck_object_acceptance_rejects_fingerprint_digest_mismatch` —
  foreign evidence fingerprint rejected as unbound.
- `recheck_object_acceptance_fails_closed_on_malformed_descriptor` —
  malformed JSON and foreign schema versions fail closed.
- `recheck_object_acceptance_json_inconclusive_is_machine_readable_not_established`
  — broken reproducibility produces parseable `not_established`.
- `recheck_object_acceptance_json_reports_edge_classification_and_negative_space`
  — positive pin of the classification shape and the no-unbounded-upgrade
  invariant.

## Missing inputs and schema

No schema change was needed: the existing descriptor carries sufficient
inputs (evidence fingerprint binding, per-function outcomes,
checks_not_performed, z3 provenance) for consumer re-validation. The
report additions are consumer-output only; producer emission is
unchanged byte-for-byte (pinned by the equality-binding tests, which
compare fresh producer descriptors against saved ones).

## Honest limits

- The recomputation is same-toolchain. `verdict_independence` stays
  `not_established` until a second implementation exists; nothing here
  should be read as closing that gap.
- `record_freshness`, `producer_authenticity` (absent a full signature
  chain) and `historical_execution` remain in `checks_not_performed`.
- Finite machine-TV checks never upgrade to unbounded correspondence or
  host ABI semantics; the report says so in machine-readable form and a
  test pins the invariant.
