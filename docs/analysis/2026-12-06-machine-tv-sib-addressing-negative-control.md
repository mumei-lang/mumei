# Machine-TV SIB fallback: exact addresses and negative controls

This v0.7.4 readiness check extends the addressing evidence from #1653.
It does not change the lifter, instruction admission, or evidence schema.

## What was checked

The symbolic reference selects a qword from the input memory observed at
function entry, at `base + index * scale + displacement` modulo 2^64.
It computes the scale as a left shift by a literal selected for each fixture,
without using the lifter's operand parser or effective-address calculation.
The positive tests check the destination against this reference for all
symbolic register values, including wraparound. Scale and displacement
are fixed in each fixture, not symbolic.

The nine fixtures cover scale 1/2/4 on the array pointer, scale 1/2/4/8 on
a different base (with the array pointer in the index slot), R12 as an
index, destinations that overwrite a base or index, and the largest
qword-aligned positive signed disp32 (2,147,483,640).

The negative test uses the same four non-array-base instructions as the
exact-address test. It checks 14 candidate misreadings for SAT: ignoring
the index or displacement at all four scales, and ignoring scale or
swapping base/index at scales 2/4/8. Each query asks whether the value actually
lifted can differ from the entry-memory value at the wrong address.
These are distinguishability witnesses, not observations of lifter
defects. Dropping scale or swapping base and index at scale 1 cannot
produce an address counterexample; likewise dropping a zero displacement
cannot change the address. The SAT displacement controls use nonzero
displacements (8, 16, or 2,147,483,640).

## Rejected and unreachable shapes

The 37 rejection fixtures check the complete lift returns
`OutsideProfile("unsupported_instruction")`, not just that the
input-memory parser declines the operand.

| Fixtures | Boundary |
| --- | --- |
| Array and non-array bases, scales 1/2/4/8 | Misaligned displacement 4, aligned negative displacement -8, or RSP as index |
| Both base kinds | Scale 0, 3, or 16 |
| Additional input-memory shapes | No base; 32-bit base/index; RSP destination; store; MOVL/MOVB loads; memory-source ADDQ |

Scale 0/3/16 and an explicit RSP index cannot originate as those SIB
forms in real instruction bytes; they are synthetic rejection sentinels.
R12 is not RSP and is tested positively. The test does not characterize
RSP **as base**, which can route to the separate stack model. Existing
scale-8 array-element, fail-closed, and base-binding checks from #1653
remain in the suite; no code path is made newly reachable here.

These tests use synthetic instruction records. They do not establish
decoder correctness, real-memory alignment or alias safety, caller-memory
effects, or Machine-TV coverage for PY02-D05.

## Reproduce and verify the evidence

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test -p mumei-emit-llvm --lib machine_tv
```

The x86-64 test run ended with `261 passed; 0 failed`. Raw log SHA-256
(before filtering output for display):

| Artifact | SHA-256 |
| --- | --- |
| Machine-TV test output | `338a1a8579538dcec2a2ca31eed5f17dd8f51ff8dc76b3b4868d89b61c2121f7` |
| Clippy output | `3c6d0912aa82923c63c154beecc6b5339e51783aab66e1427384c528725d8cdd` |

For the squash merge, the runbook input is
`patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`.
The merge does not yet exist; the pins below cover the test commits
and the complete reviewed test-only patch. A pin of the full patch
including this document must be recorded outside the patch itself.

For the two individual commits, use
`git diff --binary --full-index <commit>^1 <commit>`. For the reviewed
test-only patch, use
`git diff --binary --full-index fb5b4652fe9f80d6159bcbdb1fe71e654f8c31b3 c178a98d73474be3e1c3e93d00d259457b9cc577 -- mumei-emit-llvm/src/machine_tv_cpu_differential.rs`.

| Scope | SHA-256 of raw patch | Bytes | Git blob SHA of raw patch |
| --- | --- | ---: | --- |
| Initial tests (`2e382fee1ce3c242c8954fd773c71259cc5e9935`) | `38dc16551b2d480bd9b39b0b181a382da51473414bf350a79f580069dc71d038` | 8328 | `e6a3f14c7091f33b4561f8180a12b7be1b3a5202` |
| Review fix (`c178a98d73474be3e1c3e93d00d259457b9cc577`) | `c8c746011f51561e9a9b86f043823d875ec49d6d9b310792ab27baf8da2f4e05` | 1564 | `6805e7f6009d86be08cac55189becd142088d5a2` |
| Complete reviewed test-only patch | `3f11950e168e771ea16bb64f3c99b6d9642c252276e855a4bb7dcf2204a7e7c3` | 8391 | `9c3641a60294c6aa458a77bb417befb615e5370a` |
