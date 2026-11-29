# Analysis: snapshot threading in `native-bundle verify` (2026-11-29)

Read-only analysis of the mid-command substitution gap noted in the
verify-bundle implementation PR. No code changes.

## The gap

`recheck_llvm_loaded` exists because the artifact chain must compare against
one once-read snapshot: re-reading the record or component files between the
LLVM recheck and the artifact comparison would let a mid-command swap
substitute a self-consistent foreign IR/object/executable set. The composed
`verify_bundle` re-enters the public recheck functions per layer, so the
source, LLVM and artifact layers each load their own snapshot. An attacker
who can rewrite bundle files while the command runs could in principle make
layer N and layer N+1 attest different snapshots — each layer internally
consistent, the composition meaningless.

## How much it matters

- The threat model already assumes the consumer pins `expected_build_id`
  out-of-band; the swap window is the command's runtime (seconds), not the
  distribution channel.
- Every layer failing closed means the swap cannot manufacture an
  `accepted` verdict from nothing — it can only desynchronize layers, and
  desynchronization almost always produces a mismatch failure in at least
  one layer because the artifact layer's reproduction no longer matches the
  swapped LLVM snapshot.
- The residue is narrow: a swap timed between the LLVM layer read and the
  artifact layer read, replacing both record and components with another
  *internally consistent* set sharing the same build id. Since the build id
  is a SHA-256 of the record, a different consistent set cannot share it —
  the swap must reuse the *same* record bytes, which fixes the LLVM pins.
  What remains swappable without detection is limited to files not pinned
  by the record.

## Cost of closing it

Refactoring `verify_bundle` to load once via `recheck_llvm_loaded` and pass
the snapshot into the artifact comparison: the artifact recheck already
takes the loaded form internally, so the work is exposing a variant of
`recheck_artifact` that accepts a `LoadedBundle` instead of re-loading.
Estimated small (a day or less including tests), but it changes internal
signatures shared with the standalone commands, so it should be its own PR
with the existing object-acceptance tests as regression pins.

## Recommendation

Worth doing as a hardening slice, not urgent: the exploitable residue is
narrow (see above) and the composition already fails closed. Priority below
the registry/rotation operational work.

## Status

PR #1525 threaded the once-read bundle snapshot through the LLVM and artifact
layers. The source layer now uses that same snapshot, and the evidence layer
compares against its LLVM result. The signature layer reuses the evidence
bytes when its subject is the evidence record. During a composed run,
`source.mm` and multifile members are read once inside the snapshot load.

`load_signature_acceptance` reads each configured signature envelope, key
registry, registry signature, revocation list and revocation signature once.
Registry and revocation digests are computed from the same bytes that are
parsed. A distinct signature subject is read once and used only by the
signature layer. There is no remaining intra-command double read among these
bundle, evidence and trust inputs, with one exception: if reading the evidence
record fails and the signature subject is that record, the signature layer
reads the path again. The evidence layer has already failed in that case, so
the run cannot be accepted.

This is not an atomic directory snapshot: bundle, evidence and trust inputs
are read at different moments during the run. Each layer's verdict binds the
bytes it read, and the cross-layer bindings (evidence to the LLVM result and
signature to the evidence bytes) use shared bytes.
