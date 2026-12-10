# Machine-TV memory-class/`sret` controlled adapter pre-registration

Date: 2026-12-10
Status: pre-registration for controlled runtime/FFI adapter evidence; no independent byte-content semantics are implemented or admitted by this document.

## Decision question

Can controlled runtime/FFI adapter evidence establish the object contract needed before any future F0 exact-cover qword-store independent-semantics implementation, without adopting the ABI-valid `sret` object contract as an implicit Machine-TV object-profile axiom?

The properties are evaluated separately:

1. result-object ownership and writable extent;
2. result-object alignment;
3. exclusive write permission within the controlled invocation;
4. disjointness from guards and declared controlled memory-input regions;
5. object lifetime through the immediate post-return capture;
6. immediate post-return observability of object bytes and the returned pointer;
7. byte-decoded call-boundary evidence for the hidden pointer and shifted ordinary input leaves.

A positive result is evidence only for controlled adapter invocations on the pinned Linux/x86-64 execution substrate. It is not general SysV ABI validation, not arbitrary-caller validation, not adapter machine-code translation validation, and not byte-content semantic equivalence.

## Pre-registered bounded lane

The first implementable lane is bounded to leaf functions whose machine-level boundary is:

- hidden result-object pointer in `%rdi`;
- zero to six ordinary INTEGER-class qword input leaves, shifted into `%rsi`, `%rdx`, `%rcx`, `%r8`, `%r9`, and the first incoming stack qword in that order;
- memory-class result object of `8n` bytes for `4 <= n <= 16`;
- all result leaves INTEGER/bit-pattern qwords (`result_leaf_doubles` all false); the runner must derive this qword-only lane from a `mumei.pure-i64-*` source profile and fail closed otherwise rather than silently hardcoding the leaf-type vector;
- result pointer returned in `%rax`;
- no memory input regions unless separately declared and controlled.

This lane is general for that bounded machine-level profile. It is not a fixture-specific special case, but it does not claim coverage of floating-point result leaves, more than six ordinary input leaves, memory input objects, variadic calls, or arbitrary caller memory.

## Adapter construction

The adapter uses a C harness plus a machine-level assembly trampoline. The trampoline is a bounded generic mechanism for the profile above: it receives the target address, result-object pointer, and six ordinary qword slots under a documented trampoline ABI, rearranges them into the hidden-pointer machine boundary, allocates the first incoming stack argument slot with correct x86-64 call alignment, calls the target indirectly, preserves the target's returned `%rax`, and returns to the harness.

The original object file is not mutated in place. Because the pinned benchmark object also defines `main`, the adapter build copies it and applies exactly one symbol-resolution transformation with `objcopy --redefine-sym main=mumei_program_main`. This transformation is required only to avoid a duplicate executable entry symbol. It is not hidden: the evidence records the original object digest, transformed object digest, original `.text` digest, transformed `.text` digest, and a byte equality result. The target function byte range in the original object is also compared with the linked executable's target symbol bytes. Any mismatch rejects the measurement.

The adapter source artifact is canonicalized as a byte-exact JSON source bundle containing the harness source, assembly trampoline source, measurement runner source, compiler identity, and compile/link command lines. The schema pin `adapter_source_artifact_sha256` refers to that canonical artifact, not merely to a source filename.

## Input configuration and raw output artifacts

The adapter executable itself takes no command-line arguments, receives an empty environment, has stdin closed, and runs in its executable directory. Its stdout/stderr channel files have a declared byte cap enforced during execution as well as after exit. A measurement runner writes a binary configuration artifact in that directory before invocation. The configuration has a fixed magic/version header and little-endian qword fields for leaf count, object size, allocation layout, guard/init patterns, ordinary input count, fault selector, and input bit patterns.

Each invocation writes a binary raw-output artifact. The raw artifact contains the observed object base, returned pointer, pre-call object bytes, post-call object bytes, guard bytes, exact allocation extents/offsets sufficient to reconstruct the controlled region table deterministically, call-execution bit, and adapter status. Because positive invocations may use different input bit patterns, the schema record must pin both of the following per positive invocation:

- `configuration_artifact_sha256`;
- `raw_output_artifact_sha256`.

The evidence record is therefore independently checkable against raw bytes instead of being only a producer-authored summary.

## Ownership, lifetime, disjointness, and observability procedure

For each positive invocation:

1. allocate one private anonymous read/write mapping with `mmap`;
2. use a contiguous exact layout: before-guard, result object, after-guard;
3. choose nonzero distinct initialization and guard bytes;
4. initialize guards and the full result object before the call;
5. record the pre-call object bytes;
6. rearrange the declared input qwords at the machine boundary and call the target once;
7. immediately after return, before consuming or writing the result object, capture the full object bytes, both guards, and returned `%rax`;
8. keep the mapping live until after capture;
9. reject unless the returned pointer equals object base, both guards are unchanged, and exact extents are captured.

Controlled regions are the result object and both guards, plus declared memory-input regions when present. They must be pairwise disjoint. The exact contiguous allocation layout is required for v1 so ownership and disjointness do not depend on unstructured heap assumptions.

This establishes controlled ownership/lifetime/disjointness/post-return observability only by construction and observation inside the adapter process. It does not prove the OS memory model or exclude adversarial uncontrolled external writers; those remain explicit `checks_not_performed` entries.

## Byte-decoded boundary artifact

The measurement runner emits a digest-pinned JSON artifact containing:

- complete linked executable bytes as lowercase hex;
- ELF section and program-header mapping sufficient for independent file-offset verification;
- symbol file offsets, virtual addresses, sizes, and exact bytes for the trampoline and target function;
- the original object `.text` bytes digest and transformed object `.text` bytes digest;
- the exact target function byte range copied from the original object;
- the corresponding target bytes in the linked executable and an equality bit;
- a byte-level expected-instruction checklist for the trampoline boundary:
  - target address saved across rearrangement;
  - hidden pointer placed in `%rdi`;
  - ordinary input leaves shifted into `%rsi`, `%rdx`, `%rcx`, `%r8`, `%r9`;
  - sixth ordinary input placed as the first incoming stack qword;
  - stack alignment padding present;
  - indirect call to the saved target;
  - returned `%rax` preserved until trampoline return;
- objdump text for the relevant function ranges as a convenience, not as a substitute for embedded bytes.

The artifact is evidence of the bytes and decoded layout. It does not claim formal machine-code correctness or translation validation.

## Negative controls

The six existing v1 negative-control fault kinds remain mandatory:

- `unaligned_object_base`;
- `malformed_truncated_extent_config`;
- `malformed_overlapping_region_config`;
- `guard_byte_mismatch`;
- `returned_pointer_mismatch`;
- `missing_post_return_capture`.

Pre-call faults must reject before executing the target. Post-call faults must reject the observation. The two `malformed_*_config` controls are impossible under the exact contiguous v1 shape: they are malformed-config/defense-in-depth controls only, not runtime geometric-fault evidence for exact extent or overlap detection. A fault intentionally injected into the adapter's observation/checking path is labeled as such; it tests fail-closed behavior and is not represented as target misbehavior. Missing controls, accepted controls, or mismatched expected/observed responses invalidate the whole record.

## Fail-closed validation additions

The v1 schema/validator is revised before real measurements are admitted. Required additions are:

- `function.ordinary_input_leaf_count` in `[0,6]`;
- per-invocation input bit-pattern count exactly equal to that count;
- exact contiguous allocation layout (`object_offset == guard_before`, `allocation_size == guard_before + object_size + guard_after`);
- artifact-level `native_bundle_sha256`, with the native bundle's file digests checked against the record;
- per-invocation `configuration_artifact_sha256`;
- per-invocation `raw_output_artifact_sha256`;
- linker-defined `sret_target` resolution to the target symbol represented in the boundary artifact;
- target/text byte-equality facts represented in the boundary artifact rather than inferred by consumers;
- strict JSON parsing for evidence artifacts: duplicate object keys, `NaN`/`Infinity`, non-object top-level records, and documents over the declared byte cap must be rejected before schema or semantic validation;
- consumer artifact verification must independently slice trampoline/target bytes from embedded executable bytes and pinned object bytes using artifact file offsets/sizes, and must re-decode original/transformed `.text` bytes rather than trusting producer boolean fields.

Existing requirements remain: unique invocation indices, nonzero/distinct init and guard bytes, u64 non-wrap, exact capture extents, returned-pointer equality, pairwise controlled-region disjointness, exact input-memory region counts, exact honesty vocabulary, and all six negative controls.

## Implementation feasibility decision

Implementation is feasible for the bounded lane with existing local tools (`gcc`, GNU binutils, Python stdlib, and the pinned object files). No fixture-specific target bytes are hard-coded into the semantics; target identity and byte ranges are extracted from ELF metadata and compared byte-for-byte.

The following remain `not_established` even after successful implementation:

- adapter machine-code translation validation;
- general SysV ABI validity;
- arbitrary caller behavior;
- OS/runtime memory-model proof;
- semantic byte-content equivalence;
- proof certificates, Evidence promotion, or Seal Grade promotion;
- F0 exact-cover qword-store independent semantics.

Therefore successful controlled evidence is a prerequisite for later F0 work, not a replacement for independent semantics. If positive measurements cannot be produced under these constraints, the result remains `not_established` and F0 remains unimplemented.
