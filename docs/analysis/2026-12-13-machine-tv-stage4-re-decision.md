# Machine-TV Stage 4 re-decision

**No-go remains for caller-memory store lift and PY02-D05 native admission.**
Keep the [#1712](https://github.com/mumei-lang/mumei/issues/1712) restrictions
and the existing pinned F0 exception. The added evidence narrows the gaps in
[#1746](https://github.com/mumei-lang/mumei/issues/1746); it does not justify
a change to the production connection plan under
[#1713](https://github.com/mumei-lang/mumei/issues/1713). Even a future go
decision would require a separate review to widen defaults or admission;
this evidence PR does neither. Verifier policy version 68 is unchanged.

## Rerun

- Measured clean develop revision: 37ee74bfa6e8c83a40242c2edf99f1661afa2583,
  containing [#1748](https://github.com/mumei-lang/mumei/pull/1748) and
  [#1749](https://github.com/mumei-lang/mumei/pull/1749).
- Same [#1742 harness and case pin](2026-12-13-machine-tv-stage3-head-coverage.md):
  mumei-demo 68dcb08be1ee356140aa29cfc9f5ab4f21979762. Full 71-case
  fixed/buggy benchmark, 8 workers, 300 seconds per command, no model calls.
  Rechecks used both advisory and required modes on exactly the fixed cases
  accepted by the default path.
- Built with `cargo build --bin mumei`, copied byte-for-byte into a clean
  detached worktree of the measured commit, and checked the binary digest
  before the benchmark and around the retained rechecks. The measured binary
  reported linked Z3 4.14.1.0 and LLVM 17.0.6; external disassembly used
  `llvm-objdump-17 -d --x86-asm-syntax=att`.
- Ran `cargo test -p mumei-emit-llvm --lib machine_tv` at the measured
  revision. The retained log records 430 tests passing, including the
  [#1744 writable-object trace](2026-12-13-machine-tv-pinned-writable-object-trace.md),
  [#1748 all-path callee oracle](2026-12-13-machine-tv-f0-all-path-store-entry.md),
  [#1749 adapter replay and lease](2026-12-13-machine-tv-f0-adapter-caller-contract.md),
  and the finite-fold and native-source-profile controls, on the original pins.

### Default admission

| Outcome | Fixed | Buggy |
| --- | ---: | ---: |
| Accepted | 58 | 0 |
| Source refuted | 0 | 69 |
| Source recheck refuted | 10 | 0 |
| Outside source profile | 2 | 2 |
| Inconclusive | 1 | 0 |

Each column has 71 cases. GO02-D01 remains inconclusive on the fixed side.
No source-refuted variant was accepted. The two buggy profile exclusions
are not Machine-TV rejections.

### Opt-in rechecks

Each mode passed **58/58** on the same accepted fixed case IDs as #1742:
**183 functions** and **1,173 checked instructions**, with **0 mismatches**
and **0 unchecked instructions**. The archive holds 69 built fixed objects,
including those not admitted. All 69 match the Stage 3 object bytes;
the rerun also reproduces the original aggregate coverage and exclusion
counts. In particular, all 58 descriptors still
exclude runtime ABI semantics; PY02-D04 still lacks input-memory base
alignment and frame separation checks. Its one checked load in
`parse_row` is the direct base-plus-displacement case, not a natural
scale-1/2/4 indexed array binding. The separate F0 runtime oracle does not
upgrade these cohort descriptors.

## Reassessment of the #1747 gates

Scope matters: “satisfied” below applies only to the named bounded claim.
A missing proof is not a counterexample. These checks do not prove general
store admission, even when all tests on the retained slice pass.

| Gate from [#1747](2026-12-13-machine-tv-stage4-go-no-go-record.md) | Status at the rerun | Evidence and remaining limit |
| --- | --- | --- |
| Stage 3 opt-in baseline and explicit exclusions | Satisfied for the measured slice | Reran the default fixed/buggy cohort and both opt-in modes. No extrapolation to excluded objects or new admission. |
| One specified writable effect: initial state, authorized bytes, return/post-state and alias policy | Satisfied for controlled F0; insufficient for lift | The contract lends the central 32 bytes of one fresh 96-byte mapping, not its guards. A general caller-owned effect and supported alias policy are not established. |
| Byte-coherent pre-state and complete ordered write effects | Satisfied for pinned transfer; insufficient for lift | The all-path callee oracle checks four ordered qword stores; for eight captures their application matches the 96 saved bytes. The captures are not dynamic trace records. Forbidden same-value and restored writes are negative controls. |
| Ownership, lifetime, initialized extent, bounds, alignment, non-wrap, frame separation and outside preservation | Satisfied for the modeled loan under contract; insufficient for lift | The #1749 model checks those obligations within its frame and 96-byte extent. Fresh, disjoint successful mmap, capture buffers and external effects are contract assumptions. No claim about arbitrary callers or process-wide preservation. |
| Store-entry values and source/IR/machine return and post-state across feasible paths | Satisfied for the pinned transfer domain | #1748 independently derives the live-ins on all five feasible paths in its stated domain and checks return, post-state and ordered effects. Signed-overflow cases and unsupported instructions are not generalized. |
| Adapter machine-language TV and call boundaries | Satisfied for the reached F0 call slice; unmet for unsupported shapes | #1749 replays the call setup, wrapper and immediate continuation. The one reached indirect call resolves to pinned transfer; hidden sret pointer, six INTEGER arguments, alignment, preservation and return compose with the verified callee exits on the captures. Allocation/observation/release have fixed-site checks and an explicit model, not whole-main replay. Arbitrary ABI, SSE, indirect calls and external implementations remain outside. |
| Independent bounded caller-memory fold and explicit Int/BV interpretation | Satisfied for the probe; insufficient for native PY02-D05 | Counts 0–4 agree modulo 2^64 on the probe. Overflow witnesses and the skip-first mutation do not refute either native port; the necessary domain or Int/BV bridge for those ports is not established. |
| Native source admission and same-port source/IR/machine comparison for PY02-D05 | Unmet / not reached | Both variants again return source_outside_profile. The source-profile regression still finds the postcondition sum rejected as a call target outside the module; no same-port native comparison was reached. |

The remaining store-lift blocker is evidence at the proposed *admission*
boundary, not a detected mismatch on the controlled F0 slice. Reopen with a
specified candidate caller/effect contract and coverage for its feasible
accesses and calls; keep non-modeled forms outside. The scale-1/2/4 load
binding remains deferred under the same natural-reach trigger as #1747.
For PY02-D05, first discharge native sum admission without weakening the
postcondition, then establish the intended Int/BV relation and same-port
source/IR/machine comparison. Neither decision expands the default path.

## Consumer verification

```sh
python3 scripts/verify_machine_tv_stage3_measurement.py --stage4 \
  docs/evidence/machine-tv/2026-12-13-stage4-re-decision/manifest.json
python3 -m pytest tests/test_machine_tv_canonicalization_scan.py -q
```

The Stage 4 mode reuses the Stage 3 strict-JSON, digest, build-binding and
coverage verifier. It additionally checks the measured revision, the original
case/atom inventory and common retained source bytes, and unique passing
lines for the pinned oracles. The archive retains the benchmark, build
manifests, source and object bytes, disassembly, recheck output and test log;
it does not contain the compiler executable or every complete bundle. These
checks recompute recorded evidence. They do not attest to who produced the
log or replay the executable. The F0 oracle reruns use the saved adapter
captures; they do not generate new runtime captures.
To recollect, use the same commands and inputs as the Stage 3 record, with
the measured revision above and a fresh output directory.

## Digest pins

Rerun artifacts are in
[the Stage 4 evidence directory](../evidence/machine-tv/2026-12-13-stage4-re-decision/).

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `machine-tv-controls.log.gz` | 7747 | `4dc66facafde8e789da6e3ce2539ed6b0828d6c09731230fbb0276cdd8ed86b3` |
| `machine_tv_bench.json` | 142314 | `ad0e2844cda53875ee1a90ac4724edc49437f8055a56afc1c3c364652cafef0f` |
| `manifest.json` | 6291 | `fdb38aa9fc6bdb8481e28274b307754b553a2ec6ce33169bed4fa1197373c3a5` |
| `retained-observations.json.gz` | 139670 | `8477ddb2846db5723c85ceeb703a8e6b93d8faa401d81177373ffea879421a83` |
| `toolchain.json` | 615 | `f2f8decd0115ab56c2a7f45dded4727aa005f5940678f6e598de6f0625c8825d` |

Measured executable SHA-256: `58218d742eb400ec9a790a4693dcb0c8eec2fa79478701365c7a80755ed404be`.
Unchanged input manifests: [Stage 3](../evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json)
(`5d22c3e3a7b1386315574d8399a82aca847ed28d50dc78faeea4c675e5bff797`);
[F0-A0](../evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json)
(`9c579e87cd31e14b1f8d4e46bb9ceb1bf50eebb5865d4b154e63f4d1344c8161`);
and [controlled adapter](../evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md)
(`7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb`).
