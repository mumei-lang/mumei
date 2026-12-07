# Verification cache and the verifier logic version (issue #1544)

Date: 2026-12-02. Investigation and hardening for the finding that stale
verification successes can survive verifier soundness fixes.

## Investigation outcome

Both cache layers already key on `VERIFIER_POLICY_VERSION`:

- the atom proof store (`compute_proof_hash`, `mumei-core/src/resolver/cache.rs`)
  hashes `|policy:{VERIFIER_POLICY_VERSION}` as the first preimage element;
- the SMT query cache (`mumei-core/src/verification/query_cache.rs`) mixes the
  policy version, the linked Z3 version and the canonical smt2 text.

Consequently, **whenever the policy version is bumped, every cache layer is
correctly invalidated**. The residual gap behind issue #1544 is that bumping
is a human process: the cache-policy-guard workflow enforces a bump — or an
explicit `cache-impact: none` waiver — only for PRs touching
`mumei-core/src/verification/**`. A soundness fix landing under a blanket
waiver (or by waiver misuse) leaves stale successes replayable.

Design options weighed:

- *Binary build hash in the key*: automatic, but every debug recompile would
  destroy all cache utility in development, and build hashes are not stable
  across reproducible-release boundaries. Rejected.
- *Verifier-logic fingerprinting*: no faithful automatic fingerprint of
  "what the verifier accepts" exists short of the source itself. Rejected.
- *Chosen: strengthen the human boundary* — make the waiver decision explicit
  where it matters, pin the invalidation mechanism with an E2E test, and
  document the trust boundary.

## What this change ships

1. **Guard strengthening** (`.github/workflows/cache-policy-guard.yml`):
   verdict-deciding files (executor, spec_validation, contract_view, raising,
   fragment, loop_detector, invariant_inference, spurious_detection, mutation,
   module_env, query_cache — the modules whose logic decides acceptance, as
   opposed to reporting/profiling surfaces) no longer accept a bare
   `cache-impact: none` waiver. The waiver must be reasoned:
   `cache-impact: none — <reason>`, so staleness-risk acceptance is explicit
   in the reviewable record.
2. **E2E pin** (`policy_version_bump_invalidates_proof_hash` in
   `mumei-core/src/resolver/cache.rs`): distinct policy versions must produce
   distinct proof hashes for the same atom, and the production constructors
   must agree with the explicit seam at the current version. A new
   `compute_proof_hash_with_policy` seam (production callers still use the
   constant-injecting wrappers) makes the mechanism testable.
3. **This document** — the trust-boundary statement below.

## Trust boundary (normative)

`VERIFIER_POLICY_VERSION` **is** the verifier logic version for cache
invalidation purposes. The boundary works iff every change that can alter
any verdict either bumps the constant (with a reason comment) or carries an
explicit, reviewable waiver justification. Contributors must treat the
constant as part of the verification semantics: a soundness or semantics
fix that does not bump it is an incomplete fix.
