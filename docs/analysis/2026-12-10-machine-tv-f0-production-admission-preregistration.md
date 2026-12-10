# Machine-TV F0 Production Admission Incompleteness Pre-registration

- **Date**: 2026-12-10
- **Status**: pre-registration / design only; no implementation is included
- **Base**: `develop` after `mumei#1734` (`42283ed0`)
- **Prior boundaries**: [sret byte-content pre-registration](2026-12-10-machine-tv-sret-byte-content-preregistration.md), [F0 measurement](2026-12-10-machine-tv-f0-qword-store-measurement.md), [independent semantics coverage](../MACHINE_TV_INDEPENDENT_SEMANTICS.md)

## 1. Decision requested

This document pre-registers a narrow future implementation slice for the first residual blocker in the F0 measurement report: production admission incompleteness. It does **not** implement that slice.

The problem is not the independent F0 proof itself. The independent reference already proves store-base equality semantically. The blocker is earlier: the production lifter does not create its abstract `sret_stores` entry unless the store base register carries the exact same Z3 AST as the entry hidden pointer. A semantically equal rewrite such as `addq $0, %rax` therefore fails closed before the independent proof can evaluate it.

The recommended future slice is intentionally small:

> admit only copy-preserving qword register chains plus qword additions/subtractions whose right operand is the exact constant-zero bit-vector term as production-admission rewrites for callee-side memory-class result stores, while leaving the semantic correctness proof in the independent reference. Typical instances are `addq $0, %r64` and `subq $0, %r64`.

The neutral-arithmetic instruction is never skipped. It is executed normally, including flags; only the register-value representation used for the narrow store-base admission decision may be canonicalized. Broad Z3 simplification, solver-based production base equality, general path-dependent equality and arbitrary arithmetic congruence are explicitly not the first slice.

No general arithmetic congruence, memory-dependent equivalence, caller-memory store lift, frame-memory divisor, memory-input object lane, or caller-side `sret` expansion is proposed.

## 2. Current exact-AST dependency points

The read-only code inspection below is the classification evidence for this design. No benchmark was rerun and no raw artifact was regenerated.

### 2.1 Hidden-pointer seed

In `mumei-emit-llvm/src/machine_tv.rs`, `lift_inner` seeds the callee-side memory-class result pointer as the entry `%rdi` bit-vector:

- `sret_result_leaf_count(model)` decides whether the result is memory-class;
- `sret_pointer` is `registers[7].clone()` when that predicate is present;
- INTEGER argument allocation then starts one register later.

The nearby comment is explicit: `movq %rdi, %rax` preserves the same AST and is therefore recognized later. Copy chains are already inside the exact-AST fragment.

### 2.2 Callee-side result-store recognition

`sret_memory_offset` in `machine_tv.rs` is the production admission helper. It accepts only an `N(%reg)` form with:

- a 64-bit base register other than `%rsp`;
- no index in the operand shape it can parse;
- nonnegative qword-aligned constant displacement;
- `state.registers[register_index].get_z3_ast() == sret_pointer.get_z3_ast()`.

The final condition is exact Z3 AST identity, not semantic equality. It is the direct source of the incompleteness.

### 2.3 Store dispatch and failure shape

The `movq` memory-destination arm of the production lifter first calls `sret_memory_offset`. Only when the returned offset is inside the result-object extent does it call `lift_sret_store`, which records `(offset, value)` in `state.sret_stores`.

If exact-AST recognition fails, the same operand is instead tried against the other memory profiles: caller-side `sret_call_memory_offset`, incoming stack-argument storage, allocated frame memory, ordinary stack storage when `%rsp` has a nonzero offset, and finally legacy frame/red-zone memory. For a typical rewritten base such as `movq %rdi, %rax; addq $0, %rax; movq %rsi, (%rax)`, none of those profiles applies: the base is not `%rsp`, is not a caller-side `sret` buffer pointer under the exact-AST rule, and the read-only input-memory lane does not admit stores. Production therefore returns an outside-profile outcome rather than recording an abstract result-object store.

The existing focused regression `f0_semantic_base_copy_chain_and_memory_input_read_boundaries_hold` pins this behavior: the zero-adjusted base currently surfaces as `lifter_rejected_function` in the independent report. That test was re-run without changing code or evidence for this assessment and passed.

### 2.4 Independent checker is not the blocker

The independent checker classifies a qword store to an exact leaf displacement as `Op::SretStore` from instruction shape only. Whole-function lifting, control-flow traversal and path/state observation still come from the production lifter observer boundary; the independent reference does not independently re-enumerate paths. For each observed transition, `machine_tv_independent_boundary_semantics.rs` then:

- independently re-evaluates the before-state register value under the independent semantics;
- constructs `before.registers[memory.base] == seeds[RDI]`;
- requires the source/path assumptions to imply that equality;
- compares production store displacement, count, and byte-decoded stored value;
- checks exact-once per-path coverage and `%rax == P` at every return.

Thus the independent reference already has the correct transition-level semantic responsibility. It cannot run for the rewritten case only because production never produces the abstract store transition to compare. The residual lifter-observed path-enumeration dependency is unchanged and is not claimed as independent whole-function execution.

### 2.5 Related exact-AST uses outside this slice

Two other exact-AST recognition rules exist in `machine_tv.rs`:

- `sret_call_memory_offset` recognizes caller-side `sret` buffer pointers;
- input-memory array recognition compares an operand base against the array-parameter pointer seed.

Neither is part of this design. A future implementation must not broaden them as a side effect. In particular, a global production normalization of register values would be an out-of-scope semantic expansion because it could affect those lanes.

### 2.6 F0 is narrower than all production `sret` memory traffic

The production `sret_memory_offset` helper is shared by scalar stores, scalar loads and 128-bit vector copies, and the production memory-class result model also covers mixed-class results with `f64` leaves. F0 is narrower: qword-only leaves, scalar aligned qword stores, no result-object reads and no vector copies.

Consequently a zero-identity admission fallback must **not** be added unconditionally to the shared helper. If it were, a rewritten base could newly admit mixed-class stores, result-object loads or vector copies even though all three remain outside F0. The future implementation must confine F0-A0 to scalar qword result-store admission in a qword-only memory-class result lane, or stop.

## 3. Minimal admitted rewrite system: F0-A0

The future production admission fragment is named **F0-A0** here to avoid implying general arithmetic equality support.

### 3.1 Admitted forms

F0-A0 consists only of:

1. GPR register-to-register qword copies already modeled as exact value copies (`movq %r64, %r64`);
2. qword addition whose right operand is the exact 64-bit constant-zero bit-vector term, typically `addq $0, %r64`;
3. qword subtraction whose right operand is the exact 64-bit constant-zero bit-vector term, typically `subq $0, %r64`;
4. finite compositions of the above through GPR qword register copies.

F0-A0 is intentionally a **semantic right-zero fragment**, not a lexical immediate-only fragment. Here “right operand” means the right side of the `bvadd`/`bvsub` bit-vector term — the x86 source operand — not the left-hand text position in AT&T assembly. The production lifter represents immediate and register source operands as bit-vector terms and does not retain enough provenance in the stored register value to distinguish `addq $0, %rax` from `movq $0, %rbx; addq %rbx, %rax`. Requiring that distinction would need additional provenance plumbing across the production state. The implemented recognition is therefore defined at the semantic fragment boundary: the right operand must already be the exact constant-zero term; the implementation must not invoke a solver query or broad simplification to establish zeroness. This does not admit nonzero arithmetic, cancellation, distribution, memory-dependent equality, or general arithmetic congruence.

The only value identity used is the unconditional modulo-`2^64` identity:

```text
x + 0 = x
x - 0 = x
```

at exactly 64 bits.

### 3.2 Excluded forms

The following are not part of F0-A0 and must remain fail-closed:

- `addl $0` / `subl $0` and every narrower form, because 32-bit register writes alter upper bits and flags width;
- nonzero addition/subtraction, multiplication, division, shifts, rotates, bitwise identities, cancellation, distribution, or any arithmetic congruence beyond the two exact constant-zero qword identities;
- memory-source or memory-destination arithmetic;
- indexed, RIP-relative, negative, unaligned, wrapping, or otherwise expanded address forms;
- vector/SSE/mixed-width stores or loads;
- `leaq` no-op forms, `xorq $0`, `orq %r,%r`, `andq %r,%r`, and other possible identities as canonicalization rewrite rules unless separately pre-registered; prior unrelated instructions are still executed normally and are never skipped, but they are not themselves rewrite rules;
- path-dependent assumptions such as inferring equality from a branch condition;
- equality that depends on input memory, result-object memory, caller memory, or external calls;
- caller-side `sret` buffers, memory-input object recognition, frame-memory divisors, and arbitrary caller-memory stores.

### 3.3 Why copy chains are listed but are not new semantic surface

Copy chains already preserve exact AST identity in the production lifter. They are included in F0-A0 only to define complete compositions such as:

```text
movq %rdi, %r9
addq $0, %r9
movq %r9, %rax
movq %rsi, (%rax)
```

The actual reduction in incompleteness comes from the two qword zero identities.

## 4. Recommended design: scoped constant-neutral canonicalization

The first candidate is a constant-neutral arithmetic-identity slice, not a general solver-based base-equality analysis. The implementation must never skip the `addq`/`subq` instruction: production and the independent reference still execute it, including flags. Only the register-value representation used for F0 store-base recognition may be canonicalized under the two unconditional qword identities.

### 4.1 Candidate representation canonicalization

Conceptually:

```text
canonical_f0a0_base(value):
    if value is the 64-bit bit-vector term (x + 0):
        return canonical_f0a0_base(x)
    if value is the 64-bit bit-vector term (x - 0):
        return canonical_f0a0_base(x)
    return value
```

The canonicalized candidate may be used only by the scalar qword callee-side result-store admission path in a qword-only memory-class result lane. It must not be used for input-memory arrays, caller-side `sret` buffers, frame memory, result-object loads, vector copies, mixed-class results, or any other exact-AST lane.

Implementation may thread a precomputed scalar-store admission decision/offset into the store recorder rather than changing the shared `sret_memory_offset` helper. Either implementation shape is acceptable only if all non-F0 uses retain today's exact-AST behavior.

The canonicalizer itself should inspect the existing bit-vector AST shape directly: only a 64-bit `bvadd`/`bvsub` whose right operand is the exact constant-zero bit-vector term may be rewritten, with a small recursion/depth cap and no broad `simplify` call. A cap overflow is conservative incompleteness, not an error proof. If the term shape is not recognized — including because Z3 has already simplified it or represents it differently — admission remains fail-closed. Exact-AST equality still covers the already-canonical case. The recognizer must not reconstruct lexical immediate provenance or query a solver; it only pattern-matches the constant-zero term already present in the lifter-produced representation.

This is still an admission heuristic, not the correctness proof. Failure to recognize a canonical form is fail-closed incompleteness, not unsoundness.

### 4.2 Placement evaluation: register normalization versus admission-local use

Two placements were considered:

1. **Production register-value normalization**: when production evaluates `addq $0` or `subq $0`, store the original operand BV rather than the structurally redundant sum/difference, while still computing flags from the real instruction. This is the cleanest representation-level design because it does not skip the instruction and makes later copies carry the canonical value naturally.
2. **Admission-local candidate canonicalization**: keep production register values unchanged and canonicalize only the candidate base value inside scalar qword F0 store recognition.

The first placement is acceptable only if the implementation can prevent incidental expansion of the other exact-AST consumers identified in section 2.5 and of vector/load/mixed-class `sret` traffic identified in section 2.6. A completely global normalization is not pre-registered here because it can broaden those lanes without additional provenance plumbing. If a future prototype can scope normalization to the qword-only F0 function lane and prove non-expansion with tests, it may be preferred for simplicity.

Until that is demonstrated, the recommended implementation shape is the second, more conservative admission-local canonicalization. It canonicalizes the candidate register-value representation for F0 recognition without rewriting or skipping the instruction and without changing unrelated exact-AST lanes. This is a lane-containment choice, not a claim that representation-level normalization is mathematically invalid.

### 4.3 Z3 simplification and solver equality are not the first slice

Calling Z3 `simplify` broadly over register values or using a production solver query for “is this base equal to `P`?” are both outside the first candidate:

- broad simplification has performance and provenance risk because Z3 chooses the normalization rules and resulting AST shape;
- solver admission duplicates the independent checker's role and invites scope creep toward arbitrary arithmetic congruence;
- path-dependent equality would require careful assumption plumbing and is explicitly non-target.

If a later amendment uses Z3 simplification at all, it must name the exact call sites, bound the input fragment, measure solver/canonicalization cost, preserve provenance sufficient to explain the rewrite, and fail closed on timeout, unknown or unrecognized output. General solver-based base equality, path-dependent equality and arbitrary arithmetic equivalence remain non-goals of this slice.

Production may use only the decidable F0-A0 rewrite identities. The independent reference remains the semantic proof.

## 5. Responsibility separation

### 5.1 Production lifter

Production responsibilities are limited to:

1. executing every instruction with correct register, flags, memory and control-flow effects;
2. recognizing the pre-registered F0-A0 base form only for scalar qword stores in the qword-only callee-side memory-class result lane;
3. recording the abstract `(leaf displacement, stored qword value)` transition only when the existing qword-only object shape is satisfied;
4. failing closed when recognition is absent or ambiguous.

Production must not claim semantic correctness merely because canonicalization fired. It must also not bypass flags: zero addition/subtraction still writes flags, and those effects must be modeled exactly as they are today within the Machine-TV modeled-flag fragment. This is not a claim about unmodeled architectural flags such as AF/PF.

### 5.2 Independent reference

The independent reference remains responsible for:

1. recomputing each observed instruction transition from independent hidden-pointer seeds, while whole-function lifting and path enumeration remain lifter-observed rather than independently re-executed;
2. evaluating the actual pre-store base value after any zero-add/copy chain;
3. proving `base == P` under source and path assumptions;
4. checking exact-once leaf coverage on every feasible path;
5. comparing byte-decoded stored values and production store metadata;
6. checking `%rax == P` and all other return obligations;
7. treating SAT, unknown, missing observations, duplicate writes, reads, calls, tail calls and missing returns as unchecked/fail-closed.

### 5.3 Z3 proof obligations

Z3 obligations are not discharged by production canonicalization. The future implementation must preserve the existing obligations, including:

- per-store semantic base equality;
- exact byte-value equality after little-endian byte decoding;
- exact path coverage at every return;
- return-pointer equality;
- negative-control mismatch detection for tampered production values, displacements and store counts.

If a proof is SAT or unknown, the form is unchecked. No advisory/default behavior changes.

## 6. Interaction with flags, width, LLVM and paths

### 6.1 Flags

`addq $0` and `subq $0` are not no-ops architecturally because they write flags. F0-A0 canonicalization may be used only when comparing a later store base. It must not remove the instruction, skip production flag updates, skip independent flag evaluation, or make a flag consumer exact merely because the value identity holds. “Exactly” here means exact preservation of the flags and flag fragment Machine-TV models today, not a new completeness claim for AF/PF or every architectural x86 flag.

Required future tests must include a flag consumer after a zero-add chain, and adversarial flag-state tampering must remain observable.

### 6.2 Width

Only qword forms are included. A 32-bit write zero-extends into the full register and has different flag width/upper-bit behavior. Width mismatch remains outside.

### 6.3 LLVM optimization

Optimized LLVM often eliminates constant-neutral arithmetic, so this slice is primarily robustness/incompleteness reduction rather than a claim that the current benchmark distribution requires it. As a local read-only impact scan, the 58 fixed-accepted cases in the pinned F0 benchmark artifact were checked through their retained `native-bundle.json` build IDs and embedded object SHA-256 fields; all 58 local object files matched those digest bindings, and an `objdump` scan found zero literal-zero `add`/`sub` immediate instructions. Even if accurate, that immediate-only scan does not measure register-source exact-zero occurrences and therefore does not estimate the full semantic F0-A0 fragment. The object bytes, scan script and scan output are not committed consumer-verifiable evidence, so this is only a producer-local impact observation. It is not fresh measurement, not semantic evidence, not a committed raw artifact, and not a basis for skipping regeneration or for any endpoint claim. Vectorization, unoptimized frame traffic, mixed-width lowering and memory-copy lowering remain outside F0.

### 6.4 Path sensitivity

Canonicalization is unconditional and path-independent, but exact coverage remains path-sensitive. A rewrite appearing on only one branch is acceptable only if each feasible path independently satisfies exact-once coverage and store-base equality. Branch-joined copy chains, multiple returns and path-dependent missing-write negatives remain mandatory.

The implementation must not use `path_edges` or control-flow lineage as a proof of semantic equality. Lineage is only coverage bookkeeping.

## 7. Fail-closed conditions for the future implementation

The future implementation is out-of-scope/fail-closed if any of the following occurs:

- canonicalization would affect input-memory arrays, caller-side `sret` buffers, frame memory, mixed-class results, result-object loads, vector copies, or non-F0 stores;
- the base proof requires anything beyond the registered zero-add/copy-chain fragment in production admission;
- canonicalized recognition cannot be confined to scalar qword callee-side result-store admission;
- flags cannot be preserved exactly within the modeled Machine-TV flag fragment while canonicalizing only the admission comparison;
- the independent checker cannot re-prove base equality without production helper results;
- a test shows a nonzero rewrite, wrong-width rewrite or memory-dependent rewrite being admitted;
- implementation would change default `disabled` behavior or make `required` implicit;
- implementation would admit `PY02-D05` or arbitrary caller-memory store lifting.

If those cannot be satisfied, the implementation PR must stop rather than weakening this pre-registration.

## 8. Required future tests

This section is binding for the implementation PR.

### 8.1 Positive structural tests

At minimum:

1. existing direct/copy-chain F0 positives remain checked;
2. `addq $0` between the hidden-pointer copy and each store is checked;
3. `subq $0` is checked;
4. repeated zero identities interleaved with copy chains are checked;
5. a zero rewrite directly on the hidden-pointer register without an intervening copy is checked;
6. a register-source exact-zero right operand such as `movq $0, %rbx; addq %rbx, %rax` is checked, fixing the semantic right-zero boundary;
7. a branch where one side uses direct base and the other uses an F0-A0 rewrite is checked when both sides exactly cover the object;
8. multiple returns remain checked only when every path has exact coverage.

### 8.2 Negative structural tests

At minimum:

1. `addq $1`, `subq $1` and other nonzero rewrites remain outside;
2. `addl $0` / `subl $0` remain outside;
3. overwritten or wrong base registers remain outside;
4. missing, duplicate, wrong-displacement, unaligned, out-of-range, indexed, narrow, wide and vector stores remain outside;
5. result-object reads, input-memory reads, calls, tail calls and missing `retq` remain outside;
6. a store through a non-result-object base still fails closed even if that base has a zero-add rewrite;
7. caller-side `sret` and input-memory exact-AST lanes are not broadened;
8. qword-only result-object loads, vector copies and mixed-class result stores with zero-rewritten bases are not newly admitted by canonicalization; their existing exact-AST behavior is unchanged and they do not become part of F0;
9. canonicalizer depth-cap overflow and unrecognized/non-canonical term shapes remain fail-closed;
10. memory-source/memory-destination zero arithmetic and non-GPR/XMM `movq` forms remain outside;
11. identity forms excluded as rewrite rules — including no-op `leaq`, `xorq $0`, `orq %r,%r`, `andq %r,%r` and other bitwise identities — receive no F0-A0 canonicalization; in particular `xorq %rbx,%rbx` followed by `addq %rbx,%rax` must remain outside unless the right operand is already the exact constant-zero bit-vector term under the pinned lifter representation, in which case the test must pin that representation explicitly rather than treating bitwise cancellation as an admitted rewrite rule.

### 8.3 Adversarial independence tests

At minimum:

1. tampered production stored byte value is still a mismatch;
2. tampered production displacement is still a mismatch;
3. dropped/duplicated production store count is still exposed;
4. a simulated production over-admission of a nonzero rewrite is not accepted by the independent checker;
5. exact-AST coincidence remains neither necessary nor sufficient for correctness: independent semantic equality is required;
6. flag-state tampering after zero-add is exposed when a later consumer observes flags.

### 8.4 Integration tests

At minimum:

1. advisory mode remains opt-in and non-blocking;
2. required mode accepts only the exact admitted positive shapes;
3. required mode rejects negative shapes fail-closed;
4. default independent-semantics mode remains `disabled`; default-mode output still contains no independent-semantics run, and existing pinned disabled-mode fixtures remain unchanged. Production Machine-TV admission of new synthetic F0-A0-positive shapes may change because that is the purpose of the slice;
5. production Machine-TV admission of the exact positive shape is tested separately from the optional independent checker, so a production regression is not masked by advisory mode;
6. object-acceptance naming/contract vocabulary from `mumei#1733` remains unchanged.

## 9. Measurement plan for the future implementation

No benchmark execution or artifact regeneration is part of this pre-registration PR.

Because the future implementation changes production admission code, the existing #1734 raw artifacts remain pinned to their measured implementation commits and must not be presented as measurements of the new implementation. The implementation PR must:

1. first assess, read-only, whether retained pinned fixed-accepted objects contain constant-neutral `addq`/`subq` shapes relevant to the semantic F0-A0 fragment; such a scan is impact assessment only, not semantic evidence, and an immediate-only scan must be described as a subset rather than full fragment coverage;
2. regenerate the Machine-TV benchmark and independent-semantics raw artifacts after the implementation change, using the same harness and environment documentation as the F0 measurement;
3. commit the new raw artifacts under a new evidence directory or clearly versioned successor manifest, leaving the #1734 artifacts immutable;
4. update digest pins, verifier expectations, measured binary commit/dirty identity, checked/unchecked/mismatch counts and exact reason tables from the regenerated bytes;
5. include machine-readable production-admission provenance sufficient to distinguish direct exact-AST admission from admission requiring F0-A0 canonicalization, with per-case counts and per-store or per-case operation attribution (`bvadd`/`bvsub` zero rewriting) so a consumer can tell an absent rewrite pattern apart from an inert implementation;
6. extend the committed measurement verifier so provenance is not unvalidated producer metadata: it must validate the exact schema/key set, enum values, per-case count consistency, direct-vs-canonicalized exclusivity, synthetic-positive firing expectation, and consistency with accepted-case membership;
7. include at least one pinned synthetic positive fixture demonstrating that canonicalized admission actually fires, even if the natural benchmark cohort contains no such instruction;
8. explicitly state whether any `store_lift_prohibited` reduction is confined to F0-A0/F0 exact-cover result-object stores and is not general caller-memory store lift.

If the implementation does not change production admission after review, artifact regeneration is unnecessary; the PR must say so rather than implying fresh measurement.

## 10. Implementation-before-review gate

Implementation must not start from the initial revision of this document alone. During pre-registration review the first two implementation decision points were resolved as follows:

1. use admission-local candidate canonicalization, not production register-value normalization, because it confines blast radius away from scalar loads, vector copies, mixed-class results, caller-side `sret`, and input-memory exact-AST lanes;
2. define F0-A0 as the semantic exact-right-zero fragment described in section 3.1, because the lifter does not preserve lexical immediate provenance in stored register values and exact constant-zero pattern matching does not require solver-based equality;
3. include qword zero subtraction symmetrically with qword zero addition;
4. admit no broader forms such as identity `leaq` without a new pre-registration amendment;
5. test non-expansion of caller-side `sret`, input-memory, result-load, vector and mixed-class exact-AST lanes as binding requirements;
6. regenerate measurement artifacts even if the natural cohort has no rewrite pattern, because production admission code changes and machine-readable firing provenance is required.

A separate implementation PR may proceed only within those resolved boundaries. Any broadening beyond F0-A0, any solver-based production base equality, any broad Z3 simplification, or any weakening of the non-expansion tests requires a new pre-registration amendment before implementation.

## 11. Explicit non-goals

This design does not:

- implement production or independent semantics changes;
- run benchmarks or regenerate raw artifacts;
- reduce the current pinned `store_lift_prohibited` count;
- admit arbitrary caller-memory stores;
- admit `PY02-D05`;
- change independent-semantics default `disabled` or make `required` implicit;
- implement frame-memory divisors or memory-input object semantics;
- establish caller-side post-return lifetime, reuse, escape or observability;
- claim controlled adapter evidence as general ABI correctness.

## 12. Feasibility judgment

F0-A0 is a small, implementable admission-incompleteness reduction because the admitted value identities are unconditional qword bit-vector identities, the recognition can be confined to one helper, and the independent semantic proof already exists. The implementation risk is not mathematical ambiguity but accidental lane expansion through shared exact-AST consumers. That risk is controlled by requiring admission-local canonicalization plus explicit non-expansion tests.

The broader problem of production admission incompleteness for general arithmetic or optimizer-generated equivalent forms is **not** solved here and should remain out of scope unless future pinned evidence shows a need.
