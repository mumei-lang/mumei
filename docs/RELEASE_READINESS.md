# v0.7.5 release-readiness checklist

This is a draft for review on `develop`, not a release decision. The
[draft changelog](CHANGELOG.md#v075-release-draft) records the candidate scope;
[mumei#1713](https://github.com/mumei-lang/mumei/issues/1713) (§4)
tracks the first signed release. **Recommendation: no-go for tagging until
the release prerequisites below are complete and a maintainer explicitly
approves the release.** This draft does not change versions or create a tag.

## Required before tagging

- [ ] **Maintainer signing key (initial setup).** A maintainer selects and takes custody of
  the release SSH signing key. Commit the real public key in OpenSSH
  allowed-signers format to `.github/release-signing-keys` on `main`, and
  verify the intended signer against that file. Do not share or commit the
  private key. The tag gate reads the allowlist from `origin/main`, not from
  the tagged commit alone; missing or untrusted keys fail closed.
- [ ] **Release candidate preparation.** Confirm the candidate
  scope before finalizing the changelog, bumping release versions (workspace,
  versioned members, lockfile and version-pinned examples/fixtures), and
  synchronizing the candidate to `main` via reviewed PRs. The v0.7.4 version
  bump went to `develop` in [#1708](https://github.com/mumei-lang/mumei/pull/1708)
  before the `main` sync in [#1709](https://github.com/mumei-lang/mumei/pull/1709).
- [ ] **Release candidate validation.** Confirm the candidate commit is on
  `main`, reports version `0.7.5`, and passes the required CI checks. Run
  the release workflow in dry-run mode against the candidate to check the
  build matrix without uploading a GitHub Release. Dry-run does not
  exercise the tag signature or publication gates.
- [ ] **Final go/no-go and tag.** Record the maintainer's decision and the
  exact commit approved for release. Record an explicit `accept` (proceed
  with the item unresolved) or `defer` and a reason for each unresolved
  item on the decision sheet, and an overall `go` or `defer` with a reason.
  Only after an explicit go should the
  maintainer create and push the annotated SSH-signed `v0.7.5` tag for that
  commit. Follow the [release verification guide](RELEASE_VERIFICATION.md)
  to verify the published tag, archives, checksum manifest and attestations.

## Non-blocking deferrals

Completion of these items is not required to publish v0.7.5 or subsequent
version releases. They remain unresolved; this policy does not bypass the
maintainer's go/no-go, the signing workflow, or the decision sheet's
validation. In the current v0.7.5 sheet, recording T7 C2 as `accept` means
proceeding with it unresolved, not claiming it is complete; a sheet answer
of `defer` still prevents an overall `go`.

- **T7 C2:** The private cohort and independent human verdicts are deferred.
  Rehearsal data does not substitute for them.
- **Live Sigsum:** DNS registration and submission-token provisioning
  ([mumei-demo#468](https://github.com/mumei-lang/mumei-demo/issues/468))
  are deferred. Fixture evidence is not live witnessing.
- **Production acceptance:** Deferred and not established. A release
  go/no-go and a signed tag authorize publication, not production
  acceptance.
