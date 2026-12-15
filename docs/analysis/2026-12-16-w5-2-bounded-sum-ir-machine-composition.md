# W5-2: bounded-sum IR-to-machine composition

**No-go.** In one trial for [#1774](https://github.com/mumei-lang/mumei/issues/1774),
the bounded source and LLVM checks succeeded on the same snapshot, but the
existing direct IR-to-object comparator rejected the loop model before lifting
it. No machine equivalence claim follows. Machine-TV scope, defaults, native
admission and cache policy are unchanged. W5-1's coverage matrix is separate.

## Pinned trial

- Core `bb83b6b47b01e4e2364486e34e9a13ebf4c739c3`, debug build of Mumei
  0.7.5, x86_64 Linux, Rust 1.100.1, LLVM 17.0.6
  (`x86_64-pc-linux-gnu`), cc 11.4.0, GNU ld 2.38. The Z3 executable
  reported 4.14.1; the linked library was 4.14.1.0, as recorded by the
  LLVM evidence and [probe output](../evidence/machine-tv/2026-12-16-w5-2/probe.json).
- [Fixed module fixture](../evidence/machine-tv/2026-12-16-w5-2/fixed_module.mm.txt):
  one `overtime_minutes` atom plus a no-op `main` for the bundle.
  The domain is `len(daily) == n`, `1 <= n <= 4`, threshold and
  each active cell in `[-1000, 1000]`; the array is read-only. The body
  sums positive differences, with wrapping i64 semantics and
  `LOOP_BOUND = 4`. This is the domain proposed for composition. The
  existing LLVM body check compares on the encoder's defined, bounded-exit
  domain without assuming the full source `requires` clause.
- Source `mumei.pure-i64-composite/v30`, bundle
  `mumei.native-pure-i64-module-linux-x86_64/v31`, explicitly opted in
  with `--enable-bounded-aggregates`. LLVM snapshot:
  `mumei.llvm17-native-module-snapshot-bounded-loops/v1`.

## Stage evidence

| Stage | Outcome | Solver and budget | Time |
| --- | --- | --- | ---: |
| Bundle build | Emitted and identity-checked; no artifact semantics claim | Linked Z3 4.14.1.0; build timing includes verification and emission | 9.53 s |
| Pinned identity and source postcondition | **Verified within profile**: identity consistency and fresh source recheck | Z3 4.14.1.0; domain SAT and counterexample queries UNSAT as implied by `RecheckedWithinProfile`; configured rlimit 100,000,000 and timeout 10,000 ms | 8.88 s |
| Separate HIR/MIR identity or equivalence | **Unchecked**: no separate run or evidence collected | Not applicable | — |
| Source body → pinned LLVM IR | **Verified within profile**: `overtime_minutes_source_to_llvm_user_body` completed and established; command also rechecks source/identity | Z3 4.14.1.0; `EquivalentWithinProfile` implies SAT for the bounded domain and UNSAT for the mismatch, undefinedness and uncovered-return queries; LLVM rlimit 1,000,000, timeout 5,000 ms | 9.37 s |
| LLVM comparison encoding and x86-64 disassembly | 37 IR return edges, 30 definedness entries, 55 decoded instructions; these are preparation, not equivalence | Linked Z3 4.14.1.0; same model and source/IR pins as above | IR encoding 613.019 ms |
| LLVM IR → x86-64 object semantics | **Unchecked**: `NotLiftable("unsupported_signature")` | Linked Z3 4.14.1.0; configured rlimit 1,000,000 and timeout 50,000 ms, but the comparator returned before any machine equivalence query | 4 µs comparator; 0.63 s whole probe |
| Independent machine semantics, machine ABI/entry wrapper, linking and final executable semantics | **Unchecked**: no semantic check run; bundle build's observations of the no-op entry point are not proof | Not applicable | — |

The probe consumed the exact IR and object from the bundle. It recorded one
read-only array parameter and `has_loop_bound_exits=true`. In
`check_function_against_ir`, the first gate,
`ir_object_signature_liftable`, returned false: that gate requires
`model.loop_bound_exits.is_none()`. This is a scope rejection, **not**
a solver `Unknown` or a counterexample. Disassembly is not symbolic
lifting. No source-to-machine fallback, concrete execution of the sum, or
second composition trial was used to fill the gap.

## Reproduce and inspect

From the root of a checkout of the measured Core commit, set `e` to the
absolute path to the evidence directory from this PR. The commands use a
fresh work directory and time the four trial invocations. Timings and
executable-dependent build metadata are observations, not golden outputs.

```sh
set -e
: "${e:?Set e to the absolute path to the evidence directory}"
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
export LD_LIBRARY_PATH=/opt/z3-4.14.1/lib
z3 --version
"$LLVM_SYS_170_PREFIX/bin/llvm-config" --version
cargo build --bin mumei
work=$(mktemp -d)
cp "$e/fixed_module.mm.txt" "$work/fixed_module.mm"
test ! -e examples/w5_2_probe.rs
cp "$e/probe.rs.txt" examples/w5_2_probe.rs
trap 'rm examples/w5_2_probe.rs' EXIT
cargo build --example w5_2_probe
run() {
  name=$1
  shift
  /usr/bin/time -f 'wall_seconds=%e' -o "$work/$name.time" \
    "$@" >"$work/$name.stdout" 2>"$work/$name.stderr"
}
run build target/debug/mumei native-bundle build "$work/fixed_module.mm" \
  -o "$work/bundle" --enable-bounded-aggregates
id=$(sha256sum "$work/bundle/native-bundle.json")
id=${id%% *}
run source target/debug/mumei native-bundle recheck-source "$work/bundle" \
  "$work/fixed_module.mm" --expected-build-id "$id" --enable-bounded-aggregates
run llvm target/debug/mumei native-bundle recheck-llvm "$work/bundle" \
  "$work/fixed_module.mm" --expected-build-id "$id" --json --enable-bounded-aggregates
run ir_object target/debug/examples/w5_2_probe "$work/fixed_module.mm" "$work/bundle"
printf 'Trial output: %s\n' "$work"
```

## Evidence digest pins

Each digest below covers the linked file verbatim. The LLVM IR is retained
as text, and the object is retained as bytes for inspection, not execution.

| Committed evidence file | SHA-256 |
| --- | --- |
| [Fixed module](../evidence/machine-tv/2026-12-16-w5-2/fixed_module.mm.txt) | `0c4055b2732e5e23d2215b6df0e52f918e4024b5ef35e159dcac06fcd4d0d07e` |
| [Probe source](../evidence/machine-tv/2026-12-16-w5-2/probe.rs.txt) | `582f6132a7eb708c3aaf4cf20eb7997790c5097a3b277e98fadd08098e16fdec` |
| [Bundle record](../evidence/machine-tv/2026-12-16-w5-2/native-bundle.json) (build ID) | `2a02b267043fa81663209d2d332faee890475753e44703609d5f55744fd707af` |
| [LLVM IR](../evidence/machine-tv/2026-12-16-w5-2/program.ll.txt) | `b0537545668dc81c285c192bd2bcf69a1c72d1f65d521e459919358c97a8ebd7` |
| [Object](../evidence/machine-tv/2026-12-16-w5-2/program.o) | `4c7a436eddc7d09762ca3a90a64d537e0336b23ad70afedb2baa565827151dbd` |
| [Source recheck stdout](../evidence/machine-tv/2026-12-16-w5-2/recheck-source.txt) | `45ab66f01319cba1e90c0757d02ac25fd12ea08fa491f248fddf5761713d9f65` |
| [LLVM recheck stdout](../evidence/machine-tv/2026-12-16-w5-2/recheck-llvm.json) | `18d8838cfeab401e474f7bde402b0f8a6489ffd007715ab3f23ac0b0d0645bd6` |
| [Probe stdout](../evidence/machine-tv/2026-12-16-w5-2/probe.json) | `f9b0c292cedffdb6f46b9853b1ef31f8394eaba6a60630f1bd266f075bdac3f0` |
| [Wall times](../evidence/machine-tv/2026-12-16-w5-2/wall-times.txt) | `542dd07743b85ddb30593d32e77f8b696a883d179a4b43ad20f4fa17944eac70` |

## Revisit conditions

Revisit only with a separately reviewed, opt-in composition design. It must
bind the same IR and object inputs, establish that the shared input domain is
nonempty and exits within the bound, and prove coverage and equivalence on all
admitted paths (including array bounds and call-argument obligations). Report
SAT, UNSAT, solver Unknown, and scope rejection distinctly; only a completed
proof can support a Go. Do not add arbitrary stores, combine loan and aggregate
profiles, add scale 1/2/4 array binding, widen native admission, or default-on
Machine-TV as part of this work. See the
[prior source/LLVM-only decision](2026-12-14-py02-d05-bounded-aggregates-opt-in-go-no-go.md).

**Cache impact: none.** Only documentation and evidence inputs/observations
are checked in.
