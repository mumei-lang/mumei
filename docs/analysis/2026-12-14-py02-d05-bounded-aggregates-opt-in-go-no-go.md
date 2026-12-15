# PY02-D05 bounded sum aggregates: opt-in go/no-go

**Conditional opt-in Go for bounded source-and-LLVM native bundle admission (`--enable-bounded-aggregates` / `MUMEI_ENABLE_BOUNDED_AGGREGATES=1`, profile `v31`). No-go for default admission, unmodified single-atom `mumei-demo` fixture admission, and direct x86-64 object acceptance (`accept-object`).**

This closes the opt-in measurement and decision record for [#1752](https://github.com/mumei-lang/mumei/issues/1752) across the merged implementation PRs ([#1756](https://github.com/mumei-lang/mumei/pull/1756), [#1758](https://github.com/mumei-lang/mumei/pull/1758), [#1761](https://github.com/mumei-lang/mumei/pull/1761), [#1762](https://github.com/mumei-lang/mumei/pull/1762)). Defaultization remains a separate human decision. This record changes no default policy, approval boundary, version, or tag: `VERIFIER_POLICY_VERSION = 68` and default `CompositeV29` admission remain unchanged, `auto_provisional` is not `human_approved`, and the caller-memory store-lift lane ([#1746](https://github.com/mumei-lang/mumei/issues/1746)) remains separate and mutually exclusive.

The [W5-2 follow-up](2026-12-16-w5-2-bounded-sum-ir-machine-composition.md)
records one no-go trial for IR-to-machine composition without changing admission.

## Same-slice environment

- Built `develop` at `fce17fd876cd340e18a1c74f1034ed471e42457e` (the squash of [#1762](https://github.com/mumei-lang/mumei/pull/1762)) with `cargo build --bin mumei`.
- Measured binary SHA-256: `51b0e4f4d528718d85510ca0566572182d437c3e8198ae39949d854d6cb7ca85`.
- Toolchain (`observe-toolchain --json`): LLVM `17.0.6` (linked), Z3 `4.14.1.0` (linked; `z3 --version` prints `Z3 version 4.14.1 - 64 bit`), `x86_64-pc-linux-gnu`, `cc` `11.4.0`, `gnu-ld` `2.38`.
- Pinned `mumei-demo` checkout: `9814634fe962fa85d48e51cdf9b3698f9633a765`. Both PY02-D05 source files match the exact SHA-256 digests from the prior [no-go baseline](2026-12-13-machine-tv-py02-d05-native-admission.md):
  - `fixed.mm`: `d83fd5793643ee30dd29d0e3b2d126dd8d1b490d434c2c959e1071efb8203ab0`
  - `buggy.mm`: `2f19fcb1879485e8db1128bd19b44561220a2c5d314952331116e6bcf0e0450f`

## Contract, loop invariant, and symbolic TV measurement

### Bounded aggregate contract & Hoare loop invariant (`mumei-core`)

`cargo test -p mumei-core --lib composite_v30 -- --nocapture` passed **7/7** tests (`composite-v30-contract-tests.log`):

- Preserves the original `sum(k, 0, n, ...)` postcondition without weakening, enforces `0 <= lo <= hi <= len(array)` and `hi - lo <= SUM_AGGREGATE_CAP` (`4`), proves signed-i64 fit and exact Int-to-BV64 bridge obligations, and discharges Hoare loop invariant initiation, preservation, bounds/definedness, nonnegative decreasing variant, and exit-to-postcondition entailment.
- Fails closed on default `CompositeV29`, signed overflow, cap overrun (`n == 5`), weak/broken loop invariants, non-decreasing/negative variants, unsupported `sum` shapes, lexical shadowing, and vacuous contracts (`ensures: false`).

### All-path symbolic LLVM IR & x86-64 machine TV (`mumei-emit-llvm`)

`cargo test -p mumei-emit-llvm --lib py02_d05_ -- --nocapture` passed **4/4** tests (`py02-d05-symbolic-tv.log`):

| Check (pinned `fixed.mm` / `buggy.mm`, `LOOP_BOUND = 4`, `MAX_STATES = 1024`) | Observed result |
| --- | --- |
| Default `CompositeV29` source admission | Rejected fail-closed on both ports |
| Opt-in `CompositeV30` all-path LLVM IR symbolic TV (fixed vs fixed IR) | `EquivalentWithinProfile` (0 paths dropped at loop/expansion bound) |
| Opt-in `CompositeV30` all-path LLVM IR symbolic TV (buggy vs buggy IR) | `EquivalentWithinProfile` (0 paths dropped at loop/expansion bound) |
| Cross-check: fixed source vs buggy LLVM IR | `Different` (divergence detected symbolically) |
| All-path x86-64 machine lifting on compiled objects | Succeeded without hitting `OutsideProfile` or `MAX_STATES` |
| Direct source-to-x86-64 machine TV (Z3 30s budget) | `FunctionOutcome::Unknown` (fail-closed; **not** replaced by concrete execution) |

Concrete interpreter/object runs remain regression checks only and are not counted as all-path machine equivalence proof.

## Opt-in native-bundle CLI lane

All 18 CLI invocations were recorded verbatim against the measured `mumei` binary (`py02-d05-cli-observations.json`). The bounded-domain PY02-D05 module (`fixed_module.mm`, SHA-256 `acb29bdc69d6e0b066a6b86993524efc1a2e094b1ed584fc4da46ed82a765e1f`) keeps the exact `overtime_minutes` `sum` postcondition and `while` loop invariant, adds explicit signed-i64 element/threshold bounds (`[-1000, 1000]`) with `1 <= n <= 4`, and adds a trivial `main` atom.

Opt-in build produced profile `mumei.native-pure-i64-module-linux-x86_64/v31` (`source_profile`: `mumei.pure-i64-composite/v30`), build ID `7160ba7aef54a099db46b3bb0b1312471268e8b5fac921fbb8e6f09fa8a48c43`, and LLVM evidence JSON SHA-256 `40be7c9a98a35bc930144ea7a7720d3c9773df6c1eb5524642ac6d5c8d777cac`.

| Command / control | Opt-in (`--enable-bounded-aggregates` or `MUMEI_ENABLE_BOUNDED_AGGREGATES=1`) | Default (flag & env absent) |
| --- | --- | --- |
| `build` on unmodified `mumei-demo` `fixed.mm` | Exit 1 (`profile requires exactly one main atom`) | — |
| `build` on `fixed_module.mm` (CLI flag) | Exit 0 (`v31` bundle emitted) | Exit 1 (`unsupported or invalid module source`) |
| `build` on `fixed_module.mm` (env `=1`) | Exit 0 (`v31` bundle emitted) | — |
| `check` on `v31` bundle | Exit 0 | Exit 1 (`unsupported schema, scope or settings`) |
| `recheck-source` on `v31` bundle | Exit 0 | Exit 1 (`unsupported schema, scope or settings`) |
| `recheck-llvm --json` on `v31` bundle | Exit 0 (`EquivalentWithinProfile`) | Exit 1 (`unsupported schema, scope or settings`) |
| `recheck-evidence` on `v31` bundle (CLI flag & env `=1`) | Exit 0 | Exit 1 (`unsupported schema, scope or settings`) |
| `accept-object` on `v31` bundle (even with env `=1`) | Exit 1 (`unsupported schema, scope or settings`) | Exit 1 |
| `build` on `buggy_module.mm` (`let i = 1`) | Exit 1 (`source postcondition refuted`) | — |
| `build` on `vacuous_module.mm` (`ensures: false`) | Exit 1 (`source verification failed`) | — |
| `build` on `over_cap_module.mm` (`n == 5`) | Exit 1 (`source postcondition refuted`) | — |
| `build --caller-memory-store-lift --enable-bounded-aggregates` | Exit 1 (mutual exclusion rejected) | — |

## Decision boundary and remaining gaps

1. **Conditional opt-in Go (`v31` source + LLVM IR lane):** Admissible only with explicit `--enable-bounded-aggregates` or `MUMEI_ENABLE_BOUNDED_AGGREGATES=1`/`true`, for bounded aggregate spans `hi - lo <= 4`, explicit signed-i64 domain obligations, and a module `main` atom. Both producer and consumer (`check`, `recheck-source`, `recheck-llvm`, `recheck-evidence`) fail closed without opt-in.
2. **No-go for direct machine object acceptance (`accept-object`):** Direct Z3 source-to-x86-64 machine TV returns `FunctionOutcome::Unknown` under the 30s solver budget, so `accept-object` remains closed on `v31`. Closing this gap requires staged IR-to-machine or inductive/loop-factored machine TV rather than concrete-input testing.
3. **No-go for unmodified single-atom `mumei-demo` PY02-D05:** Requires a native entry-point strategy (no `main` atom in the demo port) and explicit signed-overflow domain bounds on `daily[k]` and `n`.
4. **No-go for default admission:** Default native admission stays at `CompositeV29` and `VERIFIER_POLICY_VERSION = 68`. Promotion to default is left to human decision.

## Consumer verification

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
export LD_LIBRARY_PATH=/opt/z3-4.14.1/lib

sha256sum docs/evidence/machine-tv/2026-12-14-py02-d05-bounded-aggregates-opt-in/*
cargo test -p mumei-core --lib composite_v30
cargo test -p mumei-emit-llvm --lib py02_d05_
cargo test --bin mumei bounded_aggregates
```

## Digest pins

Raw artifacts: [evidence directory](../evidence/machine-tv/2026-12-14-py02-d05-bounded-aggregates-opt-in/).

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `composite-v30-contract-tests.log` | 2012 | `43f2695be8bbe7a5afc1e957cb94c5bea5d8b851c52100b6d59aac21ebc2a093` |
| `py02-d05-cli-observations.json` | 31237 | `7f8c18c399cb74588e12e8a764ac11c7dadd2318f48705f1ebf042dd770c5132` |
| `py02-d05-symbolic-tv.log` | 1875 | `a6d870368d881e3e95121370c32e8bca42afe0cdd3cf6c265f7a9ca116cdd9f4` |
| `toolchain.json` | 615 | `f2f8decd0115ab56c2a7f45dded4727aa005f5940678f6e598de6f0625c8825d` |
| `z3-version.txt` | 27 | `c59ef0bdd14ecacb21acd24606356ce5780f0605757e78be7d21c7109cfcd6d6` |

Pinned source inputs:

| Input | SHA-256 |
| --- | --- |
| `mumei-demo` `PY02-D05/fixed.mm` | `d83fd5793643ee30dd29d0e3b2d126dd8d1b490d434c2c959e1071efb8203ab0` |
| `mumei-demo` `PY02-D05/buggy.mm` | `2f19fcb1879485e8db1128bd19b44561220a2c5d314952331116e6bcf0e0450f` |
| `fixed_module.mm` | `acb29bdc69d6e0b066a6b86993524efc1a2e094b1ed584fc4da46ed82a765e1f` |
| `buggy_module.mm` | `80e83f6dafcdb0c5e1e8953ee4ac1290ade016055000699c0f5d6502291645f7` |
| `vacuous_module.mm` | `0d3c4e2f2f59b985eb67b65b1061a5939c4d37aa332d6522a2429e28abb28797` |
| `over_cap_module.mm` | `f69dd5a1bacbad864a12d66989eef838ae47d2cb4fcdc118aa97baf4bc45c57c` |
