# Consumer evaluation semantics for composition declarations (issue #1672)

Date: 2026-12-03. Follow-up to #1670/#1671: decode-time validation for
composition declarations landed without emission (emission is a
build-identity event). This slice pins consumer evaluation semantics
*before* any emission exists, so the first producer emission cannot
define consumer behavior after the fact.

## The one question evaluation answers

Per edge: can the consumer independently re-check this digest binding
right now? Nothing else. The evaluation is not an acceptance gate and
carries no verdict/proof/correspondence/ABI semantics — a test pins the
detail vocabulary so a future edit cannot silently claim more.

## Edge-local verdicts

- `content_identity` — `Established` only when the referenced part bytes
  are available under the consumer's bounded artifact model AND hash to
  the pinned digest. This is a digest re-check the consumer performs
  itself, not trust in the declaration.
- missing bytes, digest mismatch, unavailable or oversized artifact,
  unsupported part role — all degrade the edge to `NotEstablished`.
  Notably a digest mismatch is not evidence of anything either way: the
  claim simply fails to establish. The distinction between these causes
  is the caller's trust decision and deliberately invisible inside the
  evaluator, because every one degrades identically.
- `producer_declared` — never upgraded, even when the bytes happen to
  be available and hash correctly: the producer did not declare a
  checkable binding, and the consumer does not reclassify upward. Pinned
  by a dedicated test.
- unknown classes — pass through as never-established, preserving
  fail-closed forward compatibility; the declared class is echoed in the
  evaluation so consumers can see what was claimed.

## Isolation

Degradation is edge-local by construction: the evaluation iterates edges
independently and one edge's failure cannot invalidate unrelated
evidence. Pinned by a test mixing a mismatching edge, an establishing
edge, and a producer-declared edge in one block.

## What did not change

Decode-time validation is untouched: cycles, malformed digests,
duplicate edges, inadmissible reclassification classes, terminal absence
classes as positive claims, unknown inner fields, and explicit null all
remain malformed evidence failing closed at decode. No producer emission
(no build-identity event), no schema version bump, no acceptance-gate
semantics. The evaluation is a library layer over synthetic/fixture
inputs — real emission still requires its own opt-in issue as documented
in `docs/analysis/2026-12-03-composition-edge-declarations.md`.
