# R-b: unifying the release Z3 with the CI-tested Z3 — cost analysis

Status: analysis only (no workflow or Cargo change). Follows
[`2026-11-30-z3-version-pin-analysis.md`](2026-11-30-z3-version-pin-analysis.md) and
[`2026-11-30-z3-version-matrix-measurement.md`](2026-11-30-z3-version-matrix-measurement.md).

## Why this is a v0.7.2 blocker

The tested Z3 set is **4.14.x**: the only version that CI runs, and the only one measured
to accept the hard machine-TV case (TS02-D05 fixed: `accepted` on 4.14.1,
`inconclusive` on 4.8.12 / 4.12.1). Once R-a part 3 is in place, machine-TV / R1 fails
closed (`inconclusive`) on every untested Z3. So any release binary that does not link
4.14.x cannot produce a machine-TV `accepted` verdict, by design.

Current release channels (from `.github/workflows/release.yml`):

| Target | How Z3 gets in | Z3 version | Tested? |
| --- | --- | --- | --- |
| x86_64 / aarch64 linux-gnu | `--features static-link-z3`, built with cmake from z3-sys 0.8.1's vendored source | 4.12.1 (`z3/CMakeLists.txt`: `project(Z3 VERSION 4.12.1.0)`) | no |
| x86_64 linux-musl | same, inside Alpine | 4.12.1 | no |
| x86/arm macOS | `brew install z3`, dynamic | whatever Homebrew ships (5.4.1 today) | no |
| x86_64 windows-msvc | official `z3-5.1.0-x64-win.zip`, `libz3.dll` bundled | 5.1.0 | no |

The `std/certs` that are generated during release are also produced by these binaries.
The Linux gnu step additionally runs `apt-get install z3` (4.8.12 on noble) for the CLI
preflight, but the binary itself links the static 4.12.1.

## Options

### A. Keep `z3 0.12` / `z3-sys 0.8.1`; link the official 4.14.1 release libraries (recommended)

Official `z3-4.14.1` assets exist for every non-musl target:
`x64-glibc-2.35`, `arm64-glibc-2.34`, `x64-osx-13.7.4`, `arm64-osx-13.7.4`, `x64-win`.
The x64-glibc archive contains `libz3.a`, `libz3.so` and the `z3` CLI.

- Without `static-link-z3`, z3-sys 0.8.1 builds against `Z3_SYS_Z3_HEADER` and links
  `#[link(name = "z3")]`. If the link search path holds only `libz3.a`, the result is a
  static link. CI already sets these variables for Windows and macOS.
- Steps:
  - download the pinned archive and check its SHA-256 (the same pattern as `.github/actions/setup-z3`);
  - set `Z3_SYS_Z3_HEADER` and the link search path;
  - drop `--features static-link-z3` on gnu;
  - change Windows from 5.1.0 to 4.14.1;
  - on macOS, replace `brew install z3` with the pinned osx archive, and either link `libz3.a` statically or ship `libz3.dylib` with an `@rpath`.
- Bindings: z3-sys 0.8.1 generates its rustified enums from the header at build time, so
  using the 4.14.1 header keeps header and runtime in step. CI already runs z3-sys 0.8.1
  against a 4.14.1 runtime (the setup action), so this ABI pairing is already exercised by the full test suite.
- Side effects:
  - the gnu binary's glibc floor becomes ≥ 2.35 (x64) / 2.34 (arm64). Ubuntu 22.04+ and Debian 12+ satisfy it; Ubuntu 20.04 does not;
  - the extra system libraries a static link of the official `libz3.a` needs (`libstdc++`, pthread, possibly OpenMP) have not been checked yet. The first dry-run build has to confirm them.
- **musl has no official archive.** Build 4.14.1 from the pinned source tarball inside the
  existing Alpine step (`cmake -DZ3_BUILD_LIBZ3_SHARED=OFF`) and point z3-sys at it the
  same way. That is about as costly as today's vendored build, which also compiles Z3 from source.
- Cost: roughly one workflow PR (`release.yml` + a reusable "fetch pinned Z3" step), plus
  a dry-run release on a tag branch. Rust code is unchanged, so the policy is unchanged.
- Verification:
  - a new release-smoke step asserts that `mumei verify --json` reports `"z3_version": "4.14.1.0"` on every target (the field exists since #1606);
  - re-run std + TS02-D05 on the produced Linux artifact.

### B. Patch `z3-sys 0.8.1` (vendored submodule → z3-4.14.1) via `[patch.crates-io]`

Keeps `static-link-z3` as the single mechanism for all Unix targets, and the source build
is identical everywhere, musl included. The cost is that we maintain a fork of z3-sys
(the existing cmake-policy workaround in `release.yml` hints that the vendored
CMakeLists needs care), and every Unix release build compiles Z3 from source (the build time per target has not been measured). This is only worth it if a single static mechanism is a hard requirement.

### C. Upgrade to `z3 0.25` / `z3-sys 0.14` (`bundled` or `gh-release`)

- **It does not give 4.14.1.** `bundled` uses `z3-src 504.x`, which is Z3 **5.4.1**, and
  `gh-release` downloads 5.4.1 as well. The tested set would have to move to 5.4.x, which
  means re-measuring std, the machine-TV corpus and CI against 5.4.1 first.
- It is a large API migration. The crate moved to a thread-local `Context` without the
  `'ctx` lifetime, and `'ctx` appears 1,091 times across 23 files in this workspace.
- Not suitable for v0.7.2. It belongs in a separate solver-upgrade track.

### D. Document only

This does not change which Z3 the binaries contain. With R-a part 3, Linux, macOS and
Windows release users would simply never see machine-TV `accepted`. Not sufficient.

## Recommendation

Option A for v0.7.2:

- pin 4.14.1 on every target (official archives, plus a pinned source build for musl);
- add a release-smoke assertion on `z3_version`;
- also change the apt-based workflows (mumei-demo `demo` / `audit-evidence-pack`, the
  mumei-agent source builds) to the pinned setup, so that every lane runs the tested version.

Option C is a separate post-0.7.2 decision. It changes the tested set and needs its own measurement.

## Machine-TV corpus impact on the current release Z3 (4.12.1)

Full mumei-demo machine-TV corpus (71 paired cases):

- One run per version, using the same dynamic debug binary at `a6ba6d25` (policy 62),
  switched with `LD_LIBRARY_PATH`.
- Each run used a fresh `HOME`, `--jobs 1` and `--timeout 120`, via
  `scripts/run_machine_tv_bench.py` (all cases).
- The `toolchain.observation.z3.version` field of each report confirms the linked version.
- Other builds and tests were running on the same 2-core VM during the 4.12.1 run. No
  stage hit the 120 s timeout. Each version was run only once here; same-version
  stability was shown earlier for TS02-D05 (3/3).

| Z3 | buggy: `source_refuted` | fixed: `accepted` | fixed: `source_recheck_refuted` | fixed: `inconclusive` | corpus wall |
| --- | ---: | ---: | ---: | ---: | ---: |
| 4.12.1 | 71 / 71 | 51 | 11 | 9 | 1,295 s |
| 4.14.1 | 71 / 71 | **59** | 11 | 1 | 256 s |

- **8 cases change**, all in the same direction: fixed native `accepted` on 4.14.1
  becomes `inconclusive` on 4.12.1. The 4.12.1 reason is `machine-TV recheck did not
  establish an out-of-profile function`.
  - The cases: GO01-D05, GO02-D02, PY01-D03, PY02-D02, RS01-D04, RS03-D02, RS03-D03 and TS02-D05.
- No case changes in the other direction, and there is no buggy acceptance on either
  version. The difference is completeness only, not soundness.
- So even without the R-a part 3 gate, the current Linux release Z3 loses 8 of the 59
  accepted cases (14 %). With the gate, it loses all 59, by design, until the release
  links 4.14.x.

Report SHA-256 (local artifacts, not committed):
- 4.12.1: `a044ad6dc9ca682daa8057644bb2485aabce61e706d9b012ab3f975fb3987e96`
- 4.14.1: `515898b69b5758dff0e94916351f8bb2a74c7d33bae07e039b92f7c686c8ca04`
