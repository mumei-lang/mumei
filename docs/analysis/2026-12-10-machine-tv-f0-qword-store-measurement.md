# Machine-TV F0 Exact-Cover Qword-Store Measurement

- **Date**: 2026-12-10
- **Implementation commits**: `8d6aeece` (semantics) and `a2d9162dea9b2ececed86e21dba3fd5c74fbf68e` (test-only adversarial strengthening; measured clean `HEAD`). The first evidence/verifier commit did not change the measured Rust implementation. Later review-hardening commits tighten relocation-marked tail-call/no-return rejection and consumer cohort/binding validation; the raw measurements below remain pinned to the measured implementation commits and are not claimed as a fresh measurement of those later hardening commits.
- **Measured verifier**: `mumei 0.7.4`, binary SHA-256 `4d33d314d0beabd797c19bc3b2c5ae71d83901bc795d0f9a9763c8643d17ffd4`; benchmark-recorded source commit `a2d9162dea9b2ececed86e21dba3fd5c74fbf68e`, clean worktree
- **Demo harness**: `mumei-demo` at `68dcb08be1ee356140aa29cfc9f5ab4f21979762` (`scripts/run_machine_tv_bench.py`, `--jobs 8 --timeout 300`, 0 LLM calls)
- **Toolchain**: `x86_64-pc-linux-gnu`, linked LLVM `17.0.6`, linked Z3 `4.14.1.0`, `cc 11.4.0`, `gnu-ld 2.38`
- **Wall-clock runtime**: `102.955`s for the 71-case default benchmark and `166.573`s for 58 × 2 independent-semantics rechecks on the shared 2-core VM; wall time is evidence provenance, not a performance gate
- **Pre-registration**: [`2026-12-10-machine-tv-sret-byte-content-preregistration.md`](2026-12-10-machine-tv-sret-byte-content-preregistration.md)
- **Controlled object-contract evidence**: [`2026-12-10-machine-tv-sret-controlled-adapter-assessment.md`](2026-12-10-machine-tv-sret-controlled-adapter-assessment.md) and the digest-pinned artifacts under `docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/`

## 1. Scope and Non-claims

This measurement evaluates only the pre-registered **F0 exact-cover qword-store lane**: memory-class/`sret` result objects of `8n` bytes with `4 <= n <= 16`, INTEGER/bit-pattern qword leaves, no calls, no result-object memory reads, aligned little-endian qword stores at exact leaf displacements, a semantically proved base equal to the independent hidden pointer `P`, exact-once coverage on every feasible path, and `%rax == P` at every return.

The reduction of `store_lift_prohibited` reported below is **only inside that pinned F0 lane**. It is not arbitrary caller-memory store lifting, not a general SysV ABI proof, not arbitrary caller validation, not adapter machine-code translation validation, and not universal byte-content correctness. The controlled runtime/FFI adapter evidence is evidence for pinned controlled adapter executions only.

Unchanged boundaries:

- independent semantics remains default `disabled`; the default benchmark below was run without enabling it;
- `PY02-D05` remains non-accepted as `source_outside_profile` in both fixed and buggy variants;
- frame-memory divisors remain unimplemented;
- memory-input objects are not admitted as part of F0;
- mixed-width/vector/SSE stores, read-after-write forwarding, duplicate-write ordering, partial/overlapping writes, and calls inside the result-producing function remain outside F0 and fail closed;
- post-return caller reads, object escape/reuse, concurrency, signals, debugger mutation, and lifetime after the immediate ABI return boundary remain outside the callee-boundary claim.

## 2. Default (`disabled`) Corpus Reproduction

The default-mode outcome counts remain unchanged:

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

The fixed-side non-accepted cases are unchanged in kind: `source_outside_profile` for `PY01-D08, PY02-D05`, source-boundary refutation for `PY03-D02, PY04-D10, RS01-D12, RS03-D01, SOL02-D08, SOL03-D02, TS01-D04, TS01-D12, TS03-D05, TS03-D09`, and `source/LLVM recheck inconclusive` for `GO02-D01`.

## 3. Independent-Semantics Recheck Result

Every retained bundle from the 58 accepted fixed cases was rechecked in both modes with the measured implementation binary.

| Mode | Exit 0 | Exit 3 fail-closed | Mismatches | Checked instructions | Unchecked instructions |
|---|---:|---:|---:|---:|---:|
| `advisory` | **58/58** | 0/58 | **0** | **1173** | **0** |
| `required` | **58/58** | 0/58 | **0** | **1173** | **0** |

All **183/183** lifted functions are `checked_all` in both modes. Because there are no unchecked forms, `required` now passes all 58 retained accepted cases. This does not mean the whole corpus is accepted: the default benchmark still has only 58/71 fixed native acceptances for the unrelated pre-existing reasons above.

### 3.1 Function-role breakdown

| Function role | Total | `checked_all` | Checked instructions | Unchecked instructions |
|---|---:|---:|---:|---:|
| target/helper atoms | 67 | **67 (100.0%)** | 825 | 0 |
| user entry atom | 58 | **58 (100.0%)** | 116 | 0 |
| C main wrapper | 58 | **58 (100.0%)** | 232 | 0 |
| **Total** | **183** | **183 (100.0%)** | **1173** | **0** |

### 3.2 Checked instruction families

| Family | Count |
|---|---:|
| `flags` | 269 |
| `return` | 240 |
| `width_conversion` | 217 |
| `integer_alu` | 210 |
| `frame` | 130 |
| `call_boundary` | 63 |
| `control_flow` | 16 |
| `shift` | 16 |
| `sret_byte_content` | **8** |
| `sib_address` | 3 |
| `read_only_sib` | 1 |

### 3.3 Change against the incoming-stack baseline

The baseline is the digest-pinned incoming-stack independent artifact from `mumei-demo` (`proofs/machine_tv_incoming_stack/independent_semantics.json`, SHA-256 `f9ca6fbd33dae60a429a09ea0fe074df728695898dd85f4feadc411dd3f06d1e`).

| Metric | Incoming-stack baseline | This measurement | Delta |
|---|---:|---:|---:|
| checked instructions | 1165 | **1173** | +8 |
| unchecked instructions | 8 | **0** | -8 |
| `store_lift_prohibited` occurrences | 8 | **0** | -8 |
| `sret_byte_content` checked occurrences | 0 | **8** | +8 |
| advisory pass / mismatch | 58/58 / 0 | **58/58 / 0** | unchanged |
| required pass | 56/58 | **58/58** | +2 |
| functions `checked_all` | 181/183 | **183/183** | +2 |

The eight reclassified occurrences are exactly four exact-cover qword result stores in each of `PY03-D01 transfer` and `PY03-D06 transfer`. This is a pinned-F0-lane reduction only. It is not evidence for arbitrary caller-memory stores.

## 4. F0 Cases and Controlled Object-contract Binding

Both functions have 45 checked instructions, zero unchecked instructions, zero mismatches, and exactly four `sret_byte_content` forms:

| Case | Function | `sret_byte_content` | Unchecked | Mismatches |
|---|---|---:|---:|---:|
| `PY03-D01` | `transfer` | 4 | 0 | 0 |
| `PY03-D06` | `transfer` | 4 | 0 | 0 |

The retained benchmark bundle manifests for these two cases are byte-identical to the controlled-adapter pinned bundles:

| Case | Retained bundle manifest SHA-256 | Controlled bundle SHA-256 | Controlled runtime evidence SHA-256 |
|---|---|---|---|
| `PY03-D01` | `8df984f219e1ee7923bb96c5c9d57d1800072dad0d063bbda5a65039386830b0` | `8df984f219e1ee7923bb96c5c9d57d1800072dad0d063bbda5a65039386830b0` | `e3a4f7e82749b0f721349e8e9a4630e2109eef98a398c9a54959f7f0c741adf5` |
| `PY03-D06` | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` | `5efed5316a14d79f4a909295ac1c523e7d0c1150f260d563689c55a10debd354` |

That binding is the extent of the object-contract justification used here: controlled allocation layout, initialization, invocation, immediate post-return capture, guard bytes, returned-pointer observation, controlled-region disjointness, and negative-control rejection for these pinned adapter executions. It is not generalized to arbitrary callers or all ABI executions.

## 5. Structural and Adversarial Test Coverage

The implementation adds 15 focused F0 unit tests plus a CLI-level positive/negative regression in `tests/test_native_bundle.rs`. They cover:

- exact-cover positives, copy chains, branch joins, multiple returns, and leaf counts 4, 5 and 16;
- byte-order anchoring (`0x0102030405060708` encoded as memory-order bytes `0x0807060504030201` under the artifact's byte-vector convention);
- missing leaf, duplicate leaf, under-coverage, out-of-range coverage, wrong displacement, unaligned/non-qword stores, result-object reads, wrong return pointer, and path-dependent missing writes;
- direct calls and tail calls inside an otherwise exact-cover function, plus no-`retq` fallthrough exits;
- mixed-width/SSE result lanes staying outside F0;
- lower/upper leaf-count boundaries;
- producer-state tampering of stored byte value, displacement and store count, each exposed as a mismatch rather than trusted;
- memory-input/result reads remaining fail-closed.

A semantic-base rewrite such as `addq $0` to the stored base still fails closed before the independent proof because the production lifter's outer admission is exact-AST based. This is a documented conservative incompleteness, not evidence that exact-AST identity is the semantic correctness criterion.

## 6. Consumer Re-verification

The raw artifacts and a consistency manifest are committed under `docs/evidence/machine-tv/2026-12-10-f0-qword-store/`. Re-run:

```bash
python3 scripts/verify_machine_tv_f0_measurement.py docs/evidence/machine-tv/2026-12-10-f0-qword-store/manifest.json
```

The verifier uses strict JSON parsing (duplicate-key and non-finite-number rejection plus a byte cap), recomputes the artifact SHA-256 pins, checks the benchmark digest embedded in the independent artifact, validates case-ID uniqueness and exact membership in the fixed-accepted benchmark cohort, cross-checks each case's benchmark `build_id`, retained bundle `manifest_sha256`, and advisory/required stdout build binding, and recomputes all benchmark outcome counts and independent-semantics aggregate tables from the committed bytes. It does not authenticate the producer, reconstruct the measured binary, re-run Z3, or validate machine-code semantics itself; those limits are explicit rather than hidden.

At evidence generation time this command printed `F0 measurement evidence verified`; a byte-mutated copy was rejected by the same verifier. The acceptance, byte-mutation, wrong-cohort duplicate replacement, duplicate-ID in either artifact, missing/unexpected-case and build-binding negative controls are pinned in the existing `tests/test_native_sret_runtime_evidence_schema.py` CI lane.

## 7. Digest Pins

| Artifact | SHA-256 |
|---|---|
| `docs/evidence/machine-tv/2026-12-10-f0-qword-store/machine_tv_bench.json` | `e160ebd82953b042000491479b855dfb4746f492ca8977614598af2f46e1789b` |
| `docs/evidence/machine-tv/2026-12-10-f0-qword-store/f0_independent_semantics.json` | `d052a02e9f5f21fdd788ccf6e60ab570dc1bd50045d70108d71e8fe7fed9860e` |
| `docs/evidence/machine-tv/2026-12-10-f0-qword-store/manifest.json` | `55109d563be888417946e7d343c7d2bce9ea9fc31350bac7c5651e39f5af827c` |
| measured `target/debug/mumei` binary (not committed) | `4d33d314d0beabd797c19bc3b2c5ae71d83901bc795d0f9a9763c8643d17ffd4` |
| external baseline `mumei-demo/proofs/machine_tv_incoming_stack/independent_semantics.json` | `f9ca6fbd33dae60a429a09ea0fe074df728695898dd85f4feadc411dd3f06d1e` |
| controlled adapter `PY03-D01` runtime evidence | `e3a4f7e82749b0f721349e8e9a4630e2109eef98a398c9a54959f7f0c741adf5` |
| controlled adapter `PY03-D06` runtime evidence | `5efed5316a14d79f4a909295ac1c523e7d0c1150f260d563689c55a10debd354` |

## 8. Residual Blockers and Recommended Order

1. **Production admission incompleteness**: the production lifter still requires an exact pointer AST before its abstract `sret` store exists. The independent reference performs a semantic equality proof once that state exists, but semantically equivalent rewrites that production never lifts remain fail-closed before independent comparison.
2. **Caller-side chain**: post-return caller reads, object escape/reuse, caller-side `sret` buffers and lifetime after the immediate ABI return boundary are not established.
3. **General object contract**: controlled adapter evidence is pinned and bounded; it is not general SysV ABI/arbitrary caller/universal byte-content correctness.
4. **Frame-memory divisor** remains unimplemented pending a frame ownership model.
5. **Path-enumeration scope**: exact coverage is evaluated over the paths the production lifter enumerates, using observer branch-edge lineage for path identity. The independent reference does not re-explore control flow or reconstruct paths the lifter dropped; producer-state tamper tests cover stored byte value, displacement and store count, not lineage metadata. This is an evidence-scope limitation, not a correctness proof of producer control-flow exploration.
6. **`GO02-D01`** remains inconclusive for the pre-existing nonlinear solver-hardness reason and is outside this slice.
