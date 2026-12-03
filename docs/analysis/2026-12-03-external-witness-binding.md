# External witness binding in verification-evidence descriptors (issue #1668)

Date: 2026-12-03. Implements Proposal B of
`docs/analysis/2026-12-03-evidence-chain-semantic-completeness-map.md`:
an additive optional `external_witnesses` array on the
verification-evidence descriptor.

## What witness binding is for

Some evidence-relevant statements are produced outside the mumei
toolchain entirely — transparency-log inclusion proofs, timestamp
tokens, an independent party's reproduction statement. Before this
change the descriptor had no way to carry even the *binding* to such a
statement, so the only options were out-of-band references (unverifiable
by construction) or nothing. The witness-binding gap in the completeness
map is that a consumer cannot even check *which* external statement the
producer claims exists.

## What this change establishes

Each witness entry is deliberately narrow:

- `witness_type` — required, non-empty. A dependency-to-track vocabulary
  tag. Unknown types pass through structurally: never trusted, never
  silently dropped; consumers fail closed on types they do not pin.
- `statement_digest` — required, validated as 64 lowercase hex
  characters. Binds the witness statement bytes: a statement that does
  not hash to this value is not this witness.
- `provenance` / `produced_at` — optional descriptive metadata. Never
  an authenticity proof.

The compatibility behavior matches `edge_classification` and
`produced_at`: additive optional, no schema-version bump, absence means
`not_established` and is byte-identical in emission, explicit null is
malformed rather than absent, unknown inner fields fail closed at decode
through `deny_unknown_fields`, one malformed entry rejects the whole
record.

## What witness binding does not establish

This is the load-bearing honesty boundary:

- A witness is at most finite, self-contained evidence of the kind its
  own `witness_type` declares. Nothing in this shape interprets,
  validates, or verifies any witness type — there is no acquisition or
  verification protocol here (explicitly out of scope).
- A witness can never upgrade the proof verdict, semantic
  correspondence, host ABI semantics, or any producer-declared edge.
  There is no verdict or verdict-adjacent field anywhere in the shape,
  and `deny_unknown_fields` fails closed on smuggling attempts (pinned
  by tests for `verdict`, `verdict_upgrade`, `correspondence`,
  `semantic_equality`, `proof_status`, `establishes` keys).
- Witness metadata is inert with respect to everything evidentiary: a
  test pins that stripping `external_witnesses` leaves the evidence
  byte-identical in every other field.
- No producer emits witnesses yet — every constructor sets the field to
  `None`. The field exists so external tooling and future witness
  acquisition can bind statements without schema churn; consumers that
  ignore it are unaffected.

## Negative controls

- malformed entries (missing/empty type, missing digest) fail closed
- digest shape validated (length, lowercase hex)
- overclaim fields fail closed via `deny_unknown_fields`
- unknown types pass through structurally for consumer fail-closed
- explicit null is malformed, not absent
- one malformed entry rejects the whole array
- absence byte-identical; empty array distinct from absence but inert
- verdict/identity/schema fields provably unchanged by witness metadata
