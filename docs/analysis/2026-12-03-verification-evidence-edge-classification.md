# Verification-evidence `edge_classification` emission: implementation note

Date: 2026-12-03
Issue: mumei#1662
Design contract: `docs/analysis/2026-12-03-producer-edge-metadata-contract.md`

## What landed

The verification-evidence descriptor — the canonical owner location per the design
contract — now carries an optional additive `edge_classification` object. Both
core emitters populate it: the source-evidence path (`assumed_correspondence` for the
model edge) and the native object-acceptance path (`translation_validation` for the
bounded object/IR correspondence, which is what machine-TV evidence honestly is).
The verdict edge is always `producer_declared`; subject/specification identity edges
are `content_identity`. Schema version is unchanged (`mumei.verification-evidence/v1`);
no other artifact family emits this metadata.

## Compatibility behavior, per the design contract

- **Absence is `not_established`.** Records without the field decode byte-identically
  to before; verdicts, digests, and configuration fingerprints are untouched (pinned
  by test).
- **Unknown vocabulary passes through structurally.** Core emits only the pinned
  class strings, but the schema validates structure, not class membership: a string
  outside the consumer-pinned taxonomy is structurally valid metadata and consumers
  fail closed on it. This is deliberate — the vocabulary's owner is the consumer
  taxonomy, and core must not mint a competing definition of what is known.
- **Malformed metadata fails closed.** Explicit null, wrong types, unknown inner
  fields, or a missing taxonomy reference are all rejected at decode time; malformed
  evidence is never partially creditworthy.
- **Taxonomy-version events degrade, never break.** When the consumer taxonomy
  version moves, consumers degrade to structural-only checking (the pre-metadata
  baseline) rather than failing previously passable evidence; the `taxonomy` field
  records what the producer emitted against (`mumei-demo.evidence-edges/v0`).
- **The metadata is `producer_declared` input only.** It can never establish or
  upgrade an edge; consumer cross-checking is a separate implementation step.

## What did not change

Proof verdict semantics, proof-certificate bytes, hash/digest semantics, the
schema version string, and every artifact family other than the
verification-evidence descriptor.
