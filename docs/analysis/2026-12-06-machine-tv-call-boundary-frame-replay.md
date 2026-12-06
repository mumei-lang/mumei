# Machine-TV call-boundary and frame replay

This implements the fixture and independent interval checks proposed
in [#1700](2026-12-06-machine-tv-caller-abi-alignment-frame-verification.md).
The replay is test-only. It neither checks a runtime borrow nor
changes admission, instruction coverage or store lifting.

## Pinned call shape

The ELF x86-64 assembly fixture has a direct, intra-section CALL
with no relocation. The wrapper takes `(base, len, index)` in
RDI/RSI/RDX, subtracts 8 from RSP, and exchanges RDI and RSI to
pass `{len, base}, index` to the callee. The independent byte
extractor resolves CALL from the next PC plus its signed displacement,
requires the target to be the post-wrapper instruction boundary, and
checks both signed guards target the return at offset `0x2b`.
The callee spills and reloads the index at entry RSP minus 8,
returns zero if the signed index is negative or at least the length,
and otherwise loads eight bytes at `base + 8*index`.

With a supplied wrapper entry RSP of `0x1008` and inputs
`(0x2000,3,2)`, replay derives callee entry RSP `0xff8` after
the CALL's implicit push, and arguments `(3,0x2000,2)` in
RDI/RSI/RDX. The protected interval reserves the whole 128-byte red
zone plus the return-address word: `[0xf78,0x1000)`, including the
actual spill `[0xff0,0xff8)`. The caller buffer is
`[0x2000,0x2018)`; the load is `[0x2010,0x2018)`. These are
supplied replay inputs and derived addresses, not observed process
registers. The production decoder independently agrees on instruction
starts, and the existing scalar return-value checker reports both
red-zone frame memory and input-memory use for the callee. Those
production models do not establish physical separation.

## Independent checks and limits

Compare checked half-open interval arithmetic against byte-set
enumeration in a widened common address space, never against two
disjoint SMT stores. Controls cover adjacency on both sides, a
one-byte conflict, full overlap, a conflict in just the protected
red zone, and omitted-return-slot and pre-CALL-RSP mistakes that turn
an overlap into an apparent non-overlap. Check both the base and
effective load alignment and reject unrepresentable ends and stack
underflow. Small signed lengths are bounded to four elements;
negative or larger lengths fail before the replay. Negative indices
and indices at or above length cannot enter the load branch. Empty
buffers have no load. An aligned base with a misaligned effective
address is impossible for this scale-8 zero-displacement load;
exercise it as a separate oracle control, not as an observed path.

The extractor is restricted to this wrapper and leaf shape, not an
x86 emulator. Incorrect branch targets and changed operands are
rejected, as are shapes beyond its fixed instruction sequence. No
nested calls, allocated/dynamic frames, incoming stack arguments,
sret, asynchronous frame use or caller writes are present. The
fixture reserves the red zone conservatively; a buffer inside that
reservation need not intersect the spill to fail. Bad descriptors
are checked arithmetically and never dereferenced. No claim is made
about arbitrary binaries, path coverage beyond this shape, or the
existence, lifetime, ownership or initialization of an FFI object.
PY02-D05 remains principled non-acceptance.

## Reproduce the bytes

From the repository root, with LLVM 17.0.6:

```sh
llvm-mc-17 -triple=x86_64-unknown-linux-gnu -filetype=obj \
  mumei-emit-llvm/src/machine_tv_call_boundary_frame_replay.s -o call-boundary.o
llvm-objdump-17 -dr call-boundary.o
objdump -d call-boundary.o
llvm-objcopy-17 --dump-section .text=call-boundary.bin call-boundary.o
sha256sum call-boundary.bin
cargo test -p mumei-emit-llvm --lib machine_tv
```

The 44 section bytes embedded in the test have SHA-256
`e309ab86c07dbccbefef39e32fb15d1548d57a8c283f8ac07cc7756d622c7c07`.
The Rust tests use those bytes directly; they do not invoke the
assembler or execute the fixture.
GNU and LLVM objdump agree on all 14 instruction starts and byte
sequences; this cross-check does not verify the interval proof or
the caller's runtime state.

| Check | Result | Raw log SHA-256 |
| --- | --- | --- |
| `llvm-objdump-17 -dr` | Direct CALL to `0x11`; no relocations | `05a8522d13a937ef8d6b33fa123a384e12a7c8dfab0dca87378b630ae3ccff02` |
| `cargo test -p mumei-emit-llvm --lib machine_tv` | 286 passed, including three replay tests | `269ff28123be6b71accff346b756288c6cbb65ff11c54a7fd11afb3120e35b01` |
| `cargo clippy --all-targets -- -D warnings` | exit 0 | `281ee64a89e9ce92aac403f839a4888d6c19f5b85d04515d7780776be29b5814` |
