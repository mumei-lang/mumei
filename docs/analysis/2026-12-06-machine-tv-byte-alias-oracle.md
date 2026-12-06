# Machine-TV byte alias oracle

This v0.7.4 readiness experiment implements part of the
[caller-memory design in #1693](2026-12-06-machine-tv-caller-memory-design.md).
The oracle is test-only. Neither the validator nor the admitted
instruction, memory, or contract profile changes.

## Reference

The oracle enumerates the byte positions of each small span using
wrapping 64-bit addition. Two spans overlap exactly when they share
a byte position; a zero-byte span shares no positions. A sparse map
stores concrete bytes, with zero as the chosen default for these
fixtures. Reads and writes of up to eight bytes use little-endian
composition. Writes update only enumerated bytes; later writes win
where they overlap. The reference uses neither the production SIB
parser nor its Z3 qword/element arrays.

The tests cover empty spans and writes, exact aliases, adjacent
spans, partial overlap, mixed widths, crossing the highest byte
address, write order, and untouched neighbor bytes. An empty result
or a wrapped address does not authorize any actual pointer access.

## Comparison with the current lifter

The comparison lifts synthetic instructions against the existing
array fixture, constrains selected entry registers and copies oracle
read values into the corresponding model cells. The reference itself
is concrete; solver results characterize only the pinned pre-states
and the constraints stated below.

| Case | Byte oracle | Production model in the test |
| --- | --- | --- |
| Disjoint aligned array elements 0 and 1 | Adjacent qwords can differ and read their seeded bytes. | Under a satisfiable shared pre-state, a difference from either expected read is UNSAT. |
| Array element indices 0 and 2^61 | At scale 8 they map to exactly the same bytes modulo 2^64. | The element keys remain distinct; unequal values are SAT without a caller bound excluding the wrapped index. |
| Distinct fallback expressions with equal byte starts | Both reads observe exactly the same bytes. | Under a satisfiable shared pre-state, a difference from the seeded cell is UNSAT. |
| Fallback starts four bytes apart, with the first qword wrapping | The high four bytes of the first read equal the low four of the second read. | Separate qword keys need not share those bytes; an overlap mismatch is SAT. |

The two SAT mismatch witnesses describe limitations of the reduced
models, not incorrect acceptance of an in-bounds program. The
comparison does not assert that the wrapped or overlapping access
would be a valid caller access. Production still rejects input
stores and selected width-variant memory loads; the test-only byte
store is not a caller-visible write or effect-frame implementation.

## Remaining gates

The reference supplies overlap and read/write controls for a bounded
concrete slice. It does not connect wrapped offsets to a valid ABI
object, prove caller bounds or an effect frame, or align loop and
bounded `sum` semantics. Those prerequisites are still missing.
PY02-D05 remains principled non-acceptance; this report does not
reopen that decision.

## Reproduce and pin

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test -p mumei-emit-llvm --lib machine_tv
```

| Raw output | SHA-256 |
| --- | --- |
| Clippy | `ab548eb18c48dd78853dc2af7387972c1a76f8c73dd11c4721496b1797cd3424` |
| Machine-TV lib tests (276 passed, including four oracle tests) | `c57e3664600bf8ed953694d4b3bc9c81edcacb61f9daa0ca41647c67ef921a6f` |

`patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`

| Scope | Commit | SHA-256 of raw patch | Bytes | Git blob SHA |
| --- | --- | --- | ---: | --- |
| #1693 squash merge | `e1db39bc3b1f5b5205b3a8cf7b04896c77543f85` | `62f3b46f8abe52a1178e7c41e1a8f8330e61c9818d6302f96675bf6363ac7532` | 6012 | `2f8834826912bfde7cd737dd7fc91c32d4046826` |
| Oracle and comparison tests | `e1d2a968` | `a646bfbe276d057141c04bba6578ecc5e5dc7fbafd2f2f37eede2053cbbdb0af` | 8039 | `b0bbc43774ce58c69eea345ef0291ae42824c722` |
