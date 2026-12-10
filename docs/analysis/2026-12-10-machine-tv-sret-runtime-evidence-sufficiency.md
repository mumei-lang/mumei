# Assessment: Machine-TV memory-class/sret runtime evidence sufficiency

- **Date**: 2026-12-10
- **Scope owner**: Machine-TV independent semantics double-check
- **Status**: evidence sufficiency assessment plus evidence-schema/fail-closed-validation implementation; no semantics implementation, no admission widening, and no unchecked-count reduction claim
- **Decision boundary**: the ABI-valid memory-class/`sret` object contract must not be adopted as an implicit or axiomatic Machine-TV object-profile assumption. Runtime/FFI adapter evidence is mandatory.
- **Non-goals**: caller-memory arbitrary store lift, `PY02-D05` admission, any change to default `disabled` independent-semantics mode, frame-memory divisors, F0 exact-cover qword-store semantics implementation, general SysV ABI validation, and arbitrary-caller validation

## 1. Decision

Existing object-profile, ABI-boundary, and runtime/FFI evidence is **not sufficient** to support the memory-class/`sret` byte-content object contract required by the F0 fragment pre-registered in [`2026-12-10-machine-tv-sret-byte-content-preregistration.md`](2026-12-10-machine-tv-sret-byte-content-preregistration.md).

Therefore:

1. Machine-TV must not adopt the ABI-valid `sret` object contract as an implicit object-profile axiom.
2. F0 exact-cover qword-store semantics remains unimplemented and unjustified.
3. The existing eight `store_lift_prohibited` occurrences remain eight; this assessment does not reduce or reclassify them into checked instructions.
4. A future evidence chain may support only controlled adapter invocations. It cannot establish arbitrary-caller or general runtime/ABI semantics.

Runtime/FFI adapter evidence is **necessary** because isolated callee bytes cannot establish allocation provenance, writability, object lifetime, or caller intent. For the v1 lane defined here, schema validation is a necessary representation and consistency gate, but it is not by itself sufficient evidence: the raw record, controlled adapter, byte-decoded call-boundary artifact, and negative-control results must be independently reviewable.

## 2. Evidence inputs and digest pins

The evidence manifest is [`../evidence/machine-tv/2026-12-10-sret-runtime-evidence-sufficiency/MANIFEST.md`](../evidence/machine-tv/2026-12-10-sret-runtime-evidence-sufficiency/MANIFEST.md). It pins the exact raw descriptor bytes. The most relevant pins are repeated here because the classification below depends on them:

| Artifact or identity | SHA-256 / value |
| --- | --- |
| `py03-d01-accept-object.json` | `a0aed81622512c445c1a7d350d55f7c3bf702d14ad68030d78f4864395d70989` |
| `py03-d06-accept-object.json` | `4a140ef04cfe930e025c0db56e26dab85a6c69d555ba7a059e09a7c52607fd36` |
| `py03-d01-accept-observations.json` | `3c7663020ebce62afa25c1a13e63ff67caef308c23d01a3fd6a9544350ed73df` |
| `py03-d06-accept-observations.json` | `3c7663020ebce62afa25c1a13e63ff67caef308c23d01a3fd6a9544350ed73df` |
| `linked-executable-entry-control-flow.json` | `2fa24e534f6634e2f2f3eba6b32bd43a34cd901dbac6743d993159a2aa752a6b` |
| prior `sret-store-classification.json` | `a9ff91111da5810da15a3cf4d0d6ea229ab91d8064e5b462a351a9503dbe1bd8` |
| fixed `program.o` shared by both cases | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| fixed linked `program` shared by both cases | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| measured `target/debug/mumei` | `42065c84ab23de407d2814aee1ec0499ef1e836c9f0e3ed45e72a74505143cd6` |

The control-flow artifact embeds the complete pinned linked executable bytes as lowercase hexadecimal. A consumer can therefore verify the entry-path byte claims without producer cooperation.

## 3. Byte-derived sufficiency classification

Classification values:

- **present-bounded**: present only for a narrower bounded purpose, not for the `sret` object contract;
- **absent**: no corresponding evidence exists in the pinned artifacts;
- **unchecked**: the artifact explicitly leaves the property unchecked or the independent checker rejects it as outside the reference;
- **not-applicable**: not a property this evidence lane attempts to establish.

| Property required for the F0 object contract | Object acceptance evidence | Runtime observation evidence | Byte-derived verdict |
| --- | --- | --- | --- |
| Artifact/source/object identity binding | present-bounded: bundle identity, LLVM/object correspondence, and object/executable reproduction are checked | present-bounded: the same reproduction checks are checked | present-bounded for artifact identity only; this does not imply memory ownership or validity |
| Allocation provenance and caller ownership of result object `O(P,n)` | absent: no allocation record, owner, base, extent, or provenance field | absent: no allocation record or target invocation | **absent** |
| Writability and exact writable extent `[P,P+8n)` | absent: no writable-memory evidence | absent: no memory access evidence | **absent** |
| Alignment and non-wrap of `P` and `P+8n` | absent: the register convention is assumed, not validated; no address or alignment is recorded | absent: no address is recorded | **absent** |
| Exclusive callee write permission during invocation | absent: no ownership/exclusion evidence | absent: process-channel observation does not model memory writers | **absent** |
| Disjointness from return-address slot, incoming arguments, caller live data, callee frame, input memory, and other objects | absent: no address intervals or alias evidence | absent: no address intervals or alias evidence | **absent** |
| Object lifetime through immediate post-return observation | absent: no object lifetime or post-return capture | absent: no target invocation or memory capture | **absent** |
| Post-return byte observability | absent: object acceptance is static correspondence evidence, not a caller-side readback | absent: only process exit/stdout/stderr channels are observed; no result bytes are captured | **absent** |
| Hidden-pointer/return-pointer boundary (`rdi` carries `P`, `rax` returns `P`) | unchecked: `register_convention_validation` and `abi_runtime_semantics` are explicitly not performed | unchecked: `abi_runtime_semantics` is explicitly not performed | **unchecked** |
| Byte-content equality of the four qword stores | present-bounded production abstraction only; independent semantics still reports the stores as `store_lift_prohibited` | not-applicable: no memory bytes are observed | **unchecked for independent byte-content semantics** |
| Negative controls for invalid/extent-overlapping objects or missing capture | absent | absent | **absent** |

The combined verdict is **not adoptable**: none of ownership, disjointness, lifetime, or post-return observability is byte-derivedly supported by the existing evidence.

## 4. Exact byte-derived reasons

### 4.1 Object acceptance explicitly excludes the required runtime properties

Both object acceptance descriptors accept `transfer` as `equivalent_within_profile`, but both list the following in `checks_not_performed`:

- `register_convention_validation`
- `abi_runtime_semantics`
- `os_exit_status_observation`
- `os_stdout_observation`
- `os_stderr_observation`
- `runtime_observation_semantics`

The descriptor's `register_convention_assumed` string is:

```text
sysv_x86_64_integer_args_rdi_rsi_rdx_rcx_r8_r9_result_rax_llvm_first_class_aggregates_split_into_registers_result_rax_rdx_rcx_xmm0_xmm1
```

This string does not state the memory-class hidden-result-pointer contract. More importantly, the descriptor itself classifies the convention as assumed rather than validated. That is compatible with the existing bounded Machine-TV profile, but it is not runtime/FFI adapter evidence for a writable caller object.

### 4.2 Runtime observation is process-channel evidence only

Both observation acceptance descriptors list these checks as performed:

- `os_exit_status_observation`
- `os_stdout_observation`
- `os_stderr_observation`
- `runtime_observation_semantics`

They simultaneously list `abi_runtime_semantics` as not performed. Their invocation envelope is one invocation with empty argv, closed stdin, empty environment, executable-directory working directory, a timeout, and output-channel caps. There is no allocation record, address range, memory byte capture, caller adapter, input-leaf encoding, returned-pointer observation, guard bytes, or post-return readback.

The two observation descriptors are byte-identical and contain no build id, source digest, object digest, executable digest, or case identity. The reproduction checks were performed by the command invocation, but the descriptor bytes alone do not bind the observation to `PY03-D01` or `PY03-D06`; that binding currently comes only from the retained file path/manifest context. This is an additional evidence-binding limitation, not a basis for adopting the object contract.

### 4.3 The pinned runtime entry path never invokes `transfer`

The linked-executable control-flow artifact records these exact bytes:

| Symbol | Bytes | Byte-derived decode |
| --- | --- | --- |
| `main` at `0x11d0` | `50 e8 ea ff ff ff 59 c3` | `push %rax`; direct rel32 call to `0x11c0 <__mumei_user_main>`; `pop %rcx`; `ret` |
| `__mumei_user_main` at `0x11c0` | `31 c0 c3` | `xor %eax,%eax`; `ret` |
| `transfer` | symbol at `0x1130` | not the target of `main`'s only direct call |

Thus even the existing process-channel observation does not exercise `transfer` or its `sret` stores. This fact is about the pinned executable entry path only; it is not a general reachability proof for other callers.

### 4.4 Independent semantics still rejects the relevant stores

The prior byte-derived classification artifact shows four store instructions per case, eight occurrences total:

| Offset | Bytes | Instruction | Result bytes |
| ---: | --- | --- | --- |
| `0x5b` | `48 89 38` | `movq %rdi, (%rax)` | `[0,8)` |
| `0x5e` | `48 89 70 08` | `movq %rsi, 8(%rax)` | `[8,16)` |
| `0x62` | `48 89 50 10` | `movq %rdx, 16(%rax)` | `[16,24)` |
| `0x66` | `48 89 48 18` | `movq %rcx, 24(%rax)` | `[24,32)` |

At `0x00`, `48 89 f8` copies entry `%rdi` into `%rax`; `retq` is `c3` at `0x6a`. These facts are structurally compatible with a four-leaf `sret` result, but the independent semantics still treats the stores as `store_lift_prohibited`. No part of this assessment changes that outcome.

### 4.5 Precision correction to the prior pre-registration

The merged pre-registration stated that `sret_memory_offset` itself accepts any nonnegative qword-aligned displacement and does not itself enforce the `8n` object extent. That statement is incomplete if read as a description of the production dispatch path: the production dispatcher does check `offset < 8 * leaf_count` before calling `lift_sret_store` in the inspected integer and SSE paths. The precise current state is therefore:

- the low-level helper does not encode the extent bound;
- the production call sites do enforce the abstract `8n` slot range before recording an `sret` store;
- even with that dispatch bound, the model remains an abstract slot map and does not establish caller-memory ownership, physical byte effects, aliasing, lifetime, or post-return observability.

This correction does not change the prior decision or the unchecked count.

## 5. Minimum evidence required before F0 can be reconsidered

A future controlled runtime/FFI adapter evidence chain must provide all of the following. Missing any item is fail-closed.

1. **Artifact binding.** Pin the source, LLVM, object, reproduced executable, adapter source, adapter executable, compiler identity, and byte-decoded adapter call-boundary artifact.
2. **Controlled allocation.** The adapter must allocate or exclusively control the result object using `mmap_private_anonymous_readwrite` or `writable_static_aligned_storage` in v1. The record must state mechanism, alignment, allocation extent, object offset, object size, initialization pattern, and guard extents.
3. **Ownership and lifetime by construction.** The adapter must keep the object live and writable from before the call through the immediate post-return capture, execute single-threaded, and not write the result object after the call before capture.
4. **Disjointness evidence.** Each invocation must record controlled memory regions with base addresses and sizes, including exactly the declared number of memory input regions (zero for the current scalar-only cases). Validation must require exact result-object/guard adjacency, pairwise non-overlap, non-zero object base, declared alignment, and no u64 end wrap. Disjointness from uncontrolled arbitrary memory remains outside the claim.
5. **Boundary decode evidence.** The adapter boundary artifact must be byte-derived and must show how the hidden pointer and ordinary argument bit patterns are supplied and how the returned pointer is captured. A schema digest alone does not validate that artifact.
6. **Raw invocation observations.** Each invocation must record ordinary input leaf bit patterns, pre-call object bytes, immediate post-call object bytes, returned pointer, guard bytes, controlled regions, and adapter exit state.
7. **Negative controls.** The harness must reject unaligned object bases, truncated object extents, overlapping controlled regions, guard-byte mismatches, returned-pointer mismatches, and missing post-return captures. Pre-call rejection must not execute the target call.
8. **Honesty boundary.** The record must state that it does not authenticate the producer, validate general SysV ABI semantics, validate arbitrary callers, prove OS memory-model behavior, verify allocator implementation internals, exclude uncontrolled concurrent access beyond the controlled adapter, establish historical execution, prove byte-content semantic equivalence, or promote a proof certificate/Seal Grade.

Even a complete v1 record is evidence only for controlled adapter invocations. It is not a universal caller-memory theorem. It can, however, discharge the runtime object-contract premises for the narrow F0 fragment when combined with independent byte-content semantics and adapter-boundary validation. That sufficiency is relative to the pinned adapter and the stated Linux/x86-64 execution substrate; it is not a reduction to isolated callee bytes or a proof of general OS/runtime semantics.

## 6. Implemented schema and fail-closed validation

This PR implements the representation and validation gate, without implementing a measurement harness or semantics:

- [`../../schema/native-sret-runtime-evidence.schema.json`](../../schema/native-sret-runtime-evidence.schema.json) defines the closed `mumei.native-sret-runtime-evidence/v1` representation.
- [`../../scripts/validate_sret_runtime_evidence.py`](../../scripts/validate_sret_runtime_evidence.py) performs schema validation plus fail-closed internal-consistency validation.
- [`../../tests/fixtures/verification-evidence/native_sret_runtime_evidence_valid.json`](../../tests/fixtures/verification-evidence/native_sret_runtime_evidence_valid.json) is a synthetic schema fixture only; it is not a real runtime measurement.
- [`../../tests/test_native_sret_runtime_evidence_schema.py`](../../tests/test_native_sret_runtime_evidence_schema.py) covers representation and semantic rejections.

The validator recomputes or checks, among other things:

- object size equals `8 * result_leaf_count`;
- all v1 result leaves are integer bit-pattern leaves;
- initialization and guard patterns are nonzero and distinct;
- alignment is a power of two and the object base satisfies it;
- object/guard layout fits in the declared allocation without u64 wrap;
- exactly one result-object, before-guard, and after-guard region exists;
- the number of `input_object` regions equals the declared memory-input count;
- controlled regions are pairwise disjoint;
- pre-call object bytes match the declared initialization pattern;
- post-call object bytes cover exactly the object extent;
- guard bytes match the declared guard pattern;
- returned pointer equals object base;
- all six required negative-control fault kinds are present and fail closed;
- the exact v1 performed/not-performed honesty sets are present.

Validation is representation and internal consistency only. It does not execute the adapter, verify the adapter's machine code end to end, authenticate digests against external artifacts, or prove that the recorded invocation occurred. Those remain separate evidence obligations.

## 7. Required measurement procedure for a future real record

A future implementation PR, not this PR, may build a harness approximately as follows:

1. Reproduce the pinned object/executable from the native bundle and record artifact digests.
2. Build a minimal Linux x86-64 adapter from pinned source with a pinned compiler.
3. In that adapter, allocate the result object in read/write private anonymous memory or writable static aligned storage with at least eight-byte before/after guards.
4. Initialize the object with a nonzero sentinel byte and guards with a distinct guard byte.
5. Invoke the target through a byte-decoded machine-level boundary that supplies the hidden result pointer and ordinary argument bit patterns in SysV order.
6. Immediately after return, before consuming the result, capture the returned pointer, full result-object bytes, and guard bytes.
7. Record controlled-region base addresses/extents and the invocation envelope.
8. Run the negative-control matrix and record fail-closed outcomes.
9. Emit a v1 record and validate it with the schema validator.
10. Separately review/validate the adapter source, adapter binary, and boundary decode artifact. Do not treat schema validation as a substitute.
11. Only after that chain exists, reconsider F0 exact-cover qword-store independent semantics in a separate implementation PR.

## 8. Residual blockers and recommended order

1. **Adapter/harness absence** — no controlled adapter currently exists for these memory-class result calls.
2. **Adapter boundary validation absence** — schema validation does not establish that the adapter binary actually implements the required register and capture behavior.
3. **Independent byte-content semantics absence** — the eight stores remain `store_lift_prohibited` even if runtime evidence later establishes the object contract.
4. **Controlled-scope limitation** — runtime evidence can cover controlled adapter invocations only; arbitrary caller-memory store lifting remains prohibited.
5. **Nonlinear/divisor lanes are independent** — this assessment does not advance frame-memory divisor or `GO02-D01` work.
6. **Object-acceptance vocabulary gap** — the existing `register_convention_assumed` string does not name the memory-class hidden-result-pointer convention even when the production lifter models such a result. That output-surface precision issue should be corrected in a separate PR before later evidence integration relies on the descriptor wording.

Recommended order:

1. implement and validate the controlled adapter/harness and byte-decoded boundary artifact;
2. generate real v1 runtime evidence for the pinned memory-class cases;
3. independently review the adapter implementation and negative controls;
4. correct the object-acceptance convention vocabulary in a separate output-surface PR if the integration needs to consume those descriptors;
5. only then implement F0 exact-cover qword-store independent semantics in a separate PR;
6. keep arbitrary caller-memory store lift, `PY02-D05` admission, default `disabled` changes, and frame-memory divisors out of that lane unless separately pre-registered.
