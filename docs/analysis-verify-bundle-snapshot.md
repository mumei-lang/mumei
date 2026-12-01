# Analysis: snapshot threading in `native-bundle verify` (2026-11-29)

Read-only analysis of the mid-command substitution gap noted in the
verify-bundle implementation PR and the follow-up snapshot hardening.

## The gap

`recheck_llvm_loaded` exists because the artifact chain must compare against
one once-read snapshot: re-reading the record or component files between the
LLVM recheck and the artifact comparison would let a mid-command swap
substitute a self-consistent foreign IR/object/executable set. Before the
snapshot-threading follow-ups, the composed `verify_bundle` re-entered public
recheck functions per layer, so layers could attest different snapshots.
Bundle, source, LLVM, artifact and evidence checks now share the loaded
snapshot; the signature layer reuses the same evidence bytes when the
evidence record is its subject.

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

Snapshot threading and the explicit read/evaluate split were implemented in
follow-up changes. Standalone commands continue to use their existing
read-and-evaluate wrappers.

## Recommendation

Optional manifest digest pins now bind selected evidence, subject and trust
inputs to expected content. The schema-v1 verification result now has an
additive `inputs` object with observed digests of the bytes judged. It is
unsigned, so a holder can forge the verdict and digests together; only rerunning
verification or adding a signature closes that. The digests identify what was
read, not a directory that remained frozen.

## Status

`verify_bundle` now reads its bundle, source, evidence, signature subject and
configured trust inputs in one read phase, then evaluates from those captured
bytes. `source.mm` and multifile members are read once inside the bundle
snapshot load. The signature envelope, key registry, registry signature,
revocation list and revocation signature are each read once; registry and
revocation digests are computed from the same bytes that are parsed. A
distinct signature subject is read once and used only by the signature layer.
If the evidence read fails and the signature subject defaults to or names that
evidence path, the signature subject still independently retries the read,
preserving the existing hard-error behavior.

This is not an atomic directory snapshot: bundle, evidence and trust inputs
are read at different moments during the read phase. Evaluation performs no
further reads of those original inputs. Each layer's verdict binds the bytes
it was given, and the cross-layer bindings (evidence to the LLVM result and
signature to the evidence bytes) use shared bytes. Optional manifest SHA-256
pins close the read-timing gap for pinned inputs: each pin is checked against
the captured bytes before evaluation. Unpinned inputs retain the previous
non-atomic read-phase limit. The schema-v1 result descriptor now carries an
additive `inputs` object with observed digests of the bytes judged. The
descriptor is unsigned, so its verdict and digests can be forged together;
only rerunning verification or adding a signature closes that. Digests say
what was read, not that the directory stayed frozen.
