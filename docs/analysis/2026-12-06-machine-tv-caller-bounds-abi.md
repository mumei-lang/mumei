# Machine-TV caller bounds and ABI prerequisites

This v0.7.4 design record refines the
[caller-memory gate](2026-12-06-machine-tv-caller-memory-design.md).
It describes the current read-only convention and the evidence a
future bounded caller-memory experiment would need. It changes no
admission or ABI contract.

## Current convention and proof scope

- **ABI.** On the pinned `x86_64-unknown-linux-gnu` SysV target, an
  admitted `[i64]` formal is the LLVM literal, unpacked, address-space-0
  descriptor `{ i64, ptr }`: length in elements first, data pointer
  second. The lifter consumes two consecutive INTEGER argument
  registers in the order RDI, RSI, RDX, RCX, R8, R9; preceding integer
  leaves and a hidden sret pointer, when applicable, use slots first.
  `array_param_register_layout_fits` permits at most one array and
  requires both descriptor fields to fit in registers. The integration
  fixture `read_at([i64], i64)` binds length to RDI, pointer to RSI and
  signed index to RDX. This is not a generic cross-language array
  representation, and no spilling convention is proposed here.
- **Logical bounds.** `codegen/driver.rs` extracts length and data;
  `codegen/expr_emit.rs` checks signed `0 <= i < len`, loads on the
  safe edge and produces zero on the other edge. Source requires
  clauses can restrict which calls are part of the equivalence claim,
  even if generated out-of-range code returns zero. The LLVM TV
  encoder's `memory_in_bounds_len` records a guarded logical element
  obligation. Machine-TV reasons about decoded conditional paths and
  return comparisons, but its input-memory lift does not attach an
  independent byte-access validity obligation to each executed load.
- **Trusted producers.** `array_param_len_nonnegative` relies on
  in-language producers; it is not an FFI runtime check. The existing
  descriptor and index test do not establish the allocation extent,
  pointer lifetime, backing-object identity, alignment, permissions or
  separation from the callee frame. Machine-TV reports ABI runtime
  semantics, input-memory base alignment and separation as unchecked.

## Proposed boundary for one bounded read-only buffer

The caller must supply one live, contiguous object with initialized
readable i64 contents, matching pointer and length, an explicit
alignment guarantee, and no overlapping callee frame or mutable,
volatile, atomic or concurrent access through another pointer during
the borrow. The representation and call site must agree on signed
64-bit element count, 64-bit pointer, eight-byte stride and
little-endian byte order. Approve a finite maximum element count
before implementing the experiment.

Use a wider integer reference or checked operations to prove, not
assume, each of the following:

1. `0 <= len <= cap`; `extent = len * 8` and the exclusive end
   `base + extent` are representable without wrap. The trusted
   allocation covers that full half-open interval. A nonempty region
   also needs a valid pointer and the required alignment. Zero
   length has no dereference permission, regardless of the pointer
   value accepted by the future boundary contract.
2. For every executed nonempty access of width `w`, derive an
   offset from the decoded base/index/scale/displacement without
   truncation; prove `0 <= offset <= extent` and
   `w <= extent - offset`. The resulting address must agree with
   the hardware effective address; a modulo match by itself cannot
   discharge the checked bounds. In the first slice, admit no
   address outside the supplied object's range in the research model.
3. Prove those conditions on **all feasible machine paths**, not
   merely on paths whose load affects a return value. For each load,
   either a validated runtime guard excludes the bad paths or the
   proved caller contract makes the load safe before the call.
   A check after a load, or a guard using an index or width different
   from the executed access, does not count.

At a foreign boundary there is no reliable general allocation test
from an arbitrary raw pointer and claimed length. Require either a
wrapper that obtains trusted extent, lifetime and access rights from
a validated borrow or handle, or an explicitly trusted caller
contract, scoped as such in the evidence. Reject unverifiable raw
descriptors from the proposed slice. Checking arithmetic, non-null
and alignment alone is not a substitute for proving a live readable
object. Testing inaccessible or malformed cases should target the
checked adapter or independent oracle, not dereference fabricated
pointers.

## Real-byte checkpoint and remaining evidence

The existing accepted `ARRAY_PARAM_MODULE` fixture emitted
`cmpq %rdi, %rdx; jge`, then `testq %rdx, %rdx; js`, before the
`48 8b 04 d6` scale-8 load from `(%rsi,%rdx,8)`. The bypass returns
zero. This confirms logical guard lowering and descriptor register
order on **one** object. The production replay reported
`read_at: equivalent_within_profile` and listed
`abi_runtime_semantics`, `input_memory_frame_separation_validation`
and `input_memory_base_alignment_validation` under
`checks_not_performed`. The real disassembly does not show a
null/extent/overflow check, nor does the IR load's printed alignment
prove the actual caller supplied an aligned pointer.

| Required evidence | Status |
| --- | --- |
| Pin the source/LLVM/object ABI and check the caller's descriptor construction and lifetime across the real call boundary, including FFI or an explicit FFI exclusion. | Callee registers and logical guard observed on one object; end-to-end producer/adapter evidence missing. |
| Independently compare checked extents to every executed byte access, with first/last, empty, negative index/length, one-past, truncated extent, misalignment, `len*8` overflow, `base+extent` overflow and width-crossing controls. | No production access-validity proof. Test-only wrap/alias evidence does not discharge bounds. |
| Compare emitted paths to an independent guarded-byte reference, with missing/late/wrong-signed guards, wrong stride or width, and unused out-of-range reads as negative controls. | One emitted positive case only; no guarded-byte proof or negative-control campaign at this boundary. |
| Establish admitted-slice alias coherence, source-visible write effects if applicable, and an independent bounded loop/aggregate comparison on the same checked ABI. | Not met. Keep `sum(k, ...)` bounded or explicitly unsupported. |

These conditions do not reopen PY02-D05; **principled non-acceptance
remains**.

## Reproduce the observed fixture

Run in a clean worktree at `12b13f36` with LLVM 17 and Z3 4.14.1,
using a fresh evidence directory:

```sh
evidence="$HOME/mumei-caller-bounds-evidence"
mkdir -p "$evidence"
sed -n '/^const ARRAY_PARAM_MODULE:/,/^"#;/ { /^const /d; /^"#;/d; p; }' \
  tests/test_native_bundle.rs > "$evidence/source.mm"
cargo run -- native-bundle build "$evidence/source.mm" -o "$evidence/bundle"
sed -n '/^define .*@read_at(/,/^}/p' "$evidence/bundle/program.ll" \
  > "$evidence/read-at-ir.log"
llvm-objdump-17 -d --disassemble-symbols=read_at "$evidence/bundle/program.o" \
  > "$evidence/read-at-objdump.log"
id=$(sha256sum "$evidence/bundle/native-bundle.json" | cut -d' ' -f1)
cargo run --quiet -- native-bundle recheck-machine-tv --expected-build-id "$id" \
  --json "$evidence/bundle" "$evidence/source.mm" > "$evidence/read-at-machine-tv.log"
```

| Artifact | SHA-256 |
| --- | --- |
| Fixture source | `d301293e432199e3d41f45a3b516482b4fb266976dacd5c02f6ca20872e17533` |
| Object | `382f42f418f2eca94c9e45b099358edef41f8c9fd607873e83cd98357b24bbb5` |
| Extracted IR | `d417f677464dd39dbfefb8d39583ae40884db7eeb269e606681db65745414e89` |
| Disassembly (contains object path) | `b79ca772475d8d3aeb6dd84abac664191c66e8baff1290a228d86e56c43007bd` |
| Machine-TV JSON (contains bundle identity) | `84de79fa460249ae995e2f9e819152966f8d888187a19706dabb7d17ddb7585b` |

The starting [#1693](https://github.com/mumei-lang/mumei/pull/1693)
squash merge is `e1db39bc3b1f5b5205b3a8cf7b04896c77543f85`.
Its `git diff --binary --full-index <merge>^1 <merge>` patch has
SHA-256 `62f3b46f8abe52a1178e7c41e1a8f8330e61c9818d6302f96675bf6363ac7532`,
6,012 bytes and Git blob SHA `2f8834826912bfde7cd737dd7fc91c32d4046826`.
