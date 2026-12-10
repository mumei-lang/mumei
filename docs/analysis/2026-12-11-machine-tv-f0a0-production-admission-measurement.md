# Machine-TV F0-A0 Production Admission Measurement

- **Date**: 2026-12-11
- **Implementation commit measured**: `89fd11e3e98958b060e28c610a226abb2bb71683`; the benchmark-recorded worktree was clean at measurement time. Later commits in the implementation PR add tests/evidence/docs only and are not claimed as the measured binary unless explicitly rebuilt and remeasured.
- **Measured verifier**: `mumei 0.7.4`, binary SHA-256 `5f3fff1d24842cc62361a9a6d84b3e21a57b923995cc5021f834d055b09876ad`
- **Demo harness**: `mumei-demo` at `68dcb08be1ee356140aa29cfc9f5ab4f21979762` (`scripts/run_machine_tv_bench.py`, `--jobs 8 --timeout 300`, 0 LLM calls)
- **Toolchain**: `x86_64-pc-linux-gnu`, linked LLVM `17.0.6`, linked Z3 `4.14.1.0`
- **Wall-clock runtime**: `115.937`s for the 71-case default benchmark and `192.856`s for 58 × 2 independent-semantics rechecks on the shared 2-core VM; wall time is provenance, not a performance gate
- **Pre-registration**: [`2026-12-10-machine-tv-f0-production-admission-preregistration.md`](2026-12-10-machine-tv-f0-production-admission-preregistration.md)
- **Predecessor F0 measurement**: [`2026-12-10-machine-tv-f0-qword-store-measurement.md`](2026-12-10-machine-tv-f0-qword-store-measurement.md); its raw artifacts under `docs/evidence/machine-tv/2026-12-10-f0-qword-store/` are immutable and were not overwritten

## 1. Scope and Non-claims

This measurement covers only the pre-registered **F0-A0 admission-local canonicalization** slice: for the F0 scalar-qword callee-side `sret` result-store admission decision, a candidate base may be canonicalized through a chain of 64-bit `bvadd`/`bvsub` terms whose right child is an exact constant-zero bit-vector numeral, with a small depth cap. Copy chains remain ordinary exact-AST copies because qword GPR moves preserve the same bit-vector term.

The neutral arithmetic instruction is **not skipped**. Production and independent semantics execute it normally, including flags. The canonicalizer is not a solver query, not broad Z3 simplification, not path-dependent equality, not arithmetic congruence, and not memory-dependent equality. It does not include identity `leaq`, bitwise identities, cancellation or distribution.

Unchanged boundaries:

- independent semantics remains default `disabled`;
- `PY02-D05` remains non-accepted as `source_outside_profile` in both fixed and buggy variants;
- arbitrary caller-memory store lift remains prohibited;
- caller-side `sret`, input-memory, frame memory, result-object loads, vector copies/stores, mixed-class result stores and non-F0 stores are not widened by canonicalization;
- frame-memory divisors and memory-input object semantics remain non-goals;
- controlled adapter evidence remains pinned controlled execution evidence only.

This report does **not** claim correctness, semantic equivalence in general, absence of defects, production acceptance of arbitrary programs, general SysV ABI correctness, arbitrary caller validation, adapter machine-code translation correctness, or universal byte-content correctness.

## 2. Default Benchmark Reproduction

The default-mode outcome counts are unchanged from the F0 measurement:

| Metric | Fixed | Buggy |
|---|---:|---:|
| Z3 source `proven` / `refuted` | 71/71 proven | 71/71 refuted |
| Vacuity control `ok` | 71/71 | — |
| Native `accepted` | **58/71** | **0/71** |
| Native `source_refuted` | 0 | 69 |
| Native `source_recheck_refuted` | 10 | 0 |
| Native `source_outside_profile` | 2 | 2 |
| Native `inconclusive` | 1 | 0 |
| False acceptance / translation mismatch | 0 / 0 | 0 / 0 |

`PY01-D08` and `PY02-D05` remain `source_outside_profile`; `GO02-D01` remains `source/LLVM recheck inconclusive`; the ten fixed-side source-boundary refutations are unchanged in kind.

## 3. Independent-Semantics Recheck Result

Every retained bundle from the 58 accepted fixed cases was rechecked in both modes with the measured implementation binary.

| Mode | Exit 0 | Mismatches | Checked instructions | Unchecked instructions | Functions `checked_all` |
|---|---:|---:|---:|---:|---:|
| `advisory` | **58/58** | **0** | **1173** | **0** | **183/183** |
| `required` | **58/58** | **0** | **1173** | **0** | **183/183** |

The unchecked-reason tables are empty in both modes. These are measurements over the pinned retained cohort only. They are not claims that the implementation is correct or defect-free.

## 4. Production-Admission Provenance

Machine-TV JSON now emits `production_admission` with exact recognition attribution for F0 scalar-qword callee-side result stores. Each store row is grouped by static instruction, displacement, recognition and rewrite-operation shape; `path_occurrences` counts completed-path admissions, so a path-divergent static site can appear once per distinct recognition/operation shape. Across the regenerated natural fixed-accepted cohort, both modes agree exactly:

| Recognition/count | Advisory | Required |
|---|---:|---:|
| static admitted store sites | 8 | 8 |
| direct exact-AST store sites | **8** | **8** |
| F0-A0 canonicalized store sites | **0** | **0** |
| zero-right rewrites (`bvadd`) | 0 | 0 |
| zero-right rewrites (`bvsub`) | 0 | 0 |
| completed-path store admissions | 40 | 40 |

Thus the natural cohort contains no observed F0-A0 canonicalization firing. This absence is not confused with an inert implementation because the committed synthetic positive fixture fires:

| Synthetic positive fixture | Count |
|---|---:|
| static admitted store sites | 4 |
| direct exact-AST store sites | 0 |
| F0-A0 canonicalized store sites | **4** |
| `bvadd` zero-right rewrites | **4** |
| `bvsub` zero-right rewrites | 0 |
| completed-path store admissions | 4 |

The pinned synthetic bytes rewrite the hidden-pointer register with `addq $0` and store four qwords through that register. The Rust integration test `tests/test_machine_tv_f0a0_provenance.rs` executes the production admission path directly without enabling independent semantics, so a production admission regression cannot be hidden by advisory mode.

A read-only immediate-operand scan of the 69 retained fixed `program.o` files found no literal zero `add`/`sub` lines. That scan is only a lexical impact-assessment subset; the machine-readable semantic provenance above is the measurement consumer should use for actual canonicalization counts in admitted F0 store bases.

## 5. `store_lift_prohibited` Accounting

There is **no new `store_lift_prohibited` reduction** in this F0-A0 measurement: the regenerated independent artifacts already have zero unchecked instructions and empty unchecked-reason tables, as did the final F0 measurement. The prior eight-occurrence reduction remains confined to the pinned F0 exact-cover result-object stores in `PY03-D01` and `PY03-D06`; this slice does not generalize it to arbitrary caller-memory stores.

## 6. Test Coverage Added in This Slice

Focused tests cover:

- direct exact-AST versus F0-A0 canonicalized provenance attribution;
- `addq $0` and `subq $0` directly on the hidden-pointer register;
- register-source exact-zero right operands (`movq $0` into a GPR, then qword add), pinning semantic rather than lexical-immediate matching;
- nested qword add/sub zero chains interleaved with GPR copy chains, including operation attribution order;
- depth-cap overflow and nonzero add/sub fail-closed behavior;
- excluded identity forms such as no-op `leaq`, `andq`, `orq` and `xorq` receiving no F0-A0 canonicalization;
- narrow `addl`/`subl`, memory-source arithmetic, wrong base registers and vector stores failing closed;
- mixed-class result stores not being widened, including no provenance leakage into that lane;
- zero-rewritten result-object reads remaining fail-closed in the independent lane;
- flag consumers after neutral zero add checking on every path, and adversarial flag tampering being exposed as a mismatch;
- default disabled output containing the machine-readable production-admission schema with zero stores for a non-F0 leaf function;
- pinned synthetic positive firing without independent-semantics enablement.

## 7. Consumer Re-verification

The regenerated raw artifacts, synthetic positive fixture and successor manifest are committed under `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/`. Re-run:

```bash
python3 scripts/verify_machine_tv_f0_measurement.py docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json
```

At evidence generation time this printed `F0 measurement evidence verified`.

The verifier uses strict JSON parsing, recomputes artifact SHA-256 pins, checks benchmark/independent digest binding, validates case-ID uniqueness and exact fixed-accepted cohort membership, cross-checks case/build/stdout bindings, recomputes benchmark and independent aggregate tables, validates exact production-admission key sets/schema constants/enums/count consistency/direct-vs-canonical exclusivity/advisory-required equality, cross-checks the manifest measured-binary commit/dirty/hash identity against the benchmark and independent artifacts, validates pinned synthetic-positive firing, and compares all expected counts with the committed bytes.

Verifier negative tests cover production key-set mutation, direct/canonical exclusivity mutation, count mutation, advisory/required provenance split, invalid synthetic operation enum and an inert synthetic positive. Earlier cohort, digest and build-binding negative tests remain in force.

The verifier does not authenticate the producer, reconstruct the measured binary, re-execute the benchmark, re-run Z3, decode machine semantics itself, or prove that the synthetic fixture bytes implement the source text. The Rust integration test pins implementation behavior for that fixture, but measurement provenance remains producer-generated runtime evidence rather than an independent semantic proof.

## 8. Digest Pins

| Artifact | SHA-256 |
|---|---|
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/machine_tv_bench.json` | `cd51428f578b5b76a1429d7d374296253b81411d219363fe872c4ff9e9d378a4` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/f0a0_independent_semantics.json` | `ef234a0e846dc82910159acd032eb05b24531a1a51f3facd3db126f5fa4c106d` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/synthetic_positive_f0a0.json` | `954e0a8d8c5e864d5dac59edbb1fe729eca012e633649a76f7dbde57ba33df1e` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json` | `cfb84f411e89cd68ca7f5d85970da00778db1e735c5ef6bafcaa5ce1afdfe081` |
| measured `target/debug/mumei` binary (not committed) | `5f3fff1d24842cc62361a9a6d84b3e21a57b923995cc5021f834d055b09876ad` |
| immutable predecessor benchmark artifact | `e160ebd82953b042000491479b855dfb4746f492ca8977614598af2f46e1789b` |
| immutable predecessor independent artifact | `d052a02e9f5f21fdd788ccf6e60ab570dc1bd50045d70108d71e8fe7fed9860e` |

## 9. Residual Limits

1. Only F0-A0 exact-right-zero qword add/sub canonicalization is implemented. Broader arithmetic identities, solver-based equality, path-dependent equality, identity `leaq`, bitwise identities, cancellation, distribution and memory-dependent equality remain outside.
2. The natural benchmark cohort had zero canonicalization firings; synthetic firing proves the path is not inert but is not evidence that compiler-generated natural code will use the fragment.
3. Exact coverage is still evaluated over production-lifter enumerated paths; the independent reference does not re-explore control flow or reconstruct dropped paths.
4. Post-return caller reads, object escape/reuse, caller-side lifetime, concurrency, signals, debugger mutation and arbitrary caller behavior remain outside.
5. `GO02-D01` remains inconclusive for the pre-existing solver-hardness reason.
