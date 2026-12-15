# Machine-TV Stage 4 go/no-go record

**Decision: no-go for caller-memory store lift and for `PY02-D05` admission.**
Keep the restrictions tracked in [#1712](https://github.com/mumei-lang/mumei/issues/1712)
and the Stage 4 exit criteria in the [production connection plan](2026-12-08-machine-tv-independent-semantics-production-plan.md)
([#1713](https://github.com/mumei-lang/mumei/issues/1713)).
The remaining work and reopen criteria are tracked in
[#1746](https://github.com/mumei-lang/mumei/issues/1746).
This record assesses the evidence available at develop base
`421d14bc174801488d501dc38646b7320e06ef78`; it does not report a new
measurement or propose changes to defaults, acceptance, or verifier policy.
The existing pinned F0 exception is not general store lift.

## What the evidence establishes

- [#1742](https://github.com/mumei-lang/mumei/pull/1742),
  [Stage 3 run](2026-12-13-machine-tv-stage3-head-coverage.md):
  the default path accepted **58/71** fixed variants and **0/71** buggy variants.
  Of the buggy variants, 69 were source refutations and two were
  source-profile exclusions, not Machine-TV rejections. In both opt-in
  modes, **58/58** accepted fixed cases rechecked successfully, with
  **1,173** checked instructions and no reported mismatches or unchecked
  instructions in that cohort. Runtime ABI checks were not performed,
  and external-callee saved-register preservation was assumed. Caller-memory
  base alignment and frame separation remained unchecked for PY02-D04.
  These counts come from the measured revision, not from a rerun at
  this record's base or after the subsequent ABI patch.
- [#1743](https://github.com/mumei-lang/mumei/pull/1743),
  [independent boundary semantics](../MACHINE_TV_INDEPENDENT_SEMANTICS.md#stage-3-production-double-check-opt-in):
  the checker independently rederives the register and stack-qword
  bindings and the `%rax` result leaf for direct scalar INTEGER calls.
  Regressions cover tampering and a machine-feasible direct call on a
  branch excluded by the source precondition. Neither the covered call
  shapes nor the boundary checks establish a runtime caller-allocation
  contract.
- [#1744](https://github.com/mumei-lang/mumei/pull/1744),
  [pinned writable-object trace](2026-12-13-machine-tv-pinned-writable-object-trace.md):
  for each of eight captures across PY03-D01 and PY03-D06, the four replayed
  qword stores matched an independently specified order, and the resulting
  96 object/guard bytes matched the capture. Replay uses source-derived
  store-block live-ins and the captured pre-object bytes plus configured
  guard bytes. The captures are not instruction traces; static convergence
  at the store block does not prove the values reaching it.
- [#1745](https://github.com/mumei-lang/mumei/pull/1745),
  [finite fold](2026-12-13-machine-tv-py02-d05-fold-oracle.md):
  for counts 0–4 on a hand-assembled probe over a modeled caller array,
  every feasible return matches the low 64 bits of the exact finite
  sum. Empty, last-element, and cap controls do not establish native
  source admission or physical memory safety. No native object from
  either pinned PY02-D05 port was compared.

## Gate assessment

**Satisfied** means the named, bounded gate was checked. **Unmet** means
a known profile or modeling requirement is absent. **Insufficient evidence**
means the relevant claim remains `not_established` at the scope needed to
change admission; it is not a semantic refutation. All applicable
[store criteria](2026-12-06-machine-tv-store-lift-decision-inputs.md#evidence-required-before-reconsideration)
must be met together on one pinned candidate. The opt-in cohort result
does not establish the production default path or change the policy for
enabling independent checks.

| Gate | Status | Evidence and limit |
| --- | --- | --- |
| Measured Stage 3 opt-in baseline and explicit exclusions | Satisfied (pinned baseline only) | #1742 records the natural cohort, controls, and remaining `checks_not_performed`. It does not establish coverage for a new store slice or a default-mode change. |
| One specified writable effect: initial state, authorized bytes, return/post-state, and alias policy | Insufficient evidence | #1744 specifies and checks the controlled F0 result object. No corresponding general caller-owned source/FFI contract is discharged; unsupported aliases and concurrency stay out. |
| Byte-coherent pre-state and complete ordered write effects | Satisfied for the pinned store block and captures; insufficient evidence for lift | #1744 compares the trace and byte map separately. Mixed-width/overlap, ordering, wrap, and restored or same-value forbidden writes are controls, not observations of new production faults. The proposed effect must account for every executed write on every feasible path. |
| Ownership, lifetime, initialized writable extent, bounds, alignment, non-wrap, frame separation and outside preservation | Insufficient evidence | #1744 checks captured alignment/bounds and the configured guards. Neither captured guards nor structural slot separation proves arbitrary callers' frame disjointness or preservation of every byte outside the authorized range. |
| Store-entry values and source/IR/machine return and post-state across all feasible paths | Insufficient evidence | #1744's replay starts with source-derived live-ins. Independently prove the prefix yields those values on every feasible path and compare return, post-state, and ordered effects on that same slice. |
| Adapter machine-language TV and call boundaries | Insufficient evidence for the adapter; unmet for unsupported shapes | #1743 covers direct scalar INTEGER boundaries, not the controlled adapter's complete machine behavior. sret calls, SSE-class calls/incoming slots, indirect calls, indexed `%rsp` and `%rbp`-relative frames remain outside that reference. The F0 sret byte-content/return check is not sret call coverage. |
| Independent bounded caller-memory fold and explicit Int/BV interpretation | Satisfied for the probe; insufficient evidence for native PY02-D05 | #1745 establishes the probe's modular projection and witnesses the overflow difference. It does not discharge an overflow domain or a proved Int-to-BV bridge for the real contract. |
| Native source admission and same-port source/IR/machine comparison for PY02-D05 | Unmet (admission); insufficient evidence (comparison) | Both ports return `source_outside_profile`. Native postcondition checking resolves `sum(k, …)` as an ordinary call and rejects it as `call target outside module`. Removing only the term allows contract extraction, not bundle admission (the ports also lack the required `main`). The Int-only verifier encoding is not a native aggregate encoding. |

**Counterexamples vs. missing evidence.** The skip-first probe mutation
disagrees with the finite sum, and the overflow witnesses show that an
unqualified equality between the exact Int sum and a signed BV64 value
is false. The scale-1/2/4 fallback controls also witness that a fallback
load need not equal a selected array cell. These controls do not refute
the pinned F0 replay, and neither PY02-D05 port reached a native object
comparison. The observed source rejection establishes a profile boundary,
not a semantic counterexample. The missing caller/adapter and same-port
proofs likewise do not establish a failure.

## Deferred scale-1/2/4 array-load binding (former PR2)

#1742's only natural checked input-load site was PY02-D04's direct
base-plus-displacement load, not an indexed scale-1/2/4 array binding.
The fixed-accepted opt-in rechecks did not establish natural reach for
the proposed binding. That is not a claim about excluded objects or other
compiler output. LEA and fallback effective-address checks and synthetic
positive/negative controls are not source array-element coherence.
Treating the free fallback as an array cell would widen admission
without evidence of need or a sound binding rule.

Reopen when a pinned, naturally generated object in an intended
cohort reaches a scale-1/2/4 load that must bind to a source cell.
Record the producer-to-load bytes/decode, the reachable domain and the
exact base/index/displacement-to-cell relation (including alignment,
offset, and non-wrap conditions). Compare with an independent reference
and include both positive binding and wrong-address/free-fallback
controls. Keep any verdict-changing widening in a separate decision
and PR with verifier-policy/cache/proof-hash updates.

## Recommended order to reopen Stage 4

1. **Keep the F0 pins fixed and close the callee gap.** Independently
   prove the store-block live-ins across all feasible paths and compare
   the return, ordered effects and post-state against source and IR;
   include a negative control that changes the live-ins.
2. **Close the controlled caller gap on those same pins.** Validate the
   adapter's own machine code and its caller/callee boundary, including
   sret argument/result and protected storage obligations where reached.
   Cover SSE/indirect calls or excluded frame shapes only if reachable
   in the proposed slice; otherwise document the exclusion and keep
   it fail-closed. Prove ownership/lifetime, bounds, alignment, non-wrap,
   frame disjointness and outside preservation across all feasible
   paths of the specified caller contract before considering a wider
   caller class.
3. **Track PY02-D05 as a separate gate.** Add a bounded native source
   encoding for `sum` without weakening the postcondition, make the
   signed-overflow domain or Int-to-BV bridge explicit, and establish
   source/IR/machine evidence over the same compiled pins. Retain the
   cap/empty/last-element, overflow and skip-first controls, and
   distinguish the probe's empty case from the port's `n >= 1` domain.
4. **Re-measure and record a separate decision.** Use the exact candidate
   build and fail-closed evidence; keep unsupported shapes and solver
   unknowns separate from counterexamples. Reopen only the gate whose
   applicable criteria are all met. Any enablement is a separate
   reviewed change, not a consequence of this record.

## Digest pins

Review heads: [#1742](https://github.com/mumei-lang/mumei/commit/f63d325f67e29dac8b3df4aee4739c6afce688d4),
[#1743](https://github.com/mumei-lang/mumei/commit/62290d201b319c6f24c9e8c637bc921fe3d8fd0f),
[#1744](https://github.com/mumei-lang/mumei/commit/43c411d52f68508dcc3f96dd649597fe13051053),
[#1745](https://github.com/mumei-lang/mumei/commit/2547a161784b14ebb6ac7b9ed985f60d0f48b6be).
These pins identify the inputs to this record, not new runs.

| Input | SHA-256 |
| --- | --- |
| [Stage 3 benchmark](../evidence/machine-tv/2026-12-13-stage3-head-coverage/machine_tv_bench.json) | `389c280b94b6466760bf22e1b7c4e7d90d939336d1a20884e093d61ab1827190` |
| [Stage 3 retained observations](../evidence/machine-tv/2026-12-13-stage3-head-coverage/retained-observations.json.gz) | `c8e7b0446831816e7f28c2425d15e732662b5f54c60ccde323f2c539ba972b03` |
| [Stage 3 controls](../evidence/machine-tv/2026-12-13-stage3-head-coverage/machine-tv-controls.log.gz) | `978524233dcba1284193d8f3cb894ea76cac105b85ad01949f089efa34ef30c1` |
| [Stage 3 manifest](../evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json) | `5d22c3e3a7b1386315574d8399a82aca847ed28d50dc78faeea4c675e5bff797` |
| [Boundary semantics tests](https://github.com/mumei-lang/mumei/blob/62290d201b319c6f24c9e8c637bc921fe3d8fd0f/mumei-emit-llvm/src/machine_tv_independent_semantics_tests.rs) | `8085f5be4bdae87c4998ee3720bf6a855ae6d43f8eae2d34b3f60d22ecf7f672` |
| [Controlled-adapter manifest](../evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md) | `7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb` |
| [Pinned trace tests](https://github.com/mumei-lang/mumei/blob/43c411d52f68508dcc3f96dd649597fe13051053/mumei-emit-llvm/src/machine_tv_pinned_writable_object_trace.rs) | `dae832cbd1c549cb1707c5b632fd38f653c0d19b2efe6fbd1a46594aa55744b9` |
| [Finite fold tests](https://github.com/mumei-lang/mumei/blob/2547a161784b14ebb6ac7b9ed985f60d0f48b6be/mumei-emit-llvm/src/machine_tv_bounded_loop_sum_oracle.rs) | `6f10eb5e5002134d4ebe3d8187923cc1ee460228b43c8974cf4be03a50c7b248` |
| Both controlled `program.o` files | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `PY02-D05/fixed.mm` | `d83fd5793643ee30dd29d0e3b2d126dd8d1b490d434c2c959e1071efb8203ab0` |
| `PY02-D05/buggy.mm` | `2f19fcb1879485e8db1128bd19b44561220a2c5d314952331116e6bcf0e0450f` |
| Hand-assembled fold probe (`OVERTIME_BYTES`) | `873244d72f6e49ce254d4ad3b6b1c91984e50af7e891756d9e75489c5c25e8c4` |

The controlled-adapter manifest carries the individual captured config
and result pins. The Stage 3 manifest and
[measurement report](2026-12-13-machine-tv-stage3-head-coverage.md#digest-pins)
carry the remaining toolchain and per-object/decode pins. The
[fold report](2026-12-13-machine-tv-py02-d05-fold-oracle.md#digest-pins)
identifies the source commit for the two port files. Hash the raw probe
bytes in `OVERTIME_BYTES`, not the Rust source text; the finite fold
test checks this digest as well as both port digests.

From the repository root, re-verify the archived Stage 3 counts and
read a test file directly from its pinned commit:

```sh
python3 scripts/verify_machine_tv_stage3_measurement.py \
  docs/evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json
git show 2547a161784b14ebb6ac7b9ed985f60d0f48b6be:mumei-emit-llvm/src/machine_tv_bounded_loop_sum_oracle.rs | sha256sum
```
