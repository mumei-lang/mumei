# Machine-TV read-only alias model limits

**Decision:** The two distinctions demonstrated by the [byte alias
oracle](2026-12-06-machine-tv-byte-alias-oracle.md) over-approximate
read results. They can cause a false rejection, not a false acceptance
of return-value equivalence on executions satisfying the existing
read-only memory assumptions with valid loads. No soundness fix for
these two distinctions is required. This is not a proof of caller
access validity, absence of faults, frame separation, or write safety.

## Why the abstraction is conservative

1. In `semantic_contract.rs`, the array binding creates a shared BV64
   length and an unconstrained BV64-to-BV64 element array. `array_read`
   selects its element under the signed index guard and returns zero
   otherwise. When `native_bundle::evaluate_machine_tv` selects the
   IR-edge comparison, `encode_parsed_function_for_comparison` passes
   those exact arrays to `IrEncoder::encode`. The LLVM parameter-load
   case selects its accumulated element offset from that same array and
   puts index-vs-length obligations into IR definedness. If IR encoding
   is unavailable, the comparison uses the source value from the same
   element array instead.
2. In `machine_tv.rs`, `lift_inner` seeds the array length register
   with the shared length, clones the shared element array, and creates
   a separate, fresh BV64-to-BV64 fallback array.
   `lift_input_memory_load` uses the element array only for a
   base-only or scale-8 load whose base has the entry array pointer's
   AST. With displacement `8*d`, the addressed byte is
   `base + 8*(index+d)` modulo 2^64. Equal element keys therefore
   cannot denote different physical addresses for that base. Distinct
   keys can denote the same address, but distinct array keys are
   allowed to hold *equal* values. All other admitted input loads use
   the fallback array indexed by the computed byte start. The same
   start has a single qword there; different starts can overlap
   without enforcing agreement on their shared bytes.
3. For any concrete valid read-only execution, extend its bytes
   arbitrarily outside the observed readable bytes. Assign each
   shared element key `k` the little-endian qword at
   `base + 8*k` and each fallback key `p` the qword at `p`.
   Use the same byte state for both assignments. This preserves
   all corresponding reads, even across arrays; the solver does not
   impose array inequality or require distinct keys to differ.
   Source preconditions on array values evaluate on the shared
   array under the same assignment; the scalar substitutions do not
   rewrite that array. Machine branches obtain the same concrete
   read values on the corresponding path.
4. `assert_path_assumptions` asserts the source domains (including
   requires, length and source definedness) and machine path
   conditions. `assert_path_equivalence_query` asks for a difference
   under those assumptions. On the IR-edge path, missing IR coverage
   and failed IR-definedness conditions are *mismatches*, not extra
   assumptions excluding difficult cases. In the comparison loop SAT
   yields `Different`, UNKNOWN does not yield equivalence, and an
   infeasible path is pruned only on UNSAT. A concrete value mismatch
   preserved by the assignment above would therefore still be a
   witness. Removing byte coherence can introduce witnesses, not
   eliminate them. This argument is specific to the alias distinctions
   and existing read-only comparison; it does not validate the
   unrelated assumptions or the lifter as a whole.

## Fixture and counterexample queries

The native-bundle `array_parameter_module_builds_as_v29_and_machine_tv_is_accepted`
test builds `read_at(a, i)` with `0 <= i < len(a)`, requires
`equivalent_within_profile` for its actual object bytes and verifies
object acceptance. This is not a test calling the function with an
enormous claimed length. The Z3 replay below uses the same signed
guard and select shape, checks a nonvacuous wrap witness in the
abstract domain and tries to produce a wrong-read witness both with and
without byte coherence. The bound is not a promise that a caller can
allocate such an object. The four-byte case is a selected fallback
address relation from #1695, not an end-to-end caller fixture.

```smt2
(set-logic QF_AUFBV)
(declare-const base (_ BitVec 64))
(declare-const len (_ BitVec 64))
(declare-const i (_ BitVec 64))
(declare-const elements (Array (_ BitVec 64) (_ BitVec 64)))
(declare-const fallback (Array (_ BitVec 64) (_ BitVec 64)))
(define-fun addr ((k (_ BitVec 64))) (_ BitVec 64)
  (bvadd base (bvshl k (_ bv3 64))))
(define-fun j () (_ BitVec 64) (bvadd i #x2000000000000000))
(define-fun source () (_ BitVec 64)
  (ite (and (bvsge i (_ bv0 64)) (bvslt i len))
       (select elements i) (_ bv0 64)))
(assert (and (bvsge i (_ bv0 64)) (bvslt i len)))
(assert (and (bvsge j (_ bv0 64)) (bvslt j len)))
(assert (= source #x1122334455667788))
(echo "nonvacuous signed guards and address collision")
(assert (and (distinct i j) (= (addr i) (addr j))))
(check-sat)
(push)
(echo "read_at, correct element differs")
(assert (distinct source (select elements i)))
(check-sat)
(pop)
(push)
(echo "read_at, shifted element differs in abstract model")
(assert (distinct source (select elements j)))
(check-sat)
(echo "same mismatch after imposing byte coherence")
(assert (= (select elements i) (select elements j)))
(check-sat)
(pop)
(push)
(echo "wrong non-aliasing read can still differ with physical coherence")
(assert (= i (_ bv0 64)))
(assert (bvslt (_ bv1 64) len))
(assert (distinct (addr i) (addr (_ bv1 64))))
(assert (= (select elements i) (select elements j)))
(assert (distinct source (select elements (_ bv1 64))))
(check-sat)
(pop)
(define-fun p () (_ BitVec 64) #xfffffffffffffffe)
(define-fun q () (_ BitVec 64) (bvadd p (_ bv4 64)))
(define-fun overlap-left () (_ BitVec 32) ((_ extract 63 32) (select fallback p)))
(define-fun overlap-right () (_ BitVec 32) ((_ extract 31 0) (select fallback q)))
(assert (= (select fallback p) #x8877665544332211))
(echo "four-byte overlap can disagree in fallback")
(assert (distinct overlap-left overlap-right))
(check-sat)
(echo "same mismatch after imposing byte coherence")
(assert (= overlap-left overlap-right))
(check-sat)
```

Run with Z3 4.14.1:

```sh
sed -n '/^```smt2$/,/^```$/ { /^```/d; p; }' \
  docs/analysis/2026-12-06-machine-tv-alias-model-limits.md | z3 -in
cargo test --test test_native_bundle array_parameter_
```

The seven results in order are SAT, UNSAT, SAT, UNSAT, SAT, SAT,
UNSAT. The independent wrong-address control remains SAT even
when the checked alias pair agrees. Coherence constraints in this
replay apply only to the observed pair, not the full array domain.
The native-bundle filter ran six tests, all passing.

| Raw output | SHA-256 |
| --- | --- |
| Z3 replay | `3d5959454850056d185d0253863d88e0f634d23bd16b04f8d410bd4c390cd32b` |
| Native-bundle array filter | `7bc01885581709e11fdae58faaf73a7afc765b7fd27ed264e042986bc298fca0` |
| Strict workspace-default Clippy | `b58ca5e692ced133f9b5cd16bc378f2e0d3f92ab77565be69a4065a9053bcec6` |

## Policy

Keep the reduced model for the existing scoped read-only proof, and
formally exclude any claim of caller range validity, exact byte alias
behavior, mixed-width effects, or caller-visible writes based on it.
In particular, logical index guards in the source and IR are not
checks that every machine load has a valid physical address;
`lift_input_memory_load` constructs a total array select and records
input-memory use, not a machine dereference obligation. The verdict
above concerns the two missing equality constraints, not the
separate question of whether executed loads have valid extents.
Do not add a modulo-index canonicalization or a byte-coherence
constraint to production in isolation: either needs a contract and
evidence connecting source length, valid byte extent and executed
machine accesses. A later exact model must show that the same
concrete pre-state is used for all observations, or prove the
aligned/disjoint reduction for the proposed slice. Keep #1695 as a
negative control; do not add either witness to acceptance coverage.
PY02-D05 remains principled non-acceptance. Any future `sum` encoding
must be bounded or explicitly unsupported.

[#1695](https://github.com/mumei-lang/mumei/pull/1695) squash merge:
`12b13f367e4b84fb82ec0fc8c3b0c0bf2630683f`.
The patch from `git diff --binary --full-index <merge>^1 <merge>` has
SHA-256 `02be485cf4b864fa89a7495c3bdac7f269f317a20258c8fd5c1f3f6717505146`,
14,983 bytes and Git blob SHA `8a7f9941a742640cf368a91d7a172183e133a283`.
