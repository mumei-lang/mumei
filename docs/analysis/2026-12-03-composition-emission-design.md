# Composition emission design assessment (issue #1674)

Date: 2026-12-03. Design assessment for whether and how native bundle
composition emission can be introduced honestly. Input constraints:
decode validation (#1671) and consumer evaluation semantics (#1673) are
already pinned; the record bytes ARE the build identity, so any emission
is a hash-semantics event. This document is the deliverable — no
emission code.

## Verdict up front

**Defer — conditional no-go for emission in the current artifact model.**
The detailed inventory below shows that every `content_identity` edge
the current families could honestly emit is already established
byte-for-byte by existing machinery (the `files` map digest pins and
the object-link-correspondence recheck), so emission would add
relational *labels* but zero new checkable evidence. Meanwhile the
relationships where composition edges would carry genuinely new
evidence — multifile member-to-merged-source composition — cannot be
`content_identity` because member bytes are not retained, and emitting
them as `producer_declared` is explicitly forbidden (self-report surface
expansion without evidence). The exact missing pieces are named at the
end.

## Inventory: what bytes are actually retained

Every bundle directory contains exactly four artifacts plus the record:
`program.ll`, `program.o`, `proof-cert.json`, `program`. The record's
`files` map digest-pins all four. Multifile records additionally carry
member source digests in `sources` — **digests only; member bytes are
not retained anywhere in the bundle**. Runtime C source (when linked)
is pinned by `runtime_source_sha256` — again digest only, bytes not
retained.

## Per-relationship assessment

### executable ← object (all three families)

- Part bytes retained: yes (`program.o`).
- Digest re-check: trivially possible — but already redundant: the
  `files` map pins the object digest, so the edge's digest-binding half
  establishes nothing new.
- Incorporation (the object is actually *in* the executable): already
  independently re-checkable today through the object-link-correspondence
  machine-TV recheck (`recheck-object-acceptance` rebuilds and compares
  linked function bytes). A composition edge would be a shallower
  restatement of evidence that already exists in stronger form.
- Verdict: honest as `content_identity` but **zero marginal evidence**.

### object ← LLVM IR (all three families)

- Part bytes retained: yes (`program.ll`).
- The assembly relationship is compilation — consumer re-checking is
  toolchain reproduction, which already exists as `recheck-artifact`.
  The digest-binding half is again already in the `files` map.
- Verdict: honest as `content_identity` at the digest level, **zero
  marginal evidence**; the compilation relationship itself is
  reproduction evidence, not composition evidence, and must not be
  relabeled.

### bundle ← certificate / bundle ← members (packaging)

- The `files` map already IS the packaging binding: every member digest
  pinned. Composition edges here would restate the map with different
  syntax.
- Verdict: redundant by construction. No.

### multifile merged source ← member files

- This is the one relationship with genuinely new evidence value: the
  merge is a real composition a consumer can re-derive (the recheck
  already re-derives merged text from member bytes when available).
- Part bytes retained: **no** — only digests in `sources`. Member bytes
  live outside the bundle. Without bytes, a `content_identity` edge
  degrades to `not_established` at evaluation time (#1673 semantics) —
  emitting edges that structurally cannot establish is worse than
  emitting nothing.
- Verdict: valuable but **blocked on byte retention**, which is its own
  size/bounded-artifact-model decision (retaining member texts grows
  bundles unboundedly for large sources — needs a size policy, not a
  composition decision).

### executable ← embedded runtime object

- Runtime bytes not retained (digest only in `runtime_source_sha256`).
- Verdict: same retention blocker, lower value than member sources. No.

### producer_declared-only edges

- Explicitly forbidden by the issue: emitting assembly claims without
  checkable bindings merely expands self-report surface. None proposed.

## Interaction with build identity — the emission mechanism (if ever go)

If a future evidence need overrides this defer, the mechanism must be:

1. **explicit opt-in CLI/config surface** (e.g. `--emit-composition`),
   never default — default build ids must remain byte-identical, and
   absence semantics from #1671 must not weaken.
2. **labeled as a build-identity event** in release notes and docs:
   opting in produces different build ids for identical sources, so
   consumers pinning build ids need migration guidance — a pinned id is
   valid only together with the emission mode that produced it.
3. **no schema version bump**: the field is already additive-optional in
   decode; emission does not change schema semantics.
4. composition-enabled bundles are distinguishable by the presence of
   the field itself — no separate marker needed, and absence keeps its
   current meaning (`not_established`).

## Negative controls / test strategy (prerequisite, already landed)

The consumer-side controls exist from #1671/#1673: cycle/digest/
duplicate/reclassification fail-closed at decode; edge-local degradation;
producer-declared non-upgrade; unknown-class passthrough. Any future
emission PR additionally needs: emission reproducibility (same input →
same edges), opt-in-only build-id divergence pin, default-mode byte
identity pin, and a consumer evaluation round-trip over really-emitted
bundles.

## Go/no-go and the exact missing pieces

**Defer.** Emission becomes a defensible go when BOTH hold:

1. a consumer use case exists for relational structure beyond what the
   `files` map already pins — currently none is documented; the one
   valuable relationship (multifile member merge) is blocked on (2);
2. the byte-retention question for multifile member sources is decided
   on its own merits (bundle size policy under the bounded artifact
   model) — without retention, the high-value edges cannot be
   `content_identity` and must not be emitted as `producer_declared`.

Until then the honest state is: decode validation and consumer semantics
are pinned and waiting; emission would add labels, not evidence.

## Correction: #1677 was premature

#1676/#1677 implemented opt-in emission of the two zero-marginal-evidence
edges before the go conditions above existed. That execution contradicted
this design decision even though the implementation was explicit opt-in and
documented its zero marginal value. The emission surface is therefore
removed in #1678 while decode validation and consumer evaluation semantics
are preserved. This correction does not rewrite the history of #1677 and
does not decide multifile member-source byte retention; emission remains
deferred until both go conditions are honestly satisfied.

## Non-goals restated

No default hash/build-id change, no schema bump, no verdict/proof/
semantic-correspondence upgrade, no producer-declared-only emission, no
acceptance gate, no weakening of #1673 consumer semantics.
