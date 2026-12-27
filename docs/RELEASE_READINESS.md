# v0.7.8 release-readiness checklist

This is a checklist for the release candidate, not a release decision.
The [v0.7.8 changelog](CHANGELOG.md#078) records the candidate scope.
**Recommendation: no-go for tagging until the prerequisites below are
complete and a maintainer explicitly approves the release.** This checklist
does not create a tag.

The [v0.7.7 release](https://github.com/mumei-lang/mumei/releases/tag/v0.7.7)
was tagged on 2026-12-23 UTC and published on GitHub on 2026-12-24 UTC.
Its scope is recorded in the [changelog](CHANGELOG.md#v077-release).

## Candidate scope

The candidate reports version `0.7.8` in [Cargo.toml](../Cargo.toml).
This metadata does not signify a published release.

- The first slices of [S1–S5](CROSS_PROJECT_ROADMAP.md#foundational-semantic-depth-program)
  are complete. The post-v0.7.7 work includes versioned core source semantics,
  canonical-contract binding and drift detection, and a read-only
  [refinement claim graph](REFINEMENT_CLAIM_GRAPH.md).
- Follow-up work adds bounded arithmetic and kernel-statement correspondence,
  atom- and object-bound runtime observations, and the
  [claim-graph TCB inventory](TCB_INVENTORY.md) with a schema-family budget.
  These are scoped evidence, not an end-to-end correctness or production claim.
- [#3089](https://github.com/mumei-lang/mumei/issues/3089) remains open.
  Review its higher-order verification findings when deciding the candidate
  scope; the S1–S5 milestone does not close it.

## Required before tagging

- [ ] **Maintainer signing key.** Confirm that a maintainer retains custody
  of the release SSH signing key and that the intended signer matches
  `.github/release-signing-keys` on `main`. Do not share or commit the
  private key. The tag gate reads the allowlist from `origin/main`, not from
  the tagged commit alone; missing or untrusted keys fail closed. The public
  allowlist is on `main`; it does not establish current key custody.
- [ ] **Release candidate preparation.** Review the candidate scope, changelog,
  root package and versioned workspace members, lockfile, and version-pinned
  examples/fixtures. Synchronize the candidate to `main` via reviewed PRs.
  For v0.7.7, the [version bump](https://github.com/mumei-lang/mumei/pull/2341) went to
  `develop` before the [initial `main` sync](https://github.com/mumei-lang/mumei/pull/2342).
- [ ] **Release candidate validation.** Confirm the candidate commit is on
  `main`, reports version `0.7.8`, and passes the required CI checks. Run
  the [release workflow](../.github/workflows/release.yml) in dry-run mode
  against the exact candidate commit. Require the build matrix and the
  packaged-artifact smoke job to pass. Dry-run does not exercise the tag
  signature or publication gates.
- [ ] **Claim-graph TCB baseline.** Run
  `python3 scripts/measure_claim_graph_tcb.py --format text` and
  `python3 scripts/measure_claim_graph_tcb.py --check-schema-budget` on the
  candidate. Record the per-edge totals, active schema count and `max_active`
  in the release notes (34 active against a ceiling of 34 at `develop` commit
  [`10a8a3dd`](https://github.com/mumei-lang/mumei/commit/10a8a3dd007bde4dd12bbe4ae8f5e39cb0bf9fda)).
  Use v0.7.8 as the first per-edge baseline; v0.7.7 did not ship the inventory.
- [ ] **Final go/no-go and tag.** Record the maintainer's decision and the
  exact commit approved for release. Prepare and validate a decision packet
  and sheet pinned to v0.7.8; the existing
  [decision tooling](https://github.com/mumei-lang/mumei-demo/blob/main/docs/analysis/2026-12-23-v077-release-decision-tooling.md)
  must first support the v0.7.8 profile. Do not reuse a historical packet.
  On the decision sheet, record `accept` or `defer` with a reason for each
  unresolved item, and an overall `go` or `defer` with a reason. Only after
  an explicit go should the maintainer create and push the annotated
  SSH-signed `v0.7.8` tag for that commit. Follow the
  [release verification guide](RELEASE_VERIFICATION.md) to verify the
  published tag, archives, checksum manifest and attestations.

## Non-blocking deferrals

Completion of these items is not required to publish v0.7.8. For any item
below, `accept` means proceeding while it remains unresolved, not claiming
completion. A reasoned `defer` does not by itself prevent an overall `go`.
The maintainer's go/no-go, signing workflow, and decision sheet validation
still apply.

- **T7 C2 / Track A:** The T7 C2 private cohort and human verdicts, Track A
  stage 1 independent review (W8-1), and stage 2 adjudication are deferred.
  Track A stage 1 remains open in
  [mumei-demo#938](https://github.com/mumei-lang/mumei-demo/issues/938).
  Rehearsal data does not substitute for human judgment.
- **Live Sigsum:** DNS registration and submission-token provisioning
  ([mumei-demo#468](https://github.com/mumei-lang/mumei-demo/issues/468))
  are deferred. Fixture evidence is not live witnessing.
- **Production acceptance:** Deferred and not established. A release
  go/no-go and a signed tag authorize publication, not production
  acceptance.
