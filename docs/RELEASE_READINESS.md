# v0.7.7 release-readiness checklist

This is a checklist for the release candidate, not a release decision. The
[changelog](CHANGELOG.md#v077-release) records the candidate scope.
**Recommendation: no-go for tagging until the release prerequisites below are
complete and a maintainer explicitly approves the release.** This checklist
does not create a tag.

## Required before tagging

- [ ] **Maintainer signing key.** Confirm that a maintainer retains custody
  of the release SSH signing key and that the intended signer matches
  `.github/release-signing-keys` on `main`. Do not share or commit the
  private key. The tag gate reads the allowlist from `origin/main`, not from
  the tagged commit alone; missing or untrusted keys fail closed.
- [ ] **Release candidate preparation.** Confirm the candidate scope before
  finalizing the changelog, bumping release versions (workspace, versioned
  members, lockfile and version-pinned examples/fixtures), and synchronizing
  the candidate to `main` via reviewed PRs. The v0.7.6 version bump went to
  `develop` in [#1813](https://github.com/mumei-lang/mumei/pull/1813) before
  the `main` sync in [#1814](https://github.com/mumei-lang/mumei/pull/1814).
- [ ] **Release candidate validation.** Confirm the candidate commit is on
  `main`, reports version `0.7.7`, and passes the required CI checks. Run
  the release workflow in dry-run mode against the candidate to check the
  build matrix without uploading a GitHub Release. Dry-run does not
  exercise the tag signature or publication gates.
- [ ] **Claim-graph TCB baseline.** Run
  `python3 scripts/measure_claim_graph_tcb.py --format text` and record the
  per-edge totals and active `max_active` count against the previous release
  in the release notes.
- [ ] **Final go/no-go and tag.** Record the maintainer's decision and the
  exact commit approved for release. Use a decision packet and sheet pinned
  to v0.7.7; do not reuse the v0.7.6 packet, whose fixed prerequisite
  inventory differs. Record an explicit `accept` (proceed with the item
  unresolved) or `defer` and a reason for each unresolved item on the
  decision sheet, and an overall `go` or `defer` with a reason. Only after
  an explicit go should the maintainer create and push the annotated
  SSH-signed `v0.7.7` tag for that commit. Follow the
  [release verification guide](RELEASE_VERIFICATION.md) to verify the
  published tag, archives, checksum manifest and attestations.

## Non-blocking deferrals

Completion of these items is not required to publish v0.7.7 or subsequent
version releases. They remain unresolved; this policy does not bypass the
maintainer's go/no-go, the signing workflow, or the decision sheet's
validation.

- **T7 C2 / W8-1:** The private cohort and independent human verdicts are
  deferred. Track A stage 1 remains open as independent human review in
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
