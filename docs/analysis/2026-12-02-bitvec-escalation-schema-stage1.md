# BitVec escalation schema (Wave 5 step 3, stage 1): encoding representation design

Date: 2026-12-02. Implements stage 1 of the BitVec bridge-gap chain (scoping: bitvec-bridge-gap-scoping.md, 2026-12-01).

## Decision

Additive `encoding` field on `AtomCertificate` and `EscalationCandidate`: `"int"` (default) or `"bv64"`, plus `by_encoding` counts in `EscalationBundleSummary`.

## Why this shape

- The obligation's SMT encoding is part of its semantics: an atom verified under `BV(64)` proves wrapping fixed-width arithmetic, which the unbounded-`Int` encoding cannot express. Evidence produced under one encoding must never apply to the other — this is already enforced for Z3 caching via `bitvec_i64` proof-hash flags; the schema change extends the same disclosure to escalation consumers.
- The mumei surface syntax of `requires`/`ensures`/`body_expr` does not change under BV encoding — only operator interpretation changes (wrapping arithmetic, bitwise ops). One discriminator field therefore carries everything the bridge needs to lower the obligation to `BitVec 64` theorems in stage 2; no per-variable or per-operator annotation is required because the encoding is uniform within an atom.
- `#[serde(default)]` with absent-means-`int` keeps every existing certificate and bundle parseable and byte-compatible in meaning: the committed golden drift is exactly four additive lines (`"encoding": "int"` on the candidate, the `by_encoding` summary count).

## Provenance rules

- Generation marks `bv64` when `atom_requires_bitvector_semantics_in_module` holds (bitwise operators, `semantics: bitvec;` opt-in, transitive through callees and struct invariants).
- The `--bitvec-i64` run-wide flag overrides every atom to `bv64` post-generation in the verify path, because in that mode every obligation was actually encoded as `BV(64)`.

## Non-goals for stage 1

No bridge-side translation yet (stage 2), no lemma hash versioning change (stage 3). The Lean bridge currently cannot consume `bv64` candidates; this stage only makes the encoding visible so later stages and external consumers can route on it. Behavior of existing int-mode evidence is unchanged — no POLICY bump.
