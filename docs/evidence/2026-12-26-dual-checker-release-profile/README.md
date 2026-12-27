# Dual-checker release profile measurement (#2125)

The [analysis](../../analysis/2026-12-26-dual-checker-release-profile.md) specifies
the cohorts, decision criteria, and limitations. `measurement.json` is the
runner's unedited output. The proof certificates and full Claim Books are
transient; the JSON records their relevant measurements, the gate fields, and
the SHA-256 of each generated bridge certificate and Claim Book, not their
full contents. Timing and generated artifact hashes can vary between runs.

## Reproduction

- Mumei compiler source: `c9b4549983a920408721c8a9b85fa151504b4aba`.
- Recorded runner: `scripts/measure_dual_checker_release_profile.py` at
  [`261e34440ccdb108a4256179aa65ebbf6a5a24dd`](https://github.com/mumei-lang/mumei/pull/3214/commits/261e34440ccdb108a4256179aa65ebbf6a5a24dd).
  Use those script bytes with the compiler source for a historical replay:
  their SHA-256 is in the measurement metadata. The current runner adds
  stricter file and bridge-state validation; the recorded JSON is unchanged.
- Mumei Lean bridge: `dfcc9ff338480ece27aadb6184dab5328ae05e55` with its
  pinned Lake packages already installed and built under `.lake/packages`.
- Tools: Mumei 0.7.7; Z3 4.14.1 (64 bit); Lean 4.15.0
  (`11651562caae`, release); Lake 5.0.0-1165156 (Lean 4.15.0).

From the Mumei root, with the pinned bridge checkout beside it:

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
export LD_LIBRARY_PATH=/opt/z3-4.14.1/lib
export RUST_TEST_THREADS=4
export PATH="$HOME/.elan/bin:$PATH"
CARGO_BUILD_JOBS=4 cargo build --release --locked
python3 scripts/measure_dual_checker_release_profile.py \
  --lean-repo ../mumei-lean \
  --output docs/evidence/2026-12-26-dual-checker-release-profile/measurement.json
```

The output path must not exist. To repeat in a checkout with the published
record present, substitute a new path (e.g. `"$HOME/issue-2125-measurement.json"`).
To verify the published bytes, rather than a new run's timings:

```sh
cd docs/evidence/2026-12-26-dual-checker-release-profile
sha256sum -c SHA256SUMS
```
