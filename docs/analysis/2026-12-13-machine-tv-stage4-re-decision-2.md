# Machine-TV Stage 4 re-decision after the pinned F0 frame proof

**No-go remains for caller-memory store lift and PY02-D05 native admission.**
The [#1753 frame proof](2026-12-13-machine-tv-f0-caller-frame-preservation.md)
closes the outside-write question for one controlled adapter under explicit
contracts, not for a production admission boundary. Keep the
[#1712](https://github.com/mumei-lang/mumei/issues/1712) restrictions and
the existing pinned F0 exception. This [#1713](https://github.com/mumei-lang/mumei/issues/1713)
evidence review changes neither admission nor defaults. A future widening
needs separate review and a policy-version bump; version 68 remains in force.
An `auto_provisional` result remains neither human approval nor production
acceptance.

## Rerun

- Measured clean `develop` at `736392cc93f0cefa860833ff78a5bc6928756d8e`,
  the squash of #1753, including #1751's bounded PY02-D05 comparison.
- Followed [#1750](2026-12-13-machine-tv-stage4-re-decision.md) on the
  [#1742 slice](2026-12-13-machine-tv-stage3-head-coverage.md):
  mumei-demo `68dcb08be1ee356140aa29cfc9f5ab4f21979762`, 71 case pairs,
  eight workers, 300 seconds per command, no model calls. Both opt-in modes
  used exactly the default-accepted fixed cases.
- Ran `cargo build --bin mumei`, copied the binary byte-for-byte under
  `target/` in the clean detached measurement worktree, and checked its
  digest before collection and after opt-in rechecks. The binary reported
  linked Z3 4.14.1.0 and LLVM 17.0.6. Disassembly used
  `llvm-objdump-17 -d --x86-asm-syntax=att`.
- Ran `cargo test -p mumei-emit-llvm --lib machine_tv` on the measured
  revision: 431 tests passed. The original pins exercise the #1744
  writable-object trace, #1748 five-path callee oracle, #1749 adapter/lease
  replay, and #1753 write-confinement proof. The #1753 positive frame check runs inside
  the existing all-path case; its negative controls run inside the
  adapter raw-controls case. These are reruns over saved captures,
  not new runtime captures or observed instruction traces.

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

Advisory and required each passed **58/58** on the same fixed case IDs as
#1742 and #1750: **183 functions**, **1,173 checked instructions**,
**0 mismatches**, and **0 unchecked instructions** in each mode. All 69
retained fixed object files match the original Stage 3 bytes. The coverage
and exclusion totals are also unchanged. All 58 descriptors in each mode
still exclude runtime ABI semantics. PY02-D04 still lacks input-memory
base alignment and frame separation checks. Its single load in
`parse_row` is direct base-plus-displacement, not a scale-1/2/4 indexed
array binding.

## Reassessment of the #1747 gates

“Satisfied” applies to the named bounded claim only. Missing evidence is
not a counterexample. The negative controls are deliberate violations,
not failures of the pinned positive adapter.

| Gate from [#1747](2026-12-13-machine-tv-stage4-go-no-go-record.md) | Status | Evidence and limit |
| --- | --- | --- |
| Stage 3 opt-in baseline and explicit exclusions | Satisfied for the measured slice | Default fixed/buggy and both opt-in modes rerun; runtime ABI remains excluded from cohort descriptors. The separate F0 replay does not upgrade those descriptors. |
| One specified writable effect: initial state, authorized bytes, return/post-state and alias policy | Satisfied for controlled F0; insufficient for lift | The caller lends 32 bytes inside a 96-byte mapping. The case assumes disjoint allocation and frame regions; it does not establish an admitted general alias policy. |
| Byte-coherent pre-state and complete ordered write effects | Satisfied for the pinned call slice | The combined replay enumerates six stack writes and four ordered transfer stores up to return. Eight saved captures corroborate the resulting 96 bytes; they do not record dynamic writes. Same-value and transient writes outside the allowed spans are explicit negative controls. |
| Ownership, lifetime, initialized extent, bounds, alignment, non-wrap, frame separation and outside preservation | Satisfied under the pinned contracts; insufficient for lift | #1753 separates disposable call scratch from the caller's locals and saves, and shows no write to that caller frame, either guard, or any of the four observation buffers across all five feasible paths. The caller's own post-return marker is checked separately. Successful mmap/calloc, disjoint live regions, and external effects are assumed. Actual stack placement, whole-main reachability, and arbitrary callers are unproved. |
| Store-entry values and source/IR/machine return and post-state across feasible paths | Satisfied for the pinned transfer domain | #1748 independently derives the store-entry values and checks all five feasible exits. Signed-overflow cases and unsupported shapes remain outside that domain. |
| Adapter machine-language TV and call boundaries | Satisfied for the reached F0 call slice; unmet for other shapes | #1749 resolves the reached indirect call to pinned transfer and checks the hidden sret pointer, six INTEGER arguments, alignment, saved registers and return. External calls are contractual; arbitrary indirect calls, other ABI shapes and SSE are not discharged. |
| Independent bounded caller-memory fold and explicit Int/BV interpretation | Satisfied in the tested slices; insufficient for native admission | The original probe covers counts 0–4 modulo 2^64. [#1751](2026-12-13-machine-tv-py02-d05-native-admission.md) checks the pinned bodies at counts 1–3 against a finite fold and uses a separate signed Int/BV64 gate for the original postcondition. The buggy skip-first witness is a contract violation, not a newly admitted native artifact. |
| Native source admission and same-port source/IR/machine comparison for PY02-D05 | Unmet | Both pinned ports remain `source_outside_profile` with no native build ID. The native contract checker treats `sum` as an unresolved module call, and the original ports also lack a native `main`. #1751 compares concrete IR/object runs using a test-only entry point and cancellation stub; the symbolic LLVM path cap and loop invariant discharge remain unresolved. |

Do not propose an admission-widening PR on this evidence. Reopen store lift
with one specified production candidate caller/effect contract and proof
that the admission mechanism enforces its premises for feasible accesses
and calls. Reopen PY02-D05 on reviewed bounded aggregate support, invariant
discharge, symbolic agreement and an entry strategy for the original port
([#1752](https://github.com/mumei-lang/mumei/issues/1752)). The scale-1/2/4
indexed load binding stays deferred until a natural generated case reaches it.

## Consumer verification

```sh
python3 scripts/verify_machine_tv_stage3_measurement.py --stage4-rerun \
  docs/evidence/machine-tv/2026-12-13-stage4-re-decision-2/manifest.json
python3 -m pytest tests/test_machine_tv_canonicalization_scan.py -q
```

The rerun option reuses the Stage 3 digest, JSON, build-binding and coverage
checks and the Stage 4 cohort checks, with the new measured revision and
required control set. The archive retains the raw benchmark, retained
bundle manifests/source/objects, disassembly, both rechecks, toolchain
observation and test log. It does not contain the executable or complete
bundles and does not authenticate who produced the log. To recollect,
follow the Stage 3 commands at the measured revision and demo pin above.

## Digest pins

See the [rerun evidence directory](../evidence/machine-tv/2026-12-13-stage4-re-decision-2/).

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `machine-tv-controls.log.gz` | 7852 | `efc5741ad156cf4bc107988cd8c86b786f1bb97a760cd98ba1d62be8028255e2` |
| `machine_tv_bench.json` | 142328 | `ac2b2aa6e7351b06936749e72581df99c110ad845d5927e873a8ec0840e864b4` |
| `manifest.json` | 6291 | `44f07c53c4abe2ee4eabc752dda1051d240131a1d486202474b324dd558cbd3c` |
| `retained-observations.json.gz` | 139673 | `3f03db066c9208ee7a709857d26558e42e902b832da5a32c00bd4270d9198a69` |
| `toolchain.json` | 615 | `f2f8decd0115ab56c2a7f45dded4727aa005f5940678f6e598de6f0625c8825d` |

Measured executable SHA-256: `43a00ab329ed7077df585d3e5b3e54b74c91addab963f82578ea80ef60d42c4d`.

Unchanged input manifests: [Stage 3](../evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json)
(`5d22c3e3a7b1386315574d8399a82aca847ed28d50dc78faeea4c675e5bff797`),
[#1750](../evidence/machine-tv/2026-12-13-stage4-re-decision/manifest.json)
(`fdb38aa9fc6bdb8481e28274b307754b553a2ec6ce33169bed4fa1197373c3a5`),
[F0-A0](../evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json)
(`9c579e87cd31e14b1f8d4e46bb9ceb1bf50eebb5865d4b154e63f4d1344c8161`), and
[controlled adapter](../evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md)
(`7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb`).
