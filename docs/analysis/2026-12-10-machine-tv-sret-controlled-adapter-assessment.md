# Machine-TV memory-class/`sret` controlled adapter assessment

Date: 2026-12-10
Status: controlled runtime/FFI adapter evidence implemented and measured; no independent byte-content semantics are implemented or admitted here.

## Decision

For the pre-registered bounded lane, controlled adapter evidence **is implementable** and is now byte-derived for the pinned `transfer` objects. Within that controlled scope, the evidence establishes result-object ownership/writability, alignment, exact extent, controlled disjointness, lifetime through immediate capture, immediate post-return observability, returned-pointer equality, and the byte-decoded hidden-pointer call boundary.

This is **not** adoption of an ABI-valid `sret` object contract as an implicit Machine-TV object-profile axiom. It is controlled evidence for the pinned adapter executions only. It is not general SysV ABI validation, not arbitrary-caller validation, not adapter machine-code translation validation, not OS/runtime memory-model proof, and not byte-content semantic equivalence.

F0 exact-cover qword-store independent semantics remains unimplemented in this PR. The eight existing `store_lift_prohibited` occurrences remain eight; this document makes no reduction claim.

## Bounded lane actually implemented

The implementation is general within the pre-registered bounded machine-level profile:

- hidden result-object pointer in `%rdi`;
- zero to six ordinary INTEGER-class qword input leaves shifted into `%rsi`, `%rdx`, `%rcx`, `%r8`, `%r9`, and the first incoming stack qword;
- memory-class result object of `8n` bytes for `4 <= n <= 16`;
- INTEGER/bit-pattern qword result leaves only;
- no memory input regions;
- result pointer returned in `%rax`.

The pinned `transfer` cases use six ordinary input qwords and four result qwords. The first lane does not cover memory input objects, floating-point/SSE leaves, more than six ordinary inputs, variadic calls, or arbitrary caller memory.

## Byte-derived classification

| property | controlled classification | byte-derived basis |
|---|---|---|
| artifact identity | `established_controlled` | native bundle/source/LLVM/object/executable digests match; object SHA is `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` for both cases |
| object ownership/writability | `established_controlled` | private anonymous read/write `mmap`; full object initialized and captured before/after the call |
| object alignment | `established_controlled` | all eight positive object bases are 8-byte aligned; validator enforces alignment |
| exact object extent | `established_controlled` | exactly 32 bytes captured for four qword leaves; exact allocation/config/raw-output extents are re-verified byte-derivedly |
| controlled disjointness | `established_controlled` | exact contiguous before-guard/object/after-guard layout; controlled regions are pairwise disjoint; guards remain unchanged |
| lifetime through capture | `established_controlled` | mapping remains live until after immediate post-return capture |
| post-return observability | `established_controlled` | raw binary output artifacts contain object bytes, guard bytes, object base, returned pointer, status, and capture-complete bit |
| returned pointer equality | `established_controlled` | all eight positive returned pointers equal their object bases; mismatch control rejects observation |
| hidden-pointer/argument boundary | `established_controlled` | exact 48-byte trampoline encoding, linker `sret_target` resolution, and 139-byte target-function equality are pinned |
| adapter machine-code translation validation | `not_established` | bytes are pinned and decoded, not formally validated |
| general SysV ABI validity | `not_established` | controlled trampoline only |
| arbitrary callers/OS memory model/concurrent access exclusion | `not_established` | explicitly outside controlled scope |
| byte-content semantic equivalence | `not_established` | runtime bytes are observed; independent semantics is still absent |
| memory-input regions | `not_established` | first lane has zero memory input regions |

## Measurement results

Four positive input patterns were measured for each pinned case (8 positive invocations total). The post-return qwords are little-endian interpretations of the captured object bytes:

| inputs `(src,dst,house,dst_exists,distinct_open,amount)` | PY03-D01 result qwords | PY03-D06 result qwords |
|---|---|---|
| `(1000,2000,3000,1,1,100)` | `(1,875,2100,3025)` | `(1,875,2100,3025)` |
| `(1000,2000,3000,1,1,0)` | `(0,1000,2000,3000)` | `(0,1000,2000,3000)` |
| `(1000,2000,3000,0,1,100)` | `(0,1000,2000,3000)` | `(0,1000,2000,3000)` |
| `(100,2000,3000,1,1,100)` | `(0,100,2000,3000)` | `(0,100,2000,3000)` |

All six negative-control kinds were run for both cases (12 controls total). The three pre-call faults rejected before executing the target; the three post-call faults executed the target and rejected the observation. No negative control was accepted. The post-call controls intentionally perturb the controlled observation channel (guard bytes, returned-pointer capture, or capture completeness); they validate fail-closed instrumentation, rather than claiming that the pinned target itself caused those faults.

The controls distinguish the object-contract properties as follows. Lifetime is not given a destructive negative control: deliberately unmapping before capture would be undefined process behavior rather than a reliable control, so lifetime remains established only by the controlled construction that keeps the mapping live through capture.

| fault | primary checked property | required response |
|---|---|---|
| `unaligned_object_base` | object alignment / writable-object contract | reject before call |
| `malformed_truncated_extent_config` | malformed-config rejection / defense in depth only | reject before call |
| `malformed_overlapping_region_config` | malformed-config rejection / defense in depth only | reject before call |
| `guard_byte_mismatch` | ownership boundary / disjointness observability | reject observation |
| `returned_pointer_mismatch` | boundary integrity / returned-pointer observability | reject observation |
| `missing_post_return_capture` | immediate post-return observability | reject observation |

The two `malformed_*_config` controls are intentionally impossible under the exact contiguous v1 shape. They verify fail-closed rejection of malformed configurations, but they are **not** runtime geometric-fault evidence for exact extent or overlap detection. Positive exact-extent/disjointness evidence instead comes from the pinned exact contiguous configuration, private allocation construction, immediate byte capture, guard comparison, and artifact re-verification.

## Boundary artifact facts

- Trampoline symbol `sret_invoke6`: 48 bytes.
- Target symbol `transfer`: 139 bytes.
- Original object `.text` and transformed object `.text`: byte-identical.
- Original object `transfer` bytes and linked executable `transfer` bytes: byte-identical.
- Linker-defined `sret_target` and `transfer` virtual addresses: equal.
- Exact trampoline encoding match: true.
- Adapter executable SHA-256: `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` for both cases.
- Boundary artifact SHA-256: `646849b238412c3d5f867de55abf653df0468234f0832c44e6ce479694b9e97c` for both cases.
- Adapter source bundle SHA-256: `a12a9bb29c94b891bb98e2486aa1b09d86edd84b45686c0674d7a21c06a7fb0e` for both cases.

The boundary artifact is byte/decoded-layout evidence only. It does not prove the compiler or linker correctly translated the C/assembly source.

## Digest pins

Complete per-file pins are in `docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md`. Key pins:

| artifact | PY03-D01 | PY03-D06 |
|---|---|---|
| runtime evidence record | `bb113e610d1b7cbd06b21b3fae7e0446a12268dddaeb763ff1ae2b2a29714c8a` | `0e4549dab3c9739f2c22b547ec5a4b024e9b3315146932a71bbacdc3bb4309c3` |
| native bundle / build id | `8df984f219e1ee7923bb96c5c9d57d1800072dad0d063bbda5a65039386830b0` | `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5` |
| source artifact | `3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241` | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| LLVM snapshot | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` | same |
| object | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` | same |
| reproduced executable | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` | same |
| negative-control summary | `160856e8a36af17cb7b233f50ee1cc9267ea294c18e771c5b278b34b0482141c` | `b7f28343f4c6c6cf091fd281ffe36269c3c5673af4988f1b47c2306b55f0c97d` |
| measurement summary | `c6c7fdacee3ba52532a37854d97da442584d663d16a014e21179b6370f301883` | `35430ed8bb1c8397fc80f164415d858ca68e314983bb2792ad3433507ca4d9f8` |

## Independent re-verification

The artifact verifier recomputes artifact digests, locates pinned bytes by digest, parses JSON artifacts strictly (rejecting duplicate keys, non-finite constants, and oversized documents), re-decodes binary configs/results, compares them with the JSON record, validates native-bundle file digests, checks boundary equality facts, and checks negative-control artifacts. Before commit both commands completed successfully:

```bash
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01/py03-d01-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d01
PYTHONPATH=scripts python3 scripts/verify_sret_runtime_evidence_artifacts.py docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06/py03-d06-runtime-evidence.json docs/evidence/machine-tv/2026-12-10-sret-controlled-adapter/py03-d06
```

Both printed `sret runtime evidence artifacts re-verified`.

## Residual blockers and quantitative status

| item | status |
|---|---|
| positive controlled invocations | 8/8 successful complete captures |
| negative controls | 12/12 expected fail-closed rejections |
| target byte equality | 2/2 case artifacts true |
| trampoline exact encoding | 2/2 case artifacts true |
| memory-input object coverage | 0 regions; unsupported in first lane |
| `store_lift_prohibited` | 8 remain; no reduction claim |
| F0 independent semantics | not implemented |
| adapter machine-code translation validation | not established |
| general SysV ABI/runtime proof | not established |

Recommended order after this slice:

1. independently review the adapter harness, trampoline boundary artifact, and negative-control construction;
2. if accepted, implement F0 exact-cover qword-store independent semantics in a separate PR using this controlled evidence as the object-contract prerequisite;
3. extend the controlled lane only afterward to declared memory-input objects or wider input/result profiles;
4. separately correct object-acceptance vocabulary for the memory-class hidden-result-pointer convention if still needed.

Nothing here licenses caller-memory arbitrary store lift, `PY02-D05` admission, changing default independent semantics `disabled`, or frame-memory divisor implementation.
