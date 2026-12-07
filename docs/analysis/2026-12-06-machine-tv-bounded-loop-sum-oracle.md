# Machine-TV bounded loop and sum oracle

## Scope and design

The production source model's `source_while` unrolls four guarded
body steps and records `loop_bound_exits`. The exit condition is
sampled before each body step, not after the fourth. Thus a loop
whose fourth body step makes its guard false is already outside the
source model's recorded domain. Machine-TV's `lift_inner`
counts visits per instruction: it allows four iterations and a final
header visit on the selected fixture. At another visit it drops an
UNSAT path and rejects a SAT or UNKNOWN path as `loop_bound`.
This is a scoped equivalence domain, not an unconditional termination
proof. Array `sum(k, ...)` is not a Machine-TV aggregate encoding:
`sum_quantifier_module_verifies_but_is_fail_closed_at_bundle_admission`
distinguishes source verification from bundle rejection.
The separate source verifier's `verification/translator/expr.rs`
implements `sum` with a recursive Int fold and explicitly rejects it
under `--bitvec-i64`. Neither that recursive encoding nor its proof
result is imported into this Machine-TV experiment.

Use a test-only finite prefix fold over four independently supplied
64-bit words, with a seed. Counts are signed: reject negative counts,
counts above four, and prefixes outside the supplied fixed slice.
Compute both the wrapping 64-bit result and a widened signed sum of
the *same words*, so equality modulo 2^64 is not confused with
equality of mathematical integers.

Compare the existing scalar source encoder and the production
decode/lift path for a register-only arithmetic-progression loop.
For each signed count 0 through 3 use the closed BV64 formula
`seed + k*first + (k*(k-1)/2)*step`, with the triangular coefficient
computed as a host integer before entering SMT. Do not evaluate
expected values using the production unroll or lifted flags. Check
that feasible lifted paths cover the pinned count and cannot
disagree with the reference. Concrete prefix replay anchors the
formula at overflow and signedness boundaries; wrong references
must be satisfiable counterexamples.

The scalar fixture uses no caller memory, stores, or new admitted
form. The finite fold supports four terms exactly; the source and
machine comparison stops at three terms because of the source
loop-exit domain. A machine variant with no exit must still fail
closed at the visit bound. An array aggregate with a
quantified contract has no accepted bundle to replay. No unbounded
or recursive aggregate is proposed.

## Decision

Count the scalar loop and finite-fold comparison as partial evidence
only. An admitted caller-memory loop with a source aggregate has not
been compared on the same bounded slice. PY02-D05 remains principled
non-acceptance; no store lifting or admission change.

## Reproduction and evidence

LLVM 17.0.6 and Z3 4.14.1. The scalar probe uses fixed x86-64
instruction bytes with their assembly recorded in the test. These
are a decoder replay, not an observation of compiler code generation
for this source. The source verifier's recursive aggregate is not
used by the probe, and the native-bundle regression separately
checks that the verified contract still cannot produce a bundle.

| Command | Result | Raw log SHA-256 |
| --- | --- | --- |
| `cargo test -p mumei-emit-llvm --lib machine_tv` | 283 passed | `0040ce913bffd4a3be11ab0dd69f9ec0a465589c26e585078d817853cb8fafb5` |
| `cargo test --test test_native_bundle sum_quantifier_module_verifies_but_is_fail_closed_at_bundle_admission` | 1 passed | `0bdaeb1903faf7cf4cbd06a63274dc88f145b98eb7ac489c94cd5aac493b8188` |
| `cargo clippy --all-targets -- -D warnings` | exit 0 | `62c81810fb15e340ebce0bdcf32d55a19655c1334bbc98e4bc254aef6e0d5c17` |
