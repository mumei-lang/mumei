# Release Artifact Verification Guide (v0.7.5+)

This document defines how consumers independently verify official Mumei release
archives published from `mumei-lang/mumei` starting with the post-v0.7.4
(v0.7.5) release workflow (`.github/workflows/release.yml`, introduced in
[mumei#1717](https://github.com/mumei-lang/mumei/pull/1717)).

> **Historical boundary:** The `v0.7.4` tag and archives predated this workflow
> and were published without `SHA256SUMS.txt`, GitHub Artifact Attestations, or
> a cryptographically signed git tag. Verification below applies to releases cut
> from commits that include `mumei#1717`.

## 1. Verify Archive Integrity (`SHA256SUMS.txt`)

Download the target release archive (`.tar.gz` or `.zip`) and `SHA256SUMS.txt`
from the GitHub Release page, then verify the digest locally:

```bash
# Linux
sha256sum --check --ignore-missing SHA256SUMS.txt

# macOS
shasum -a 256 --check --ignore-missing SHA256SUMS.txt
```

Fail closed if `sha256sum` / `shasum` reports `FAILED` or exits non-zero.

## 2. Verify Build Provenance (GitHub Artifact Attestations)

Each release archive and `SHA256SUMS.txt` is attested during the GitHub Actions
release workflow via `actions/attest-build-provenance@v2` (OIDC `id-token: write`,
`attestations: write`).

Verify the downloaded archive and checksum manifest with the GitHub CLI (`gh`),
pinning the repository, release workflow, and exact release tag ref so that
artifacts from other workflows or older releases cannot be substituted:

```bash
gh attestation verify mumei-<version>-<target>.tar.gz \
  --repo mumei-lang/mumei \
  --signer-workflow mumei-lang/mumei/.github/workflows/release.yml \
  --source-ref refs/tags/v<version>

gh attestation verify SHA256SUMS.txt \
  --repo mumei-lang/mumei \
  --signer-workflow mumei-lang/mumei/.github/workflows/release.yml \
  --source-ref refs/tags/v<version>
```

For offline / air-gapped verification, download the attestation bundle on an
online host and pass `--bundle <path>` to `gh attestation verify`.

## 3. Verify Git Tag Signature (GPG / SSH)

The release workflow emits an advisory warning when a release tag is not an
annotated cryptographically signed tag (`BEGIN PGP SIGNATURE` / `BEGIN SSH SIGNATURE`).
Consumers requiring signed tags should verify the tag directly against trusted
maintainer keys:

```bash
git fetch --tags origin
git tag -v v<version>
```

## 4. Explicit Trust Boundary

| Mechanism | What it establishes | What it does NOT establish |
|---|---|---|
| `SHA256SUMS.txt` | Downloaded bytes match the checksum manifest published on the release. | Build provenance, maintainer key authenticity, or verification soundness. |
| GitHub Artifact Attestation | The file digest was produced by `.github/workflows/release.yml` in `mumei-lang/mumei` on GitHub Actions. | Source review completeness, local compiler soundness, or independent proof re-verification. |
| Signed Git Tag (`git tag -v`) | The tag object was signed by the holder of the corresponding GPG/SSH key. | Binary build reproducibility (paired with Artifact Attestation above). |

Independent proof re-verification (Z3 / Lean 4 certificates, Machine-TV, and
Evidence Chain consumer recheck) remains a separate layer from release
distribution authenticity.
