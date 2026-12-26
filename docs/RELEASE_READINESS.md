# v0.7.8 release-readiness checklist

This is a checklist for preparing the next patch release, not a release
decision. The [v0.7.7 release](https://github.com/mumei-lang/mumei/releases/tag/v0.7.7)
was tagged on 2026-12-23 UTC and published on GitHub on 2026-12-24 UTC.
Its scope is recorded in the [changelog](CHANGELOG.md#v077-release).

## Current `develop` status

`develop` still reports version `0.7.7` in [Cargo.toml](../Cargo.toml);
the v0.7.8 candidate and changelog have not been finalized.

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
- [ ] **Release candidate preparation.** Confirm the candidate scope before
  finalizing the changelog, bumping release versions (workspace, versioned
  members, lockfile and version-pinned examples/fixtures), and synchronizing
  the candidate to `main` via reviewed PRs. The v0.7.7 version bump went to
  `develop` in [#2341](https://github.com/mumei-lang/mumei/pull/2341) before
  the initial `main` sync in [#2342](https://github.com/mumei-lang/mumei/pull/2342).
- [ ] **Release candidate validation.** Confirm the candidate commit is on
  `main`, reports version `0.7.8`, and passes the required CI checks. Run
  the [release workflow](../.github/workflows/release.yml) in dry-run mode
  against the candidate to check the build matrix without uploading a GitHub
  Release. Dry-run does not exercise the tag signature or publication gates.
- [ ] **Claim-graph TCB baseline.** Run
  `python3 scripts/measure_claim_graph_tcb.py --format text` and
  `python3 scripts/measure_claim_graph_tcb.py --check-schema-budget` on the
  candidate. Record the per-edge totals, active schema count and `max_active`
  in the release notes (34 active against a ceiling of 34 on `develop`).
  Use v0.7.8 as the first per-edge baseline; v0.7.7 did not ship the inventory.
- [ ] **Final go/no-go and tag.** Record the maintainer's decision and the
  exact commit approved for release. Prepare and validate a decision packet
  and sheet pinned to v0.7.8; the existing
  [decision tooling](https://github.com/mumei-lang/mumei-demo/blob/main/docs/analysis/2026-12-23-v077-release-decision-tooling.md)
  supports v0.7.7 and earlier profiles, not v0.7.8. Do not reuse a historical
  packet. Record an explicit `accept` (proceed with the item
  unresolved) or `defer` and a reason for each unresolved item on the
  decision sheet, and an overall `go` or `defer` with a reason. Only after
  an explicit go should the maintainer create and push the annotated
  SSH-signed `v0.7.8` tag for that commit. Follow the
  [release verification guide](RELEASE_VERIFICATION.md) to verify the
  published tag, archives, checksum manifest and attestations.

## Non-blocking deferrals

Completion of these items is not required to publish v0.7.8. They remain
unresolved; this policy does not bypass the maintainer's go/no-go, the signing
workflow, or the decision sheet's validation.

- **T7 C2 / Track A (including W8-1):** The private cohort, independent
  human review and adjudication are deferred. Track A stage 1 remains open in
  [mumei-demo#938](https://github.com/mumei-lang/mumei-demo/issues/938).
  Rehearsal data does not substitute for human judgment. Recording `accept`
  means proceeding with these unresolved, not claiming they are complete.
  Recording `defer` for this non-blocking item does not prevent an overall
  `go`, but the reason for deferral must still be recorded.
- **Live Sigsum:** DNS registration and submission-token provisioning
  ([mumei-demo#468](https://github.com/mumei-lang/mumei-demo/issues/468))
  are deferred. Fixture evidence is not live witnessing.
- **Production acceptance:** Deferred and not established. A release
  go/no-go and a signed tag authorize publication, not production
  acceptance.
