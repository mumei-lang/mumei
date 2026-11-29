# Cache invalidation structural analysis (issue #1544)

Date: 2026-11-30. Context: Devin Review BUG findings on #1543/#1547 observed
that soundness fixes can be bypassed by stale cached verification successes.

## Mechanism inventory (what the keys already contain)

Two cache layers exist, and **both are already keyed correctly**:

1. **Verification cache** (`.mumei/cache/verification_cache.json`, per-atom):
   skip decisions compare `compute_proof_hash` equality
   (`src/commands/verify.rs`), and `compute_proof_hash` mixes in
   `|policy:{VERIFIER_POLICY_VERSION}` (`resolver/cache.rs`), plus the atom's
   requires/ensures/covers/clause-modes/decreases/body, transitive callee
   signatures, and type predicates.
2. **Proof store** (`~/.mumei/proof-store`, content-addressed): keys are
   `sha256("mumei-proof-store/v1|" + proof_hash + "|z3:" + z3_version +
   "|mumei:" + crate_version)` — again including the policy version through
   the proof hash.

**Conclusion: the architecture is structurally correct.** The failure in
issue #1544 is operational: the recursion soundness PRs (#1543, #1545, #1547)
changed verification verdicts without bumping `VERIFIER_POLICY_VERSION`, so
poisoned successes keyed under version 44 remain valid keys after the fix.

## Design decision: bump discipline + enforcement, not key redesign

Options considered:

| Option | Verdict |
|---|---|
| Semantics-version field in cache key | Already present — this is what `VERIFIER_POLICY_VERSION` is |
| Hash verifier source into the key | Rejected: any formatting/refactor change invalidates every cache, destroying incrementality; false positives dominate |
| Manual bump + CI enforcement | **Adopted**: keeps the human judgment of "does this change verdicts", adds a mechanical gate so it cannot be silently forgotten |

## Implemented fix

1. **Immediate remediation**: bump `VERIFIER_POLICY_VERSION` 44 → 45 covering
   the recursion soundness changes. Every cache entry written under ≤44 —
   including circular-recursion "successes" — invalidates on next verify.
2. **CI guardrail** (`.github/workflows/cache-policy-guard.yml`): a PR that
   changes `mumei-core/src/verification/**` must either change the
   `VERIFIER_POLICY_VERSION` line or carry `cache-impact: none` in the PR
   body. The waiver preserves a path for provably verdict-neutral changes
   (comments, refactors) while forcing an explicit, auditable decision.
3. **Maintainer rule** documented at the constant itself.
4. **Pin evidence**: the exact-hash canary tests
   (`effect_free_proof_hash_matches_policy_version_*` and the transitive
   effect pin) changed value under the bump, proving the version reaches the
   key. The canary design means future bumps force conscious test updates —
   an additional reminder surface.

## Residual limitations (honest list)

- The guardrail triggers only on `mumei-core/src/verification/**`. Verdict-
  altering changes outside that tree (e.g. parser changes affecting clause
  semantics) rely on reviewer discipline. Widening the path filter is a
  future option once the guardrail proves low-noise.
- The workflow is new: it activates on PRs opened after this one merges
  (pull_request workflows must exist on the base branch).
- `cache-impact: none` is honor-system — intentional, since the alternative
  (no waiver) trains contributors to bump gratuitously, which is harmless
  for soundness but destroys cache incrementality.
- Cache entries written between the #1543 merge and this bump remain
  poisoned in existing working directories until the first post-bump verify;
  the bump resolves exactly this on first run.

## Incidental finding: proof hashes are cwd-sensitive

While regenerating goldens we observed that the same self-contained fixture
produces different proof hashes depending on the verifier's working
directory (repo-root cwd vs an empty temp cwd) — almost certainly because
std/prelude auto-injection resolves against the invocation directory and the
transitive-dependency signature feedstock differs. Directionally this is a
false-miss (spurious re-verification across directories), not a false-hit,
so it does not weaken soundness; but it is a cache-efficiency and
reproducibility smell worth a follow-up issue. The golden regeneration in
this PR therefore replicates each test's exact invocation cwd.

Issue #1552 confirmed the cause: `std/prelude` is module-wide hash input, but
a development binary has no adjacent `std/`, so `resolve_path` previously
found the prelude only when the invocation cwd contained `std/`. The resolver
now adds a final `std/`-only fallback to the compile-time workspace `std/`
after `MUMEI_STD_PATH`, preserving existing precedence while making prelude
loading and proof hashes cwd-independent. Policy 51 forces cached verdicts and
hashes from invocations that previously omitted the prelude to be re-derived.
