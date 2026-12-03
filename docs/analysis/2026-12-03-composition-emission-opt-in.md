# Composition emission opt-in — build-identity event implementation

Date: 2026-12-03. Implementation record for mumei#1676, completing the
composition chain: #1670 (decode/validate), #1672/#1673 (consumer edge-local
semantics), #1674 (emission design assessment).

> **Superseded implementation record.** The emission surface described here
> was removed by #1678 because it was implemented before the go conditions in
> `2026-12-03-composition-emission-design.md` were satisfied. This document is
> retained as historical evidence of what #1677 did; it is not documentation
> of a currently available CLI surface.

## What this is

`mumei native-bundle build --emit-composition` — an explicit producer opt-in
that emits composition edge declarations into the bundle record. Default-off:
without the flag the record bytes are identical to pre-#1676 producers and
absence keeps its #1671 meaning (`not_established`).

## What is emitted and why exactly these edges

Exactly two edges, in assembly order, always `content_identity`:

- `object` ← `llvm_ir` — the object was compiled from the IR (part names use the files-map role serialization exactly, so consumers join edges to the `files` map mechanically — no translation table)
- `executable` ← `object` — the executable was linked from the object

These are the only relationships where the part bytes are retained in the
bundle itself, making the digest binding honestly re-checkable by a consumer.
The emission helper (`emitted_composition`) pins digests from the same
`files` map the record carries, so the declaration can never drift from what
the bundle pins independently. No `producer_declared` edge is ever emitted —
the emission design document ruled that assembly claims without checkable
bindings merely expand self-report surface. Multifile member-source edges are
deliberately not emitted: member bytes are not retained, so those edges would
structurally degrade to `not_established` at evaluation time — emitting them
would be worse than emitting nothing, exactly as #1674 assessed.

Marginal evidence honesty: the digest half of both edges is already pinned in
the `files` map, so these edges add relational structure, not new checkable
bytes. That was the core of the #1674 defer. This slice exists because the
emission *mechanism* is what needed to land behind an explicit opt-in —
consumers that want the relational structure can now pin it, and the honest
limits are documented rather than hidden.

## Build-identity migration semantics

`build_id = sha256(native-bundle.json)`. Emitting composition changes the
record bytes, therefore the build id, for identical sources — BY DESIGN.
This is not a backward-compatible metadata addition:

- a pinned build id is valid only together with the emission mode that
  produced it; consumers pinning build ids must record which mode they expect
- there is no schema version bump: the field was already additive-optional in
  decode since #1670, and absence semantics are unchanged
- old bundles are never rewritten; bundles built without the opt-in keep
  their ids forever
- composition-enabled bundles are distinguishable by the field's presence —
  no separate marker exists or is needed
- no reproduction-mode coupling: `recheck-artifact`/`recheck-llvm` compare
  pinned components and snapshots, never re-serialize the record, so the
  emission mode needs no propagation into any recheck path — verified by
  reading the recheck implementation, and the byte-stability tests pin the
  default path end-to-end

## What emission never means

Pinned by tests at both producer and consumer level:

- no semantic equivalence, runtime correctness, or whole-system adequacy
  claim — the emission vocabulary cannot express them
- `producer_declared` never upgrades to `content_identity` or stronger
  evidence (#1673 semantics unchanged)
- edge-local degradation: a tampered part degrades only its own edge
- consumers that do not implement composition evaluation continue to treat
  absence as `not_established`; presence of the field in a bundle they cannot
  evaluate establishes nothing either

## Tests

Producer (mumei-core unit): exact edges/assembly order, determinism,
no-producer-declared invariant, decode round-trip through the consumer
validation path, consumer evaluation establishing both edges with real bytes,
edge-local degradation on tampered bytes, no-semantic-claim vocabulary scan.

Integration (CLI end-to-end): opt-out byte stability across repeated builds,
opt-in deterministic emission, opt-in/opt-out build-id divergence pin (the
migration event), edges pinning the retained part bytes and matching the
files map, consumer decode+evaluate round-trip over a really-emitted bundle,
module and multifile bundle coverage including the member-source exclusion.
