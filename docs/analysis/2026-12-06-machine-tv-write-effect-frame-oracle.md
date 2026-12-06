# Machine-TV test-only write effect frame oracle

This extends the [byte alias oracle](2026-12-06-machine-tv-byte-alias-oracle.md)
for the [caller-memory write gate](2026-12-06-machine-tv-caller-memory-design.md).
It does not implement caller writes in the validator or change admission.

## Frame rule

The oracle takes one small writable span and an ordered trace of
little-endian writes of zero to eight bytes. It checks every touched
wrapping address against the span, then applies the trace in order.
A rejected trace returns its first forbidden byte and does not
produce a partial replay; this is an oracle interface, not a claim
that machine writes are transactional. An empty write touches no
addresses, even when its start is outside the frame.

The post-state check compares both sparse maps' keys outside the
writable span, including keys present only before or only after the
write. Outside their union both states have the same default byte,
so the check covers all outside addresses in this concrete model.
The write-footprint check is separate: a same-value write or a write
later restored is invalid if it touched an out-of-frame byte, even
if the post-state check passes.

The tests reject out-of-frame widths and footprints, distinguish
reordered overlapping writes, and check preservation on either side
of a wrapping frame. Modified and newly present outside bytes serve
as negative controls for the post-state check. Wrap here is
arithmetic in a concrete oracle; it does not authorize an ABI
object spanning the wrap.

## Compare with production

The existing Machine-TV element model agrees with the oracle's
entry qword for an array load. The comparison binds the array
pointer, initial element and proposed write value to the fixture's
concrete pre-state and checks that those constraints are satisfiable.
For the write side, pinned bytes `48 89 0e 48 8b 06 c3` decode as
`movq %rcx, (%rsi); movq (%rsi), %rax; retq`. A write then read of
that cell changes the value in the oracle; production rejects the
decoded sequence as outside profile. This is agreement for the
read-only entry value and a difference in supported operations, not
a failed production post-state comparison. No admitted production
caller-write post-state exists to compare.

The source-visible write-effect specification, end-to-end frame
proof, ABI/FFI bounds and bounded aggregate evidence are still
missing. PY02-D05 remains principled non-acceptance.
In particular, the oracle tests caller memory only; the validator's
separate stack and result-buffer store paths are not caller-write
evidence.

## Reproduce

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test -p mumei-emit-llvm --lib machine_tv
```

| Raw output | SHA-256 |
| --- | --- |
| Machine-TV lib tests (280 passed; 3 new frame tests) | `284588bc35be00ecebd93e5a2a32a191666b9cfab94a47ecedd9e624052898e9` |
| Clippy | `e1d810a16c45ea0d66eeb358abfc2eb5bd3c4039929bbe18b964e6d8e710489f` |

The implementation commit `ffa82dba` differs from its parent by
11,360 bytes in `git diff --binary --full-index ffa82dba^1 ffa82dba`:
SHA-256 `f052f2ff968acd1f48d0987bcfbc974562785935d1e3eefe1e2feca777a12682`,
Git blob SHA `82355f2c6173b369bfe24ba51eb6d3b369fd1d69`.
