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

The negative test checks 14 candidate misreadings for SAT: ignoring the
index or displacement at all four scales, and ignoring scale or swapping
base/index at scales 2/4/8. Each query asks whether the value actually
lifted can differ from the entry-memory value at the wrong address.
These are distinguishability witnesses, not observations of lifter
defects. Dropping scale or swapping base and index at scale 1 cannot
produce an address counterexample; likewise dropping a zero displacement
cannot change the address. The SAT displacement controls use 16 instead.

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
| Machine-TV test output | `17e8393a69ccd2766c4468c2f33cbe1e40a55c966fad578f6bd7c26ea325a8f7` |
| Clippy output | `18b0151aab361b1e450ddebdff1bfa35141510fc37f4c56e1b0dc6628b1b0cd0` |

Test commit: `2e382fee1ce3c242c8954fd773c71259cc5e9935`.
The analysis is committed separately so the test patch pin is not
self-referential:

`patch_digest_input = git diff --binary --full-index <commit>^1 <commit>`

| SHA-256 of raw patch | Bytes | Git blob SHA of raw patch |
| --- | ---: | --- |
| `38dc16551b2d480bd9b39b0b181a382da51473414bf350a79f580069dc71d038` | 8328 | `e6a3f14c7091f33b4561f8180a12b7be1b3a5202` |
