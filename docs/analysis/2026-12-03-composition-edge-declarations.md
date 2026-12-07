# Composition edge declarations in native bundle manifests (issue #1670)

Date: 2026-12-03. Implements Proposal C of
`docs/analysis/2026-12-03-evidence-chain-semantic-completeness-map.md`:
additive optional `composition` blocks on native bundle records.

## Why composition evidence is its own edge family

A native bundle is assembled: the executable is linked from object
bytes, the bundle is assembled from artifacts. Before this change a
consumer could not distinguish two very different claims:

- **digest-pinned part identity** — these exact bytes (sha256-pinned)
  are part of what the whole was assembled from; a consumer can check
  the binding independently. Class: `content_identity`.
- **assembly claims** — the producer asserts a composition relationship
  no consumer-side digest check re-derives. Class: `producer_declared`.

Without declared edges, consumers either assume composition (silent
trust) or know nothing at all.

## The shape

Each edge is `{whole, part, digest, edge_class}`: `whole` is assembled
from `part`, whose bytes are pinned by a required lowercase-hex digest —
required even on `producer_declared` edges, because it pins what the
claim is about.

Validation at decode, all fail-closed:

- missing or malformed digest rejects the edge
- cycles reject the block: a composition cycle can never be assembled
  bottom-up, so it is malformed evidence, not a deeper claim
- duplicate `(whole, part)` pairs reject: ambiguous about which binding
  a consumer should check
- wider-taxonomy classes (`assumed_correspondence`,
  `finite_observation`, `translation_validation`, `semantic_equality`)
  reject as reclassification/upgrade attempts: composition is bounded
  part identity, and admitting verification vocabulary here would let a
  producer dress a digest pin up as translation validation. Terminal
  absence classes (`not_established`, `unsupported`) as positive claims
  reject for the same reason: an edge that exists is a claim, and a
  claim cannot be absence
- completely unknown class strings pass through structurally — never
  trusted, never dropped — for consumer fail-closed handling
- unknown inner fields (including any verdict-adjacent key) reject via
  `deny_unknown_fields`
- explicit null is malformed, not absence

## What composition evidence does not establish

- No composition declaration upgrades proof verdicts, semantic
  correspondence, host ABI semantics, or witness evidence. There is no
  verdict field anywhere in the shape.
- A `content_identity` edge establishes only the digest binding — that
  these exact bytes are the pinned part. It says nothing about whether
  the composition is semantically correct.
- A `producer_declared` edge is a claim, never evidence; it stays
  producer-declared no matter how many times it is repeated.
- Absence means `not_established` and is byte-compatible with
  pre-composition records (`skip_serializing_if` pinned by test).

## Why no producer emits composition yet — the build-identity interaction

This is the load-bearing sequencing decision: the native bundle record
bytes ARE the build identity (`build_id = sha256(native-bundle.json)`).
Any emission of a composition block changes the record bytes and
therefore every build id — a hash-semantics event, not an additive
metadata event. Under the issue's constraint that optional metadata must
not change verdict/hash/schema semantics, emission cannot be folded
into this slice. Every constructor therefore sets `composition: None`;
the decode/validation machinery exists so consumers pin behavior before
any producer emits, and a future emission path must be an explicit
opt-in build-identity event with its own issue. This mirrors the
witness-binding sequencing in #1668/#1669.
