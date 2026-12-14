# Machine-TV caller-memory store lift: opt-in go/no-go

**Go for the single writable loan only with `--caller-memory-store-lift`, as
conditional static acceptance. No-go for default store lift.** This closes
the opt-in measurement step for [#1713](https://github.com/mumei-lang/mumei/issues/1713).
Defaultization is a separate human decision. This report changes no policy,
default, approval boundary, version, or tag. Verifier policy 68 remains in
force; `auto_provisional` is not `human_approved`. PY02-D05 is out of scope on
a separate track and unchanged.

## Same-slice rerun

- Built clean `develop` at `956c8672fb16c589299de5dda72c56c9b7afeb79` (the
  squash of [#1759](https://github.com/mumei-lang/mumei/pull/1759)) with
  `cargo build --bin mumei`. Copied the binary byte-for-byte into a clean
  detached worktree of that revision and checked its digest before collection
  and after the retained rechecks.
- Used the same [Stage 3 slice](2026-12-13-machine-tv-stage3-head-coverage.md)
  and procedure as [#1750](2026-12-13-machine-tv-stage4-re-decision.md) and
  [#1754](2026-12-13-machine-tv-stage4-re-decision-2.md): mumei-demo
  `68dcb08be1ee356140aa29cfc9f5ab4f21979762`, 71 case pairs, eight workers,
  300 seconds per command, no model calls. Disassembly used
  `llvm-objdump-17 -d --x86-asm-syntax=att`.
- Used `LD_LIBRARY_PATH=/opt/z3-4.14.1/lib`. `z3 --version` printed
  `Z3 version 4.14.1 - 64 bit`; the measured executable reported linked
  Z3 4.14.1.0 and LLVM 17.0.6.

| Default admission outcome | Fixed | Buggy |
| --- | ---: | ---: |
| Accepted | 58 | 0 |
| Source refuted | 0 | 69 |
| Source recheck refuted | 10 | 0 |
| Outside source profile | 2 | 2 |
| Inconclusive | 1 | 0 |

The default totals match the earlier runs: **58/71 fixed** and **0/71
buggy** accepted. The buggy profile exclusions are not machine rejections.
GO02-D01 is still inconclusive on the fixed side.

| Independent semantics mode | Successful rechecks | Functions checked | Checked instructions | Mismatches | Unchecked |
| --- | ---: | ---: | ---: | ---: | ---: |
| Advisory | 58/58 | 183 | 1,173 | 0 | 0 |
| Required | 58/58 | 183 | 1,173 | 0 | 0 |

Both modes recheck exactly the default-accepted fixed cohort, not the
store-lift fixture below. All 69 retained fixed object bytes match the
earlier runs. Runtime ABI semantics are still excluded in every
cohort descriptor. PY02-D04 still does not establish input-memory base
alignment or frame separation; its one checked load is direct
base-plus-displacement, not a natural scale-1/2/4 indexed binding.

## Separate store-lift lane

On [the single writable loan fixture](../../tests/fixtures/native_single_writable_loan.mm),
the following invocations used `--caller-memory-store-lift`; the consumer
commands all used the measured SHA-256 of `native-bundle.json` as
`--expected-build-id`. This is a local pin, not independent producer
authentication. The programs were not executed.

| Command | Opt-in (exit 0) | Flag absent (exit 1) |
| --- | --- | --- |
| `build` | Produced a bundle | `unsupported or invalid module source` |
| `check` | Pinned identity consistent | `unsupported schema, scope or settings` |
| `recheck-artifact` | Reproduced and inspected the pinned artifacts | `unsupported schema, scope or settings` |
| `accept-object --json` | `accepted: true` | `unsupported schema, scope or settings` |
| `recheck-object-acceptance --json` | `consistent: true`, fresh descriptor equals saved descriptor | `malformed native object acceptance descriptor` |

The flag-absent consumer commands received the opt-in bundle (and, for
replay, opt-in descriptor); default build did not produce a bundle.
The profile is `caller-memory-store-lift/v1`, the acceptance policy is
`single-writable-loan-static-acceptance/v1`, and the build ID is
`8d0498d2c0380e9e3178b373cc0755e9509b8728ca988c526ccaa29a2abf5053`.
Acceptance binds a 16-byte, 8-byte-aligned loan at offset −32 from the
inspected wrapper's entry `%rsp` and one ordered 8-byte callee write at
that offset. The evidence fingerprint is
`b2ecc9ba85d036137ccd3320502a3750523ed054cd367fe7a87f42e4cd9241e4`.

### Default and violation controls

The four- and five-leaf default sret controls built and accepted on the
measured revision. Each newly built bundle was passed to both the
pre-#1759 (`d86840e7`) and measured acceptance binaries: their descriptor
stdout was byte-identical, including the evidence fingerprint. Default
replay of each baseline descriptor succeeded; opt-in replay rejected both.

| Default control | Descriptor SHA-256 |
| --- | --- |
| Four leaves | `2b21616c1d2d2ed58e214709f8c65ad8732d34bda09d61086cc8a39ec44f0304` |
| Five leaves | `91a0df97c3dd6b6de848b1c07de8bbb9bab249aac6058c53f5871001fbd5e132` |

Three opt-in source mutations failed at build with exit 1: an index equal
to the loan length (`loan access outside proven bounds`), an external
target (`loan call target must be the unique internal callee`), and an alias
binding (`loan main requires one local array and one terminal call`).
These are source-profile controls, not inspector failures. The
[`single_writable_loan_acceptance_rejects_contract_violations` test](../../src/commands/native_bundle.rs)
checks byte mutations inside link correspondence (out-of-range and
misaligned accesses, invalid frame and restoration, and unknown branch
flags). It also checks that coherently re-pinned variants are rejected by
acceptance at fresh reproduction. These are not runtime captures.

`cargo test --bin mumei single_writable_loan` passed both focused checks.
The separate `cargo test -p mumei-emit-llvm --lib machine_tv` run passed
434 tests, including the existing pinned controls; it is not new runtime
evidence.

## Decision boundary

The independent inspector checks the closed source/IR/machine slice relative
to entry `%rsp`, including frame separation and lifetime, exact ordered
writes, and preservation outside the loan and explicitly modeled call-stack
writes. The descriptor's ordered `assumed` list, separate from `verified`,
contains these four premises:

1. Linux x86-64 SysV entry `%rsp` is 8 mod 16 with a valid return address
   and a contiguous canonical writable non-wrapping stack envelope from
   `%rsp - 512` through the return slot.
2. The envelope is disjoint from code and unrelated live storage below entry
   `%rsp`.
3. The inspected text is what runs, without loader interposition or
   modification.
4. No concurrent or asynchronous writer modifies the inspected slice state.

Replay re-derives the conditional result; neither the descriptor nor this
measurement establishes those premises in a real process, verifies
whole-program or runtime ABI behavior, or promotes a grade. The default
no-go and existing default exceptions are unchanged. See the
[native verification scope](../VERIFICATION_NATIVE.md).

## Consumer verification

```sh
python3 scripts/verify_machine_tv_stage3_measurement.py \
  docs/evidence/machine-tv/2026-12-14-store-lift-opt-in/manifest.json
python3 -m pytest tests/test_machine_tv_canonicalization_scan.py -q
```

The generic Stage 3 verifier recomputes the cohort results from the pinned
archive. The `--stage4-rerun` switch is tied to #1754's exact revision and
does not apply to this run. The separate store-lift archive is not an input
to that verifier: its `commands` retain the complete arguments, exit,
stdout and stderr; its `files` store source and bundle bytes in base64 with
per-file SHA-256 and byte counts. The archive includes both sret descriptor
outputs, so their byte equality can be checked without running either
binary. The executable compiler binaries are identified by digest, not
vendored. The observations do not authenticate their producer.

To recollect, follow the Stage 3 report's commands at the two revisions
above. For the separate lane, replay the argument arrays in the archive:
build into fresh directories, derive the build IDs from the
new manifests, and save acceptance stdout for replay. Use the archived
source inputs and compare both sret acceptance binaries on the same
newly built bundle.

## Digest pins

Raw artifacts: [evidence directory](../evidence/machine-tv/2026-12-14-store-lift-opt-in/).

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `machine-tv-controls.log.gz` | 7849 | `811b6bcc9a9fadda677a221e6fe54566eab592ba40df68d4a2085224831b9bc8` |
| `machine_tv_bench.json` | 142328 | `7697504bedebaae59d6b48acafd50223b12daa157de4505d451c7c319e018a75` |
| `manifest.json` | 6291 | `91b2869dc588867a83f9b7c4230c50e462da3c704ecb4db536807e459c2487a2` |
| `retained-observations.json.gz` | 139668 | `25337907261bb173aaeec5c5717a5e0d33d72f36a865a765542933c32cb474a3` |
| `single-writable-loan-controls.log.gz` | 561 | `4c9df7308781df6503ddc0293143d50eef58664885c63afee32bf2e9c3c15d50` |
| `store-lift-observations.json.gz` | 33024 | `0dccd2b60bc22c9229b6d6d5239ce7f79c1e9617003672a43278a39d31042229` |
| `toolchain.json` | 615 | `f2f8decd0115ab56c2a7f45dded4727aa005f5940678f6e598de6f0625c8825d` |
| `z3-version.txt` | 27 | `c59ef0bdd14ecacb21acd24606356ce5780f0605757e78be7d21c7109cfcd6d6` |

Measured `mumei` SHA-256:
`0198a635d6125ca83d4e2976c2902c90d6fb0782151448f8376ac671fc33be0f`.
Pre-#1759 sret comparison binary SHA-256:
`5440fd6e741c7a0ea03d6038aa3e43c14988336f2fdb9118e04c29490cc31eea`.

Comparison manifest pins: [Stage 3](../evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json)
(`5d22c3e3a7b1386315574d8399a82aca847ed28d50dc78faeea4c675e5bff797`),
[#1750](../evidence/machine-tv/2026-12-13-stage4-re-decision/manifest.json)
(`fdb38aa9fc6bdb8481e28274b307754b553a2ec6ce33169bed4fa1197373c3a5`),
and [#1754](../evidence/machine-tv/2026-12-13-stage4-re-decision-2/manifest.json)
(`44f07c53c4abe2ee4eabc752dda1051d240131a1d486202474b324dd558cbd3c`).
