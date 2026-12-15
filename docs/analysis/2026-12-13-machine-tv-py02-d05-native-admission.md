# PY02-D05: bounded comparison without native admission

**Decision: no-go for native admission.** The test-only comparison can
reach the source body, emitted LLVM IR, and compiled x86-64 code for
the two pinned ports. It does not go through native bundle preparation
or change the default profile, `accept-object`, or policy version 68.

## Digest pins

The [demo fixtures](https://github.com/mumei-lang/mumei-demo/tree/409411b7ad511f04207d62d5f903e3269665874b/proofs/python/py-02-report-cli/PY02-D05)
are the same inputs as the earlier [finite fold](2026-12-13-machine-tv-py02-d05-fold-oracle.md).
The test hashes both original byte strings before lowering them.

| Input | SHA-256 |
| --- | --- |
| `fixed.mm` | `d83fd5793643ee30dd29d0e3b2d126dd8d1b490d434c2c959e1071efb8203ab0` |
| `buggy.mm` | `2f19fcb1879485e8db1128bd19b44561220a2c5d314952331116e6bcf0e0450f` |
| [Stage 4 raw benchmark](../evidence/machine-tv/2026-12-13-stage4-re-decision/machine_tv_bench.json) | `ad0e2844cda53875ee1a90ac4724edc49437f8055a56afc1c3c364652cafef0f` |

## Admission diagnosis

`prepare_module_source` calls `extract_pure_i64_module_contracts` before
checking for `main`. The native scalar kind checker parses the
postcondition's four-argument `sum` as an `Expr::Call`. There is no
aggregate branch for it in `expression_kind`; the generic
`check_call` looks up `sum` in the module callee map and returns
`call target outside module`. Bundle preparation surfaces
`unsupported or invalid module source`. The ordinary Int verifier's
aggregate translation is a separate path.

Adding a trivial `main` leaves the unresolved `sum` error unchanged.
Removing **only** the top-level aggregate equality makes contract
extraction succeed for both ports, but preparation then returns
`profile requires exactly one main atom`. Neither diagnostic admits
the original contract or native module.

## What the test compares

- **Source:** For the body encoder only, remove the same postcondition
  conjunct. The body (including the loop invariant text) and
  precondition are unchanged. At each count 1–3 with `len(daily) == n`,
  check that the modeled source exits and its result matches the low
  64 bits of an independently expanded finite fold, starting at 0
  for fixed and 1 for buggy. This checks all symbolic cells and signed
  thresholds in those slices; it is not an invariant proof.
- **Original contract:** Independently evaluate the original
  `sum(k, 0, n, ...)` over the full prefix. Every nonnegative term is
  at most `2^64 - 1`; at most three fit exactly in 128 bits. Keep the
  signed Int/BV64 agreement gate separate: the full exact sum must
  be at most `i64::MAX`. Nonnegativity bounds each term and partial
  sum by that total. The gate is satisfiable and excludes real
  overflow inputs. Inside it, the fixed result satisfies the original
  equality; the buggy result violates it, for example with `[1]` and
  threshold 0 (0 returned instead of 1).
- **IR and machine:** Lower the **original** pinned source, with no
  Mumei `main` added. In the diagnostic IR module, define the emitted
  cancellation-poll declaration to return zero and append an IR
  `main` and aligned array constants. No instruction in the emitted
  port function is replaced. Compare LLVM's forced interpreter and
  execution of the object built from that bound IR against the finite
  reference. The test exhausts cells and thresholds drawn from
  `{-1,0,1}` for each count 1–3, including the skip-first witness, and
  adds the four earlier overflow vectors. It checks full 64-bit
  return values, including wrapping outside the agreement gate.

The symbolic LLVM encoder on the unmodified emitter IR was tried
separately: it returned `LLVM path expansion limit` in the fixed
case before machine lifting. Concrete interpreter and machine runs
therefore do not establish all-path IR/machine equivalence. The common
slice excludes zero and short arrays (outside the source precondition),
and count 4 or higher; the current fixed source body model does not
record the exit after four iterations. Cancellation, other caller
layouts, and a verified native entry point remain outside the evidence.

To reopen admission, review aggregate support (binder, finite cap,
definedness and the Int/BV64 bridge), a native entry strategy, and
coverage beyond these concrete IR/machine cases as separate gates.

```sh
cargo test -p mumei-emit-llvm --lib py02_d05_
cargo test --test test_native_bundle sum_quantifier_module_verifies_but_is_fail_closed_at_bundle_admission
```

The compiled check runs on x86-64 Linux with LLVM 17's `lli` and the
system `cc` driver, as installed by the core-test environment.
