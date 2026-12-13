# v0.7.5 release-readiness checklist

This is a draft for review on `develop`, not a release decision. The
[draft changelog](CHANGELOG.md#v075-release-draft) records the candidate scope;
[mumei#1713](https://github.com/mumei-lang/mumei/issues/1713) (§4)
tracks the first signed release. **Recommendation: no-go for tagging until
the release prerequisites below are complete and a maintainer explicitly
approves the release.** This draft does not change versions or create a tag.

## Required before tagging

- [ ] **Maintainer signing key.** A maintainer selects and takes custody of
  the release SSH signing key. Commit the real public key in OpenSSH
  allowed-signers format to `.github/release-signing-keys` on `main`, and
  verify the intended signer against that file. Do not share or commit the
  private key. The tag gate reads the allowlist from `origin/main`, not from
  the tagged commit alone; missing or untrusted keys fail closed.
- [ ] **Approval to prepare the release candidate.** Confirm the candidate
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
  exact commit approved for release. Only after an explicit go should the
  maintainer create and push the annotated SSH-signed `v0.7.5` tag for that
  commit. Follow the [release verification guide](RELEASE_VERIFICATION.md)
  to verify the published tag, archives, checksum manifest and attestations.

## Separate deferred prerequisite: live Sigsum

- [ ] **DNS and submission token.** For
  [mumei-demo#468](https://github.com/mumei-lang/mumei-demo/issues/468), a domain
  owner must publish the rate-limit public key in the
  `_sigsum_v1.<domain>` TXT record, and the operator must provision the
  matching Sigsum submission token for the target log before enabling live
  submissions. Do not treat fixture evidence as live witnessing. This is
  deferred under [mumei#1713](https://github.com/mumei-lang/mumei/issues/1713);
  it is not a gate in the Mumei GitHub release workflow.
