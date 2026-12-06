# Machine-TV scale-1 SIB spelling normalization

The [real-byte replay](2026-12-06-machine-tv-real-byte-decode-replay.md)
found that LLVM 17 prints the compiled bytes `48 8b 04 37 c3` as
`movq (%rdi,%rsi), %rax; retq` without the encoded scale 1. The
read-only input-memory parser now maps exactly two address fields to
the same parsed operand as an explicit `,1`. The decoder's output,
profile constraints, memory model and evidence schema are unchanged.

The two spellings share displacement, base, index and width checks.
An empty base or index, a dangling or additional comma, an invalid
scale, RSP as base or index, a 32-bit base or index, and negative or
unaligned displacement still reject. Existing base-only and explicit
scales keep their previous paths. The native-bundle Machine-TV lane can
now lift real bytes that already had an admitted explicit equivalent.
This affects Machine-TV replay verdicts, but not the cached source
verifier: the native-bundle lane reads object bytes and uses a fixed
profile without the project verification cache. Neither a
`VERIFIER_POLICY_VERSION` bump nor a cache-policy-guard waiver applies.

The production decode-to-lift test shares symbolic entry registers
and equates entry memory for the two spellings. Z3 refutes a difference
from `select(mem, rdi + rsi)` in wrapping 64-bit arithmetic, and refutes
a difference between spellings under satisfiable shared inputs.
Dropping the index yields SAT. The generated scale-8 sibling still
lifts. The matrix tests 15 equivalent operand pairs and 21 rejected
operands, including both spellings where applicable. It does not
establish caller bounds or alias safety, nor change PY02-D05.

## Reproduce

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test -p mumei-emit-llvm --lib machine_tv
cargo test --test test_native_bundle array_parameter_
```

## Raw evidence

| Artifact | SHA-256 |
| --- | --- |
| Machine-TV lib test output (273 passed) | `1ac12223111ad9f116063554957cc93a92241022ccb866b55a30264410883af7` |
| Native bundle array-parameter test output (6 passed) | `0eb9fafef58865595341ec46b47c43905b86c832619124c67dd72fe8ceeb9270` |
| Clippy output | `987120162f75d4312ee5eba31440436507da1e9c810aaa22379bdf231e7477e5` |
| Pinned LLVM scale-1 compiler-generated code bytes | `5b5df3869dc46308f50d1e7e38d497e143bb3c001c77de00c6aed51aed2b6189` |

The original [#1692](https://github.com/mumei-lang/mumei/pull/1692)
squash merge is `3bf0bccc0ab34eead6cda8c9753c9acc6a082a14`.
`patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`.

| Scope | SHA-256 of raw patch | Bytes | Git blob SHA |
| --- | --- | ---: | --- |
| #1692 squash merge | `9ba2981712f48b25933d75759c99f26dbfd8443cbedc06f69d68a92964c68126` | 19816 | `b8c26649d42eb8a9d8d42d0605b79fbae362a53c` |
| Normalization implementation and replay tests, commit `32cbbf0e` | `aab96a36974eb26ea355311af0cf1b065cb3096a05e57ac021ef407e70314ff8` | 11528 | `2b761f1b6bc41139b35d37a0c9b3e29e2445bba2` |
