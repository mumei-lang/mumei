# Machine-TV: bounded caller-memory fold for PY02-D05

**Verdict:** `verified` for the finite comparison below. Native admission
for the pinned PY02-D05 ports and a same-slice source/IR/machine
comparison are still `not_established`. No change to acceptance,
store lift, or the verifier policy.

## Digest pins

The fixture is taken from
[mumei-demo at `409411b7`](https://github.com/mumei-lang/mumei-demo/tree/409411b7ad511f04207d62d5f903e3269665874b/proofs/python/py-02-report-cli/PY02-D05).
The test checks the exact bytes of the fixed port and reconstructs and
checks the buggy port (start the loop and its invariant sum at 1):

| Input | SHA-256 |
| --- | --- |
| `fixed.mm` | `d83fd5793643ee30dd29d0e3b2d126dd8d1b490d434c2c959e1071efb8203ab0` |
| `buggy.mm` | `2f19fcb1879485e8db1128bd19b44561220a2c5d314952331116e6bcf0e0450f` |
| [Stage 3 raw benchmark](../evidence/machine-tv/2026-12-13-stage3-head-coverage/machine_tv_bench.json) | `389c280b94b6466760bf22e1b7c4e7d90d939336d1a20884e093d61ab1827190` |

## Finite comparison

The [existing oracle](2026-12-06-machine-tv-bounded-loop-sum-oracle.md)
compared a scalar progression loop and did not read caller memory.
The new test decodes a hand-assembled x86-64 loop that reads qwords
from the caller array with scale 8. It does not use an object compiled
from either pinned port. The source model supplies only ABI layout,
symbolic array cells and `len(daily) == n && n >= 0`; its dummy return
does not participate in the proof. The probe's explicit machine
count guard enforces the four-term cap independently of source
loop-unroll assumptions.

For each count 0–4, the test requires a feasible lifted path, checks
coverage, and proves the machine result equals a separately built
finite sum of cell contributions. Each contribution compares the
original words as signed i64, then subtracts and accumulates modulo
`2^64`. The concrete reference computes the half-open
`sum(k, 0, n, max(daily[k] - threshold, 0))` in widened signed
arithmetic and projects its low 64 bits. This comparison is not a
proof that the exact sum fits signed i64.

| Control | Result |
| --- | --- |
| Empty fold; final element alone contributes at cap | 0 for the empty prefix; 0 at count 3 and 120 at count 4 for `[480, -1, 480, 600]` with threshold 480 |
| Skip-first variant on `[600, 100]`, threshold 480 | 0 instead of the reference 120 |
| Negative count, count above 4, insufficient words | No finite-oracle result |
| Difference overflow `MAX - (-1)`; accumulator overflow `MAX + 1` | Exact `2^63`, machine bits interpreted as signed `MIN` |
| Full-word wrap `MAX + MAX + 2` and extreme difference `MAX - MIN` | Exact `2^64` and `2^64 - 1`; machine bits 0 and all ones |

The overflow inputs are also feasible witnesses on the lifted probe
and its return bits are checked. These are observed discrepancies
between Int and signed interpretation of BV64, not discrepancies
between the probe and its modular reference. The skip-first result
is a finite witness for the translated loop shape, not a new run of
the buggy Python program or a compiled native bundle.

## Source admission and unreachable cases

The Stage 3 benchmark recorded `source_outside_profile` for both
ports. At the current source gate, the postcondition's `sum(k, …)`
falls through to ordinary call resolution, which rejects it as
`call target outside module`; native module preparation surfaces
`unsupported or invalid module source`. Removing only that conjunct
in a diagnostic control allows contract extraction while leaving
the loop invariant untouched; this does not discharge the original
contract or admit the case. The ordinary verifier's separate
`sum/count` encoding is Int-only and rejects the construct under
`--bitvec-i64`. A native comparison needs a supported aggregate
encoding and an explicit signed-overflow domain or proved
Int-to-BV bridge, not a weaker postcondition.

The empty count is out of the pinned ports' `n >= 1` domain.
Counts above four, negative counts and missing cells do not enter
the finite comparison: the probe guard's zero return for counts
outside the cap is not a successful fold. The existing source
`while` model records an exit only before one of its four body
steps, so completing four iterations in the probe is not evidence
that the source model covers that count. There are no native
build artifacts for either rejected port in the benchmark, and the
probe has no writes. Physical caller allocation, alignment,
non-wrapping addresses, aliasing/frame separation, and any
caller-memory stores are outside this abstract array comparison.
**Store lift and PY02-D05 admission remain no-go.**

```sh
cargo test -p mumei-emit-llvm --lib bounded_loop_sum_oracle
cargo test --test test_native_bundle sum_quantifier_module_verifies_but_is_fail_closed_at_bundle_admission
```
