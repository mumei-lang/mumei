# Machine-TV F0-A0 Production Admission Measurement

- **Date**: 2026-12-11
- **Implementation commit measured**: `7546e9029d2588fa224c9ebe7277d188ea486403`; the benchmark-recorded worktree was clean at measurement time. Later commits in the implementation PR add tests/evidence/docs only and are not claimed as the measured binary unless explicitly rebuilt and remeasured.
- **Measured verifier**: `mumei 0.7.4`, binary SHA-256 `141010a95513cd1da428ed86b1aefd8061e4c29fdaf8ae8e7a9816642a508ec2`
- **Demo harness**: `mumei-demo` at `68dcb08be1ee356140aa29cfc9f5ab4f21979762` (`scripts/run_machine_tv_bench.py`, `--jobs 8 --timeout 300`, 0 LLM calls)
- **Toolchain**: `x86_64-pc-linux-gnu`, linked LLVM `17.0.6`, linked Z3 `4.14.1.0`
- **Wall-clock runtime**: `118.455`s for the 71-case default benchmark and `213.320`s for 58 × 2 independent-semantics rechecks on the shared 2-core VM; wall time is provenance, not a performance gate
- **Pre-registration**: [`2026-12-10-machine-tv-f0-production-admission-preregistration.md`](2026-12-10-machine-tv-f0-production-admission-preregistration.md)
- **Predecessor F0 measurement**: [`2026-12-10-machine-tv-f0-qword-store-measurement.md`](2026-12-10-machine-tv-f0-qword-store-measurement.md); its raw artifacts under `docs/evidence/machine-tv/2026-12-10-f0-qword-store/` are immutable and were not overwritten

## 1. Scope and Non-claims

This measurement covers only the pre-registered **F0-A0 admission-local canonicalization** slice: for the F0 scalar-qword callee-side `sret` result-store admission decision, a candidate base may be canonicalized through a chain of 64-bit `bvadd`/`bvsub` terms whose right child is an exact constant-zero bit-vector numeral, with a small depth cap. Copy chains remain ordinary exact-AST copies because qword GPR moves preserve the same bit-vector term.

The neutral arithmetic instruction is **not skipped**. Production and independent semantics execute it normally, including flags. The canonicalizer is not a solver query, not broad Z3 simplification, not path-dependent equality, not arithmetic congruence, and not memory-dependent equality. It does not include identity `leaq`, bitwise identities, cancellation or distribution.

The independent checker now reconstructs a producer-prefix input state only for forms that consume flags; non-flag-consuming forms are checked in their own input state. This checker-side precision change is global rather than F0-A0-specific, but it does not widen any production admission or independent instruction-shape boundary.

Unchanged boundaries:

- independent semantics remains default `disabled`;
- `PY02-D05` remains non-accepted as `source_outside_profile` in both fixed and buggy variants;
- arbitrary caller-memory store lift remains prohibited;
- caller-side `sret`, input-memory, frame memory, result-object loads, vector copies/stores, mixed-class result stores and non-F0 stores are not widened by canonicalization;
- frame-memory divisors and memory-input object semantics remain non-goals;
- controlled adapter evidence remains pinned controlled execution evidence only.

This report does **not** claim correctness, semantic equivalence in general, absence of defects, production acceptance of arbitrary programs, general SysV ABI correctness, arbitrary caller validation, adapter machine-code translation correctness, or universal byte-content correctness.

## 2. Default Benchmark Reproduction

The default-mode outcome counts are unchanged from the F0 measurement:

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

`PY01-D08` and `PY02-D05` remain `source_outside_profile`; `GO02-D01` remains `source/LLVM recheck inconclusive`; the ten fixed-side source-boundary refutations are unchanged in kind.

## 3. Independent-Semantics Recheck Result

Every retained bundle from the 58 accepted fixed cases was rechecked in both modes with the measured implementation binary.

| Mode | Exit 0 | Mismatches | Checked instructions | Unchecked instructions | Functions `checked_all` |
|---|---:|---:|---:|---:|---:|
| `advisory` | **58/58** | **0** | **1173** | **0** | **183/183** |
| `required` | **58/58** | **0** | **1173** | **0** | **183/183** |

The unchecked-reason tables are empty in both modes. These are measurements over the pinned retained cohort only. They are not claims that the implementation is correct or defect-free.

## 4. Production-Admission Provenance

Machine-TV JSON now emits `production_admission` with exact recognition attribution for F0 scalar-qword callee-side result stores. Each store row is grouped by static instruction, displacement, recognition and rewrite-operation shape; `path_occurrences` counts completed-path admissions, so a path-divergent static site can appear once per distinct recognition/operation shape. Across the regenerated natural fixed-accepted cohort, both modes agree exactly:

| Recognition/count | Advisory | Required |
|---|---:|---:|
| grouped admission rows | 8 | 8 |
| distinct static store sites | 8 | 8 |
| direct exact-AST grouped rows | **8** | **8** |
| F0-A0 canonicalized grouped rows | **0** | **0** |
| zero-right rewrites (`bvadd`) | 0 | 0 |
| zero-right rewrites (`bvsub`) | 0 | 0 |
| completed-path store admissions | 40 | 40 |

Thus the natural cohort contains no observed F0-A0 canonicalization firing. This absence is not confused with an inert implementation because the committed synthetic positive fixture fires:

| Synthetic positive fixture | Count |
|---|---:|
| grouped admission rows | 4 |
| distinct static store sites | 4 |
| direct exact-AST grouped rows | 0 |
| F0-A0 canonicalized grouped rows | **4** |
| `bvadd` zero-right rewrites | **4** |
| `bvsub` zero-right rewrites | 0 |
| completed-path store admissions | 4 |

The pinned synthetic bytes rewrite the hidden-pointer register with `addq $0` and store four qwords through that register. The Rust integration test `tests/test_machine_tv_f0a0_provenance.rs` executes the production admission path directly without enabling independent semantics, so a production admission regression cannot be hidden by advisory mode.

The conservative fallback provenance did not change the natural-cohort production counts relative to the previous F0-A0 measurement: direct rows, canonical rows, operation counts and completed-path admissions are unchanged. This is expected because the natural cohort had no canonicalization firing before the fix; it does not prove that no future natural input is affected by the conservative incompleteness documented in section 6.1.

A read-only immediate-operand scan of the 69 retained fixed `program.o` files found no literal zero `add`/`sub` lines. That scan is only a lexical impact-assessment subset; the machine-readable semantic provenance above is the measurement consumer should use for actual canonicalization counts in admitted F0 store bases.

## 5. `store_lift_prohibited` Accounting

There is **no new `store_lift_prohibited` reduction** in this F0-A0 measurement: the regenerated independent artifacts already have zero unchecked instructions and empty unchecked-reason tables, as did the final F0 measurement. The prior eight-occurrence reduction remains confined to the pinned F0 exact-cover result-object stores in `PY03-D01` and `PY03-D06`; this slice does not generalize it to arbitrary caller-memory stores.

## 6. Test Coverage Added in This Slice

Focused tests cover:

- direct exact-AST versus F0-A0 canonicalized provenance attribution;
- `addq $0` and `subq $0` directly on the hidden-pointer register;
- register-source exact-zero right operands (`movq $0` into a GPR, then qword add), pinning semantic rather than lexical-immediate matching;
- nested qword add/sub zero chains interleaved with GPR copy chains, including operation attribution order;
- branch shapes in which one path uses the direct exact-AST base and another uses an F0-A0 rewrite, including both separated stores and post-branch joined static stores;
- grouped-admission-row versus distinct-static-site count semantics at a joined branch;
- depth-cap overflow and nonzero add/sub fail-closed behavior;
- immediate identity forms (`leaq`, `andq`, `orq`, `xorq`) and non-vacuous register identity forms (`orq/andq %rax,%rax` on the base register, zero-register `orq/andq %rbx,%rbx` followed by qword add, and `xorq %rbx,%rbx`) receiving no F0-A0 rewrite;
- explicit pinning that bitwise BV xor/or/and forms are not exact-zero right operands for the canonicalizer, plus the production `xorq %rbx,%rbx` outcome, with no bitwise cancellation rewrite;
- memory-source zero arithmetic, including reviewed frame-backed `movq $0,(%rsp); addq/subq (%rsp),%rax` probes, plus non-vacuous hidden-pointer+0 copy-propagation and memory-roundtrip positive-control shapes failing closed, with marker-cleared controls showing those shapes would otherwise canonicalize;
- narrow `addl`/`subl`, memory-source arithmetic through the result-object base, wrong base registers, indexed stores, memory-destination zero arithmetic, non-GPR/XMM/MMX `movq` forms and vector stores failing closed;
- mixed-class result stores not being widened, including no provenance leakage into that lane;
- caller-side `sret`, input-memory and shared exact helper lanes remaining exact-AST-only;
- zero-rewritten result-object reads remaining fail-closed in the independent lane;
- flag consumers after neutral zero add checking on every path, producer flag tampering, and later `je` consumer-side exposure of tampered flags;
- simulated production over-admission of a nonzero rewrite being unchecked/rejected by the independent checker rather than accepted;
- default disabled output containing the machine-readable production-admission schema with zero stores for a non-F0 leaf function;
- pinned synthetic positive firing without independent-semantics enablement.

## 6.1. Provenance and Count Semantics

`production_admission.stores` is a list of **grouped admission rows**, not a list of unique static store sites. Rows are grouped by `(function, instruction_offset, instruction, displacement, recognition, rewrite_operations)`. Therefore, when direct and canonicalized branch paths rejoin before the same static store, that one static site contributes two rows. The v1 schema makes this explicit in `count_semantics.stores = grouped_admission_rows_not_unique_static_store_sites` and adds `counts.distinct_static_store_site_count`; legacy `counts.store_count` remains the grouped-row count and must not be read as a unique static-site count.

`zero_right_rewrite_count`, `bvadd_zero_right_rewrite_count` and `bvsub_zero_right_rewrite_count` count rewrite attributions on grouped rows. They are not path-multiplicity-weighted counts; `path_occurrence_count` is the separate completed-path admission count. `count_semantics.rewrite_operations = row_attributions_not_path_occurrences` pins that interpretation. The production unit test `f0a0_joined_branch_rows_are_grouped_admission_rows_not_unique_sites` pins eight grouped rows but only four distinct static sites; `production_admission_counts_distinguish_rows_from_static_sites` pins the same distinction in the emitted JSON counts for the joined direct/canonical branch shape. The verifier rejects duplicate fully grouped rows, count-semantics mutation and distinct-static-site count mutation.

F0-A0 also carries conservative per-register provenance for the fallback only. Memory loads and memory-source arithmetic make the current register value opaque to canonicalization; qword copies propagate that opacity, and memory roundtrips cannot launder it. Direct exact-AST admission deliberately does not consult this marker. The v1 JSON surface states this limitation in `fallback_provenance.memory_source_arithmetic`, `fallback_provenance.memory_loads` and `fallback_provenance.direct_exact_ast`. This is stricter than necessary: for example, a clean base loaded from memory and then rewritten by an immediate zero add is also blocked. The incompleteness is acceptable for this slice because it preserves the prohibition on memory-dependent equality without weakening the direct lane. Natural-cohort impact is reported in section 4.

## 6.2. Section-8 Conformance Matrix

### 8.1 positive requirements

| Pre-registration item | Committed test / artifact |
|---|---|
| direct exact-AST baseline and exact-once qword stores | `f0a0_direct_and_exact_right_zero_admissions_are_distinguished`; pinned synthetic fixture |
| `addq $0` on hidden-pointer register | `f0a0_direct_and_exact_right_zero_admissions_are_distinguished`; `tests/test_machine_tv_f0a0_provenance.rs` |
| `subq $0` on hidden-pointer register | `f0a0_direct_and_exact_right_zero_admissions_are_distinguished` |
| repeated add/sub zero chain interleaved with qword GPR copies | `f0a0_register_source_zero_and_nested_chain_are_semantic_not_lexical` |
| register-source exact constant zero, semantic rather than lexical immediate matching | `f0a0_register_source_zero_and_nested_chain_are_semantic_not_lexical` |
| direct hidden-pointer zero rewrite without requiring a prior copy | `f0a0_direct_and_exact_right_zero_admissions_are_distinguished` |
| one branch side direct exact-AST, other side F0-A0 rewrite, both exact-cover | production provenance: `f0a0_branch_direct_and_canonical_admissions_keep_path_provenance_distinct`; independent required mode: `f0a0_branch_mixed_direct_and_zero_rewrite_exact_coverage_is_checked_in_required_mode` |
| joined branch static-store row semantics | `f0a0_joined_branch_rows_are_grouped_admission_rows_not_unique_sites`; independent positive `f0a0_joined_branch_direct_and_canonical_paths_are_checked_in_required_mode` |
| multiple returns / path-sensitive coverage | `f0_exact_coverage_is_checked_independently_at_multiple_returns` |
| neutral instruction still executes flags on every path | `f0a0_neutral_add_still_drives_flag_consumers_on_every_path` |

### 8.2 negative requirements

| Negative control | Committed test |
|---|---|
| nonzero add/sub right operand | `f0a0_depth_cap_and_excluded_identity_forms_fail_closed` |
| depth cap and unrecognized shape | `f0a0_depth_cap_and_excluded_identity_forms_fail_closed` |
| identity `leaq` and immediate `andq/orq/xorq` forms | `f0a0_depth_cap_and_excluded_identity_forms_fail_closed` |
| register `orq/andq` identity forms on the base register and zero-register `orq/andq/xorq` forms followed by qword add | `f0a0_register_identity_forms_and_xor_representation_are_not_rewrites` — pins the observed bitwise terms at the first store and their non-canonicalization |
| xor-register representation pin / no bitwise cancellation | `f0a0_register_identity_forms_and_xor_representation_are_not_rewrites` (`OutsideProfile("unsupported_instruction")` pinned) |
| narrow arithmetic | `addl`/`subl` cases in `f0a0_width_memory_wrong_base_and_vector_lanes_fail_closed` |
| memory-source arithmetic through result-object base | `addq (%rax),%rax` in `f0a0_width_memory_wrong_base_and_vector_lanes_fail_closed` |
| frame-backed memory-source exact zero `addq`/`subq` arithmetic | `f0a0_memory_source_zero_copy_and_roundtrip_provenance_fail_closed` |
| copy-propagated memory-arithmetic provenance | `f0a0_memory_source_zero_copy_and_roundtrip_provenance_fail_closed` — uses a non-vacuous hidden-pointer+0 candidate, not concrete zero+0; a marker-cleared control canonically admits the same observed candidate |
| memory-roundtrip provenance laundering | `f0a0_memory_source_zero_copy_and_roundtrip_provenance_fail_closed` — store/reload of the non-vacuous hidden-pointer+0 candidate; a marker-cleared control canonically admits the same observed candidate |
| memory-destination zero arithmetic | production `f0a0_indexed_memory_destination_and_non_gpr_movq_forms_fail_closed`; independent `f0a0_indexed_memory_destination_and_non_gpr_store_shapes_fail_closed_independent_lane` |
| indexed result-object store | same indexed cases in the two tests above |
| non-GPR/XMM/MMX `movq` forms | same non-GPR cases in the two tests above |
| wrong base / non-result-object base | `f0a0_width_memory_wrong_base_and_vector_lanes_fail_closed`; `f0_object_read_wrong_base_wrong_return_and_path_dependent_write_fail_closed` |
| vector/wide stores | `movups` case in `f0a0_width_memory_wrong_base_and_vector_lanes_fail_closed` |
| missing store | `f0_missing_duplicate_wrong_width_and_wrong_displacement_fail_closed` |
| duplicate store | `f0_missing_duplicate_wrong_width_and_wrong_displacement_fail_closed` plus producer-count duplication tamper in `f0_tampered_producer_store_fields_are_exposed_as_mismatches` |
| wrong displacement / unaligned / out-of-range | aligned wrong displacement `movq %r8,16(%rax)`, unaligned `movq %rsi,4(%rax)` and out-of-range `movq %rsi,32(%rax)` in `f0_missing_duplicate_wrong_width_and_wrong_displacement_fail_closed` |
| narrow store | `movl %esi,24(%rax)` in `f0_missing_duplicate_wrong_width_and_wrong_displacement_fail_closed` |
| immediate non-copy qword store shape | `movq $0,24(%rax)` in `f0_missing_duplicate_wrong_width_and_wrong_displacement_fail_closed` |
| result-object reads before/after writes | `f0_object_read_wrong_base_wrong_return_and_path_dependent_write_fail_closed`; zero-rewrite specific `f0a0_zero_rewritten_result_object_reads_remain_fail_closed` |
| calls / tail calls / missing return | `f0_direct_calls_fail_closed_even_when_the_lifter_can_model_the_call`; `f0_tail_calls_are_treated_as_calls_and_fail_closed`; `f0_tail_call_exit_without_store_or_retq_fails_closed`; `f0_missing_return_fallthrough_fails_closed` |
| mixed-class result stores | `f0a0_canonicalization_does_not_expand_mixed_class_result_stores` |

### 8.3 adversarial requirements

| Adversarial control | Committed test |
|---|---|
| tampered stored byte value | `f0_tampered_producer_store_fields_are_exposed_as_mismatches` |
| tampered displacement | `f0_tampered_producer_store_fields_are_exposed_as_mismatches` |
| dropped or duplicated production store count | same test, separate drop and duplication injections |
| producer flag tampering at the zero-add instruction | `f0a0_tampered_neutral_add_flags_are_rejected` |
| producer-output flag corruption exposed at a later flag-preserving `je` consumer | `f0a0_tampered_zero_add_flags_are_exposed_at_later_branch_consumer` — corrupts consumer-visible post-`je` flags; because `je` preserves flags, this is the producer-output flag state observed by the consumer, not merely the producer instruction mismatch |
| simulated production over-admission of a nonzero rewrite | `f0a0_simulated_nonzero_rewrite_overadmission_is_not_accepted` — injects a nonzero base at the boundary-before observer and requires fail-closed unchecked/required rejection rather than acceptance |

### 8.4 integration/mode requirements

| Integration requirement | Committed test / artifact |
|---|---|
| canonicalized positive accepted in required mode | `f0a0_branch_mixed_direct_and_zero_rewrite_exact_coverage_is_checked_in_required_mode`; `f0a0_joined_branch_direct_and_canonical_paths_are_checked_in_required_mode` |
| negative required-mode rejection | `f0a0_zero_rewritten_result_object_reads_remain_fail_closed`; indexed/memory/non-GPR independent negative test |
| advisory remains non-blocking for unchecked negative shapes | advisory assertion in `f0a0_zero_rewritten_result_object_reads_remain_fail_closed` |
| default independent semantics remains disabled | `recheck_machine_tv_independent_semantics_is_opt_in_and_fails_closed` |
| production admission regression cannot hide behind advisory mode | `tests/test_machine_tv_f0a0_provenance.rs` runs production admission without independent semantics |
| object acceptance vocabulary unchanged | `recheck_machine_tv_mixed_class_integer_overflow_result_uses_sret_suffix` plus contract-vocabulary CI lane |
| verifier validates schema/count semantics and synthetic firing | `tests/test_native_sret_runtime_evidence_schema.py` F0-A0 verifier tests |

### Lane non-propagation matrix

| Lane that must not be widened | Evidence |
|---|---|
| caller-side `sret` loads/stores | exact helper pin and zero add/sub rejection in `f0a0_canonicalization_does_not_expand_caller_side_sret_or_array_input_lanes` |
| input-memory / array input lanes | zero-rewritten array input load remains non-equivalent in `f0a0_canonicalization_does_not_expand_caller_side_sret_or_array_input_lanes` |
| frame memory | frame baseline `frame_stack_spill_slots_reload_recorded_values`; structurally, scalar `sret` admission excludes `%rsp` bases and the canonicalizer is invoked only from that admission |
| result-object loads | `f0a0_zero_rewritten_result_object_reads_remain_fail_closed`; shared exact-helper pin in `f0a0_canonicalization_does_not_expand_caller_side_sret_or_array_input_lanes` |
| vector copies/stores | `movups` negative in `f0a0_width_memory_wrong_base_and_vector_lanes_fail_closed`; shared exact-helper pin |
| mixed-class result stores | `f0a0_canonicalization_does_not_expand_mixed_class_result_stores`; shared exact-helper pin |
| non-F0 stores | wrong-base/non-result-object negatives in `f0a0_width_memory_wrong_base_and_vector_lanes_fail_closed` and `f0_object_read_wrong_base_wrong_return_and_path_dependent_write_fail_closed` |

## 7. Consumer Re-verification

The regenerated raw artifacts, synthetic positive fixture and successor manifest are committed under `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/`. Re-run:

```bash
python3 scripts/verify_machine_tv_f0_measurement.py docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json
```

At evidence generation time this printed `F0 measurement evidence verified`.

The verifier uses strict JSON parsing, recomputes artifact SHA-256 pins, checks benchmark/independent digest binding, validates case-ID uniqueness and exact fixed-accepted cohort membership, cross-checks case/build/stdout bindings, recomputes benchmark and independent aggregate tables, validates exact production-admission key sets/schema constants/enums/count consistency/direct-vs-canonical exclusivity/advisory-required equality, cross-checks the manifest measured-binary commit/dirty/hash identity against the benchmark and independent artifacts, validates pinned synthetic-positive firing, and compares all expected counts with the committed bytes.

Verifier negative tests cover production key-set mutation, direct/canonical exclusivity mutation, count mutation, count-semantics mutation, fallback-provenance mutation, distinct-static-site count mutation, duplicate fully grouped admission rows, advisory/required provenance split, invalid synthetic operation enum and an inert synthetic positive. Earlier cohort, digest and build-binding negative tests remain in force.

The verifier does not authenticate the producer, reconstruct the measured binary, re-execute the benchmark, re-run Z3, decode machine semantics itself, or prove that the synthetic fixture bytes implement the source text. The Rust integration test pins implementation behavior for that fixture, but measurement provenance remains producer-generated runtime evidence rather than an independent semantic proof.

## 8. Digest Pins

| Artifact | SHA-256 |
|---|---|
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/machine_tv_bench.json` | `d4bdbda4577ee27560faac73b6a5d93a710d9f3484072dc6606ac0a6368eb8fe` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/f0a0_independent_semantics.json` | `df72a9c69de3da86479d1d62e91e232b7814cc2a08ec210f592038a6971f32b8` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/synthetic_positive_f0a0.json` | `954e0a8d8c5e864d5dac59edbb1fe729eca012e633649a76f7dbde57ba33df1e` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json` | `9c579e87cd31e14b1f8d4e46bb9ceb1bf50eebb5865d4b154e63f4d1344c8161` |
| measured `target/debug/mumei` binary (not committed) | `141010a95513cd1da428ed86b1aefd8061e4c29fdaf8ae8e7a9816642a508ec2` |
| immutable predecessor benchmark artifact | `e160ebd82953b042000491479b855dfb4746f492ca8977614598af2f46e1789b` |
| immutable predecessor independent artifact | `d052a02e9f5f21fdd788ccf6e60ab570dc1bd50045d70108d71e8fe7fed9860e` |

## 9. Residual Limits

1. Only F0-A0 exact-right-zero qword add/sub canonicalization is implemented. Broader arithmetic identities, solver-based equality, path-dependent equality, identity `leaq`, bitwise identities, cancellation, distribution and memory-dependent equality remain outside.
2. The natural benchmark cohort had zero canonicalization firings; synthetic firing proves the path is not inert but is not evidence that compiler-generated natural code will use the fragment.
3. Exact coverage is still evaluated over production-lifter enumerated paths; the independent reference does not re-explore control flow or reconstruct dropped paths.
4. Post-return caller reads, object escape/reuse, caller-side lifetime, concurrency, signals, debugger mutation and arbitrary caller behavior remain outside.
5. `GO02-D01` remains inconclusive for the pre-existing solver-hardness reason.
