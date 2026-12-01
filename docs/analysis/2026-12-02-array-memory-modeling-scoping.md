# PY02-D05 array memory modeling — scoping report

Date: 2026-12-02. Scope question from the Wave 4 machine-TV re-measurement:
PY02-D05 (`overtime_minutes`, array loop with `sum` quantifier contracts) is the
only remaining bench case classified as fixable-in-principle, previously rated
multi-week/high-risk. Since that rating, array-parameter lifter support has
landed. This report re-scopes the gap against current develop, using direct
empirical probes (`native-bundle build` / `accept-object` on reduced fixtures).

## What is already covered (verified empirically)

Probe fixtures are reduced versions of the PY02-D05 shape:

- `t3.mm`: `arr_first(parts: [i64], n: i64) -> i64` with `body: { parts[0] }` —
  **native bundle builds and machine-TV accepts** (`accepted: true`, all three
  functions `equivalent_within_profile`). The compiled code already contains
  the bounds-check branch structure (`test %rdi,%rdi; jle` skip-load with
  zero fallback) — so branchy bounds checks over constant indexes are inside
  the lifted profile today.
- Array admission for a single `[i64]` parameter works: the SysV `{len, ptr}`
  register-pair binding, element-indexed array store, byte-scaling proof
  (`8k` displacement reads element `k`), non-pointer-base disconnect, and
  input-memory coherence/independence all exist and are proof-pinned in
  `machine_tv_cpu_differential.rs`.
- Variable-index element access `t4.mm`: `arr_at(parts, n, i)` with
  `body: { parts[i] }` — **builds** (admission is not the blocker for
  indexing), but machine-TV is inconclusive (exit 3, not accepted).

## The true remaining gaps

PY02-D05 compounds two independent gaps; closing either alone does not close
the case.

### Gap A — lifter: SIB scaled-index addressing

The compiled variable-index load is a scaled-index-byte displacement form:

```
mov    (%rsi,%rcx,8),%rax     ; base=array ptr, index=loop var, scale=8
```

`parse_input_memory_operand` accepts only `[base]` single-register operands
with constant positive displacement divisible by 8 — no index register, no
scale. This is the sole structural difference between the accepted `t3` and
the inconclusive `t4` disassembly.

The mechanical part is small: for scale 8, displacement 0, the element select
index is literally the index register bit-vector — the same Z3 term the IR
encoding selects. The soundness-bearing parts:

1. Index/disp/scale arithmetic must wrap exactly like hardware effective
   address computation (bvadd/bvmul composition, no division introduced).
2. The array-store binding currently keys on structural identity of the base
   register AST with the array pointer — with an index register in play the
   same shortcut applies only when base AST identity holds, but the fallback
   (disconnected free memory) must stay the safe direction.
3. Solver pressure: loop-carried index arithmetic multiplies select-term
   complexity per unrolled iteration. The full PY02-D05 loop has two guarded
   loads per iteration plus index increments — term growth is the main cost
   risk, mitigated by the loop bounding already in place for other loop cases.
4. Out-of-bounds poison semantics: compiled code yields 0 on OOB via the
   branch structure (already lifted for t3), so no new semantic modeling is
   needed — the proof burden is congruence of the merged select/ite terms,
   not new semantics.

### Gap B — admission: `sum(k, lo, hi, expr)` quantified expressions

`extract_pure_i64_module_contracts` rejects any atom whose ensures/invariant
carries a `sum` quantifier — reproduced minimally with a trivial body
(`ensures: result == sum(k, 0, n, parts[k]); body: { parts[0] }` fails
admission with "unsupported or invalid module source"). Full `mumei verify`
proves these contracts fine (the bench z3 verdict for PY02-D05 fixed is
`proven`), so verification-path support exists; the native-bundle admission
encoder is strictly narrower. The scope of this widening is unmeasured here —
it is a separate encoder workstream touching the contract extraction, the
bounded recheck encoder, and their consistency pins.

## Is the multi-week rating still valid?

Partially outdated. The original rating predates the array-parameter lifter
work. Gap A is now best estimated at days-to-a-week: the parsing is mechanical
and the memory-model infrastructure (element-indexed store, coherence,
separation) is in place and proof-pinned; the real cost is the independent
reference proof obligations and solver-pressure validation on loop shapes.
Gap B is genuinely unscoped and could itself be multi-week if the sum
encoding interacts with the bounded recheck encoder's token caps and quantifier
handling — it needs its own investigation before any estimate is credible.

Benefit accounting: closing both gaps flips exactly one bench case
(58/71 → 59/71, 81.7% → 83.1%). The broader value is foundational: Gap A is
the difference between "arrays exist in the lifter" and "array memory modeling
is real" — every future corpus case with loop-over-array shapes depends on it.
Gap B's value is limited to contracts written with quantified aggregations.

## Recommendation

1. **Slice A (recommended, bounded)**: lifter SIB scaled-index support —
   parse `disp(base,index,scale)` for scale ∈ {1,2,4,8}, wire element-select
   index composition, independent reference proofs for the scaling/wraparound
   rules and the base-binding disconnect, solver-pressure measurement on the
   PY02-D05 loop shape. Bounded scope, foundational value, and it converts
   `arr_at`-class functions end-to-end regardless of Gap B.
2. **Slice B (defer, needs scoping)**: `sum`-quantifier admission widening —
   recommend a separate scoping pass before any investment decision.
3. PY02-D05 full closure requires both slices; treat it as the acceptance test
   of the combined work, not as the target in itself.
