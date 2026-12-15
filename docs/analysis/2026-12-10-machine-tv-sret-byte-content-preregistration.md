# Pre-registration: Machine-TV memory-class/sret byte-content boundary

- **Date**: 2026-12-10
- **Scope owner**: Machine-TV independent semantics double-check
- **Status**: design/pre-registration only; no semantics implementation, no admission widening, and no unchecked-count reduction claim
- **Motivating evidence**: incoming-stack measurement, where all 8 remaining `store_lift_prohibited` occurrences are in `PY03-D01`/`PY03-D06` `transfer`
- **Non-goals**: caller-memory store lift enablement, `PY02-D05` admission, any change to default `disabled` independent-semantics mode, frame-memory divisors, incoming-stack lane reimplementation, general SysV ABI/runtime validation, caller-side `sret` call implementation

## 1. Decision being pre-registered

This document separates:

1. a narrow memory-class result-store fragment that is **conditionally implementable** in a future independently checked slice; and
2. the ownership, aliasing, lifetime, and post-return questions that are **not established** and therefore keep implementation unjustified today.

It does not implement that fragment. A future implementation may use this document only as a pre-registration; it still needs its own implementation PR, tests, measurement, and review. The existing store-lift prohibition remains in force, and the present unchecked count remains 8.

The central judgment is:

> A minimal leaf-function, exact-cover qword-store fragment can be made well-defined without solving general caller-memory store lifting, but only inside an explicit Machine-TV object-profile contract for a valid, writable, disjoint, live `sret` result object. That contract is not currently discharged by runtime/FFI evidence. Therefore memory-class/sret byte-content semantics is not safe to implement or enable now.

This is narrower than arbitrary caller-memory stores: the object size, leaf layout, write effect, and ABI owner are statically determined by the result shape. It is broader than the current independent semantics only in the memory effect it would model; it does not relax any other boundary.

## 2. Byte-derived classification of the current 8 occurrences

The classification artifact is [`sret-store-classification.json`](../evidence/machine-tv/2026-12-10-sret-store-classification/sret-store-classification.json), with manifest and pins in [`MANIFEST.md`](../evidence/machine-tv/2026-12-10-sret-store-classification/MANIFEST.md). It embeds the complete fixed object bytes and extracted `.text` bytes. The extracted `.text` is the whole object text section, including later runtime entry symbols; `transfer` occupies `[0x00,0x8b)` within it. The fixed `PY03-D01` and `PY03-D06` objects are byte-identical.

### 2.1 Digest pins

| Artifact or identity | SHA-256 / commit |
| --- | --- |
| `sret-store-classification.json` | `a9ff91111da5810da15a3cf4d0d6ea229ab91d8064e5b462a351a9503dbe1bd8` |
| fixed `program.o` shared by both cases | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| extracted `.text` shared by both cases | `92562287910180ef8942780dbdbd0e1f7d8e326264d8f113783cb557c250f860` |
| `machine_tv_bench.json` input | `e7f3b9d1d5d621537f5174d75829588ce36f01807cc42d68f7e0e1d72d555b51` |
| `independent_semantics.json` input | `f9ca6fbd33dae60a429a09ea0fe074df728695898dd85f4feadc411dd3f06d1e` |
| measured `target/debug/mumei` | `42065c84ab23de407d2814aee1ec0499ef1e836c9f0e3ed45e72a74505143cd6` |
| measured implementation commit | `8c4f3f9e25b0f090c83f154ae4341edee372e29a` |
| measurement harness commit | `f4430d90093cd38d6a3db7f8f5f85b4cec71521f` |
| `PY03-D01` fixed bundle manifest/build id | `8df984f219e1ee7923bb96c5c9d57d1800072dad0d063bbda5a65039386830b0` |
| `PY03-D06` fixed bundle manifest/build id | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| shared fixed `program.ll` | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |

### 2.2 Classification result

For each of `PY03-D01` and `PY03-D06`, the four unchecked instruction starts decode as follows:

| Offset | Bytes | Instruction | Result-object bytes | Leaf | Classification |
| ---: | --- | --- | --- | ---: | --- |
| `0x5b` | `48 89 38` | `movq %rdi, (%rax)` | `[0,8)` | 0 (`ok`) | memory-class/sret-related |
| `0x5e` | `48 89 70 08` | `movq %rsi, 8(%rax)` | `[8,16)` | 1 (`src`) | memory-class/sret-related |
| `0x62` | `48 89 50 10` | `movq %rdx, 16(%rax)` | `[16,24)` | 2 (`dst`) | memory-class/sret-related |
| `0x66` | `48 89 48 18` | `movq %rcx, 24(%rax)` | `[24,32)` | 3 (`house`) | memory-class/sret-related |

At byte offset `0x00`, `48 89 f8` decodes as `movq %rdi, %rax`, copying the hidden entry `sret` pointer before `%rdi` is reused as an ordinary value register. The store base is `%rax`. A `retq` (`c3`) is at `0x6a` immediately after the common store block; other reaching paths jump into that block before the same `retq`.

Aggregate byte-derived classification:

| Class | Occurrences |
| --- | ---: |
| memory-class/sret-related | 8 |
| unrelated | 0 |
| inconclusive | 0 |
| total current `store_lift_prohibited` occurrences | 8 |

The stores are contiguous, non-overlapping qword stores covering exactly bytes `[0,32)` of a four-leaf memory-class result. This is only a structural compatibility observation. It is **not** a proof of ownership, disjointness, object validity, or post-return observability; it is not an implementation result; and it must not be reported as reducing `store_lift_prohibited`.

## 3. Current production/independent gap

The production lifter already has a memory-class result model:

- it recognizes a hidden `sret` pointer value carried in entry `%rdi` while INTEGER arguments shift one register right;
- it records abstract `(byte offset, qword value)` entries in `sret_stores` when a store base register has the exact same Z3 AST as that pointer value;
- it also models some qword/`movsd` reads through that pointer, using a recorded slot or a fresh constant for an unwritten slot;
- last store to the same abstract offset wins;
- the helper accepts any nonnegative qword-aligned displacement and does not itself enforce the `8n` object extent, so a sparse slot map does not establish the write-effect frame;
- the function result leaves are reconstructed from those abstract slots, with an additional obligation that `%rax` at return equals the hidden pointer.

That is a useful production approximation, but it is not a byte-content model. It does not represent caller-memory bytes, overlapping mixed-width accesses, physical address equality beyond the exact AST recognition rule, initialization, object lifetime, aliasing with input memory or the stack, or caller-side reads after return.

The independent checker intentionally rejects stores through non-`%rsp` bases as `store_lift_prohibited`. Its `sret` return form currently checks only leaf count/width for an isolated `retq`; it does not independently validate the `%rax = P` return-pointer obligation for that shape. Its `compare_sret_stores` helper only ensures that other already-checked instructions do not mutate the abstract production `sret_stores` vector. It neither admits store instructions nor independently validates byte content. Independent `sret` calls are also outside the reference. This pre-registration does not change any of those behaviors.

## 4. Boundary model and exact definitions

### 4.1 Result object

For a memory-class result with `n` 64-bit leaves, let `P` be the hidden result-object pointer supplied in entry `%rdi`. The result object is the half-open byte range:

```text
O(P,n) = [P, P + 8n)
```

Leaf `i` occupies exactly `[P+8i, P+8i+8)`. The object size is `8n` bytes. In the Machine-TV object profile, leaves are qword bit patterns; x86-64 stores are little-endian. For a qword value `V`, byte `j` of leaf `i` is:

```text
byte(P + 8i + j) = extract(8j+7, 8j, V)    for 0 <= j < 8
```

Thus byte-content equality means equality of all `8n` physical bytes, not merely equality of a sparse map keyed by aligned qword slot numbers. A slot model is sufficient only after the admitted fragment proves that every leaf is exactly covered by aligned non-overlapping qword writes and that no other access can observe or alter those bytes.

Leaf order in memory is source declaration order at increasing byte addresses: leaf 0 is the lowest-address qword. This is distinct from the production aggregate bit-vector concatenation, where leaf 0 occupies the high bits of the combined return value. A byte-content implementation must keep those two orders distinct.

For F0, the object contract requires `P` to be 8-byte aligned and the end computation `P + 8n` to be representable without wrap. The allocation may be larger than `8n`, but only the exact result-object extent `O(P,n)` is authorized as the callee's write effect.

### 4.2 Ownership and lifetime

The ABI-level ownership contract required for any future safe fragment is:

1. before the call, the caller owns a valid writable object of at least `8n` bytes at `P` with the alignment required by the aggregate ABI;
2. for the duration of the callee invocation, the callee has exclusive permission to write exactly that object as its return object;
3. no other live object, protected stack byte, incoming argument byte, return-address byte, input-memory byte, or second `sret` object may share any byte with it;
4. control is single-threaded and non-concurrent for the checked invocation; no signal handler, interrupting thread, volatile external agent, or debugger mutates the object during the invocation;
5. when the callee executes `retq` with `%rax = P`, ownership of the same live object returns to the caller, and the immediate post-return byte state is the byte state established at the return boundary.

The object may physically reside in the caller's stack allocation; the disjointness requirement is not “no stack memory at all”. It excludes overlap with the return-address slot, incoming argument bytes, live caller data other than the result object itself, and every callee-frame byte used during the invocation.

This is stronger than merely “the pointer is in `%rdi`”. Machine-TV can check intra-callee use of the pointer, but it cannot establish actual allocation provenance or lifetime from isolated callee bytes. Those parts must be either an explicit object-profile axiom or evidence supplied by a runtime/FFI adapter. They are not currently evidenced.

### 4.3 Initialization and observability

Initial object bytes are irrelevant only when every byte is written before any read of the object and before every feasible return. If any byte can be read before its first write, or can remain unwritten at return, then the initial caller memory is observable and must be modeled as an input. Treating it as an unconstrained fresh result leaf is not a byte-content proof.

Post-return observability for the direct callee boundary means:

```text
for every i < n and j < 8:
  caller_observable_byte(P + 8i + j) immediately after retq
    == machine byte written for result leaf i
```

and the production source/machine comparison must connect those bytes to the corresponding source result leaf bit pattern. Later caller mutations are outside the callee's obligation. A complete caller-side chain additionally requires modeling the caller's own `sret` buffer and reads; independent semantics does not establish that today.

### 4.4 Aliasing and effect frame

The authorized write-effect frame is exactly `O(P,n)`. Every admitted byte write must be inside it. No admitted execution may write outside it, including transient or later-restored writes. All bytes outside `O(P,n)` observable to the caller must remain unchanged by the admitted memory effect.

Because physical memory is one address space, separation from the callee stack and input memory cannot be justified by using separate symbolic arrays. Either the object-profile contract explicitly assumes separation for ABI-valid calls, or an implementation must prove half-open interval disjointness in a common address model. The prior caller-memory design documents require the latter for general caller-memory lifting. This pre-registration does not pretend that requirement has been discharged.

Overlapping writes inside the object are not inherently invalid architecturally, but they require ordered byte-level last-write-wins reasoning. The minimal fragment below excludes them by requiring exact-once qword coverage.

## 5. Conditional minimal safe fragment F0

A future implementation may be considered for the following fragment only. This is a generality unit, not a fixture shape.

### 5.1 Shape requirements

1. The function result is memory-class `sret` under the existing object profile, with `4 <= n <= 16` leaves and exactly `64n` result bits (`8n` object bytes).
2. F0 is initially restricted to INTEGER/bit-pattern qword leaves. Mixed `f64` memory-class leaves, vectorized copies, and narrowing/widening accesses are deferred even though production can record some `movsd` abstract slots today.
3. The function is a leaf with respect to calls: no direct or indirect calls occur in the checked function. This avoids unmodeled callee memory effects and nested/caller-side `sret` buffers.
4. No instruction reads memory through the result object. Read-before-write, read-after-write, memory-source ALU forms, and vector loads are deferred.
5. No other caller-memory store exists. Every store outside the exact F0 form remains prohibited unless it is already admitted as a callee-frame store; positive/incoming `%rsp` writes remain outside the frame model.
6. The function has no concurrency, atomics, volatile access, red-zone trickery that overlaps the object, dynamic alloca outside the frame model, or untracked stack behavior.

### 5.2 Store requirements

Each admitted store must independently decode as an aligned qword little-endian store:

```text
movq %r64, (%base)       for integer leaf i = 0
movq %r64, 8i(%base)     for integer leaf 0 < i < n
```

with these conditions:

- the effective base value is proved equal to the independent entry hidden pointer `P` at that program point;
- the effective displacement is exactly `8i` (including the omitted zero displacement for leaf 0), so the touched half-open range is exactly leaf `i`;
- the access is aligned and non-wrapping under the object contract;
- the instruction writes no flags or registers;
- each leaf is written exactly once on each feasible path before `retq`;
- the union of the leaf ranges on that path is exactly `O(P,n)`;
- no duplicate, partial, narrow, wide, overlapping, negative-offset, out-of-range, indexed, or unrecognized-base form is admitted.

The base-equality proof must be semantic in the independent reference. It may use simple value-preserving copies such as `movq %rdi,%rax` when independently evaluated, but it must not use the production helper's exact-AST identity as the definition of correctness.

### 5.3 Return requirements

At every reachable `retq`:

1. `%rax` equals the independent entry hidden pointer `P`;
2. every leaf byte range has exactly one final qword value in path order;
3. the production abstract result leaf for `i` is the same 64-bit bit pattern as the independently written bytes for leaf `i`;
4. callee-saved register, `%rsp`, stack-cleanup, and other existing return obligations remain checked;
5. failure to establish any condition is unchecked/fail-closed, never an assumed pass.

### 5.4 Required explicit profile axiom

F0 is sound only inside an explicit Machine-TV object-profile contract that an ABI-valid call supplies `P` as a live, writable, correctly sized, correctly aligned, non-overlapping result object for the entire invocation and immediate post-return observation. Machine-TV does not validate that runtime contract from callee bytes. If the project does not accept that bounded profile axiom, or requires runtime/FFI proof instead, F0 is not implementable as safe semantics.

### 5.5 Feasibility judgment

F0 is **conditionally implementable** because its object extent, byte layout, effect frame, and return-pointer obligation are statically determined, and because exact-once qword coverage avoids mixed-width aliasing and write-order complexity. It is much narrower than general caller-memory store lifting.

F0 is **not currently justified** because ownership, disjointness, lifetime, and caller-side post-return observability evidence is missing. The byte-identical current objects structurally resemble F0, but resemblance is not discharge of those gates. No implementation is performed in this PR.

## 6. Explicit negative/deferred conditions

The following are outside F0 and must fail closed unless separately pre-registered:

- missing leaf coverage, partial object coverage, or any read of uninitialized result-object bytes;
- duplicate writes, overlapping writes, write ordering inside a leaf, mixed widths, vectorized 128-bit copies, `movsd`/SSE leaves, narrow stores, memory-source ALU forms, and read-after-write forwarding;
- negative, unaligned, non-`8i`, out-of-range, wrapping, indexed, RIP-relative, or otherwise unproven effective addresses;
- base registers not proved equal to the independent hidden pointer, including overwritten/untracked provenance;
- calls, nested or caller-side `sret` buffers, indirect calls, external calls, and memory effects across call boundaries;
- any store outside the result object, even if later restored or storing the same value;
- aliasing with input memory, incoming arguments, protected frame bytes, another result object, or a second live caller object unless a common-address disjointness proof or explicit ABI contract covers it;
- concurrent, atomic, volatile, signal-handler, debugger, or externally visible transient accesses;
- multiple returns with incomplete coverage on any feasible path;
- post-return caller reads, buffer reuse, object escape, and lifetime after the immediate ABI return boundary;
- frame-memory divisors and incoming-stack lane changes;
- any claim that `PY02-D05` or general caller-memory store lifting is admitted.

### 6.1 Impossible from isolated callee bytes versus merely unestablished

Some properties cannot be proved from the callee's object bytes alone, no matter how precise the independent instruction semantics become:

- actual allocation provenance, writability, lifetime, and caller intent for `P`;
- absence of concurrent, signal, debugger, or external-agent mutation;
- the caller's later use, reuse, escape, or invalidation of the object after control returns;
- memory effects of external callees or of code outside the checked object module;
- whether a real runtime/FFI boundary enforces the ABI-valid object contract.

Those properties require an explicit bounded-profile axiom, a caller/runtime model, or adapter evidence. They are not optional implementation details.

Other properties are unestablished today but potentially establishable in a future bounded slice:

- independent semantic base-equality and exact-coverage checking for F0;
- path-sensitive byte content at the immediate return boundary;
- common-address disjointness checks where numeric layout facts are available;
- caller-side `sret` buffer observability for in-module direct calls;
- byte-coherent extensions for duplicate, mixed-width, vector, and read-after-write forms.

This distinction is the implementation gate: F0 can proceed only after every property in the first group is explicitly axiomatized or externally discharged; absence of evidence must not be treated as evidence of safety.

## 7. Evidence required before a future implementation PR

A future implementation PR must not be opened merely because the two current fixtures match the shape. It must add, at minimum:

1. an independent byte-oriented reference transition for the admitted store form, written without production memory-resolution helpers;
2. path-sensitive exact-coverage checking at every return, with independent hidden-pointer seeds;
3. structural positives for direct base use, proven copy-chain base use, branch-joined exact coverage, multiple leaf counts, and repeated returns each with complete coverage;
4. structural negatives for every bullet in section 6 that is representable, including tampered production values that a correct independent reference must expose;
5. adversarial independence tests showing that exact-AST coincidences are neither required nor trusted as proof, and that semantic base mismatch is rejected;
6. measurement recomputed from digest-pinned raw artifacts with exact counts by reason;
7. explicit evidence language that any reduction in `store_lift_prohibited` is limited to instructions satisfying F0 and is not caller-memory store lift in general;
8. preserved default `disabled` behavior, `PY02-D05` non-admission, and fail-closed treatment of unknowns;
9. a documented decision on whether the runtime ownership/disjointness contract is an accepted bounded object-profile axiom or must be discharged by adapter evidence. Without that decision, implementation remains unjustified.

## 8. Relationship to prior caller-memory gates

The prior caller-memory design required byte-coherent state, ordered write effects, outside-frame preservation, bounds/alignment/non-wrap, caller ownership, frame separation, and all-path coverage. F0 narrows several of these problems:

- bounds and effect frame are static: exactly `[0,8n)` relative to `P`;
- byte coherence is avoided in F0 by exact-once aligned qword coverage;
- write ordering is trivial in F0 because duplicate/overlapping writes are rejected;
- partial initialization is excluded by exact full coverage;
- arbitrary pointer arithmetic and caller-specified mutation effects are excluded.

It does **not** dissolve the hard gates of ownership, lifetime, physical disjointness, or post-return observability. Those remain the blockers. Consequently this document neither satisfies nor weakens the store-lift decision inputs; it only defines a narrower future evidence slice.

## 9. Current implementation decision

Decision for this task: **do not implement memory-class/sret byte-content semantics now**.

Reason: the only potentially safe fragment identified is conditional on an explicit ownership/disjointness/post-return object-profile contract that current evidence does not establish. Implementing the byte update alone would widen trust silently and could make the unchecked count look better without proving the memory effect. The correct next implementation step, if desired, is a separately reviewed F0 slice only after the profile-axiom-versus-runtime-evidence decision is made.

No production or independent semantics behavior changes in this PR; therefore no structural semantics tests are added. The added evidence artifact is a classification record, not a test oracle or admission proof.

## 10. Remaining blockers and recommended order

1. Decide whether Machine-TV's bounded object profile may explicitly assume the ABI-valid `sret` object contract, or whether runtime/FFI adapter evidence is mandatory.
2. If the axiom is accepted, implement and measure F0 exact-cover qword stores as a separate slice.
3. Extend only afterward to duplicate/write-order byte coherence, mixed-width/vector forms, `movsd`/SSE memory-class leaves, and read-after-write forwarding.
4. Separately design caller-side `sret` buffer observability and end-to-end post-return reads.
5. Keep arbitrary caller-memory store lifting, frame-memory divisors, and `PY02-D05` behind their existing independent gates.
