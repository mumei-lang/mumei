# Array memory and `sum` admission boundary for machine-TV (mumei#1654)

Evidence assessment of the exact soundness boundary for array memory
modeling in machine-TV, following the SIB independent-semantics pinning
(mumei#1652/#1653). No admission was widened; this is documentation plus
test evidence around the current boundary.

## Inventory: admitted array-memory forms after the SIB boundary work

Machine side (lifter, `machine_tv.rs` + pinned in
`machine_tv_cpu_differential.rs`):

| form | status | evidence |
|---|---|---|
| element reads, constant displacement `movq 8k(%rsi)` off the array pointer | admitted, bound to element `k` | positive independent-semantics proofs |
| element reads, scaled-index `movq disp(%rsi,%idx,8)`, `disp % 8 == 0` | admitted, element index `idx + disp/8` | positive proofs + ring-distributivity theorem |
| value-equal copied pointer as base | admitted (z3 term identity — sound) | positive pin |
| value-equal recomputed term as base | **not bound** — falls back to free input memory (safe direction) | conservative pin |
| non-8 scales (1/2/4) | fallback to byte-indexed free input memory, disconnected | negative-control pins |
| `%rsp` in base/index, unencodable scales, misaligned/negative displacement | fail-closed `unsupported_instruction` | rejection pins |
| **element writes / memory mutation stores through any input-memory base** | **fail-closed — no input-memory store path exists at all** | new pins: `array_element_store_is_fail_closed`, `input_memory_store_through_any_base_is_fail_closed`, `array_write_then_read_sequence_is_fail_closed` |
| width-variant input-memory accesses (`movl`/`movb`/`movzbl`) | fail-closed — byte-granular aliasing unrepresentable in the aligned-qword model | new pin: `input_memory_width_variant_accesses_are_fail_closed` |
| aliasing/overlapping memory | outside profile by construction (aligned-element model rejects rather than mis-models) | inventory + width/misalignment pins |
| bounds/index arithmetic | no bounds proof obligation: index arithmetic is wrapping 64-bit; array bounds rest on the caller contract (`array_param_len_nonnegative` is an in-language assumption not checked at FFI boundaries) | documented at `semantic_contract.rs` array admission notes |

Source/verification side (empirically probed and pinned in
`tests/test_native_bundle.rs`):

| contract shape | `mumei verify` | `native-bundle build` (machine-TV admission) |
|---|---|---|
| read-only array element read (`read_at`) | verified | admitted, machine-TV accepted |
| `sum(k, 0, n, arr[k])` in ensures | **verified** — Z3 discharges the bounded-sum encoding | **rejected fail-closed** at `extract_pure_i64_module_contracts` — "unsupported or invalid module source" |
| array parameter mutation (`a[i] = v` in body) | **verified** — in-language value semantics rebinds the array | **rejected fail-closed** at extraction |

## Why the boundary is where it is

The machine-TV comparison is quantifier-free bit-vector equivalence over
finite lifted paths. A `sum`/`count`/quantified array obligation has no
machine-side counterpart in that fragment: the machine code implements it
as a loop, which is outside the bounded path-lifting profile (loops only
enter through bounded unrolling at the IR level, and a symbolically bounded
`while i < n` cannot unroll). Admitting such contracts would require either
loop invariant reasoning on the machine side — a solver-completeness project
of its own — or weakening the comparison to skip the quantified obligation,
which would silently drop the semantic content machine-TV exists to check.
Both violate the evidence boundary, so admission stays fail-closed.

Mutation is narrower than it looks: mumei arrays are value semantics, so
`a[i] = v` rebinds a copy — perfectly verifiable. But the machine code for a
mutating function must store through the array pointer into caller memory.
Modeling that store requires caller-memory modeling (what else aliases the
caller's buffer, what the store's effect frame is), which is precisely the
high-risk validator-core change the roadmap sequences *after* this
assessment. Until it lands, the machine side correctly has no input-memory
store path — stores reject rather than silently drop.

## Go/no-go recommendation for the next array slice

**No-go for admission widening now; go for caller-memory modeling scoping
as the next research item.** Rationale:

1. The read-only boundary is now completely pinned — positive proofs,
   negative controls, fail-closed rejection at every crossing point
   (lifter, extraction, verification). There is no soundness hole in what
   is admitted.
2. Widening admission to `sum`-style contracts is blocked behind *two*
   independent problems (machine-side loop reasoning + bounded unroll
   interaction), neither of which is a small slice. Acceptance-rate chase
   here would pressure exactly the wrong direction.
3. Array mutation is the smaller honest increment — the IR semantics are
   already value-rebinding, so the only missing piece is caller-memory
   store modeling. That is a validator-core change with real aliasing
   risk, and the SIB/syntax pins from #1653 are the evidence base it must
   preserve. It deserves its own scoped assessment with explicit
   go/no-go, not a ride-along in a bench-improvement PR.
4. The `array_param_len_nonnegative` assumption (unconstrained at FFI
   boundaries) is the one documented assumption a caller-memory design
   must either preserve honestly or eliminate — flagged here so the
   scoping does not overlook it.

## What this assessment did not do

- No admission was widened; no benchmark acceptance count changed (the
  diff is tests + docs only).
- No solver-completeness work; no quantifier encoding changes.
- No claim beyond the bounded machine-TV evidence boundary: these pins
  say what the lifter rejects and why, not what correct machine code is
  in general.
