# F0 caller-frame preservation across the pinned sret call

**Result:** The controlled call slice preserves every byte outside its
result-object loan and call-stack scratch, under the frame and allocation
contract below. The immediately following `main` instruction writes one
explicit observation word. This is test-only evidence for the pinned
adapter, not a production store-lift or native-admission decision.

## Digest pins

Both PY03-D01 and PY03-D06 use the same executable and linked `transfer`.
The tests check the linked symbol against the pinned object and reuse the
[all-path source/IR comparison](2026-12-13-machine-tv-f0-all-path-store-entry.md)
and all eight [saved adapter captures](2026-12-13-machine-tv-f0-adapter-caller-contract.md).

| Input | SHA-256 |
| --- | --- |
| `adapter-executable` (both cases) | `5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce` |
| `program.o` (both cases) | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| `program.ll` (both cases) | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| [Controlled-adapter manifest](../evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md) | `7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb` |

## Complete write footprint

Let `S` denote `%rsp` at `main+0x4bd` (`0x4015ad`), and let
`O` denote the aligned hidden result pointer. The replay uses normalized
addresses with the same alignment and carries the six inputs and incoming
callee-saved values as distinct opaque tokens, except RBX, which holds
`O` at setup. Only explicit stack
operations can change `%rsp`. The argument values do not decide the
adapter's control flow or write addresses. The pinned prologue's
`0x118`-byte allocation and six qword saves, plus the incoming return
word, account for the protected `[S,S+0x150)` range. The separate
`[S-0x38,S)` range is reserved as disposable call scratch.

All intervals below are half-open. Every listed write is eight bytes.
There are no other writes in the decoded slice before returning to
`0x4015ea`; the reached transfer prefix has only register operations,
branches and one stack **load**, and its independently decoded tail
implements the four stores and a return.

| Instruction address | Destination | Purpose |
| --- | --- | --- |
| `0x4015ad`, `0x4015be` | `S-0x08`, `S-0x10` | Stack arguments |
| `0x4015e5` | `S-0x18` | Return address into main |
| `0x401c60` | `S-0x20` | Wrapper's saved RBX |
| `0x401c84` | `S-0x30` | Transfer's stack argument |
| `0x401c88` | `S-0x38` | Return address into wrapper |
| `0x401ceb`, `0x401cee`, `0x401cf2`, `0x401cf6` | `O`, `O+8`, `O+16`, `O+24` | Transfer's ordered result stores |

The same adapter replay composes with each of the five partitioned
feasible transfer exits already proved on the #1748 domain. The solver
checks that each exit's store base equals the passed object pointer,
and the trace checker checks the byte intervals, not just the store starts.
No write intersects the protected caller frame, either guard
(`[O-32,O)` and `[O+32,O+64)`), or any of the four observation buffers.
For arbitrary initial contents, that implies every byte outside the
footprint is unchanged; there is no assumption that disallowed writes
would be visible in a before/after snapshot. This argument depends on the
relative address calculation and disjointness premises, not on the
synthetic addresses used to represent them.

After return, pinned `main` writes `1` to `[S+0x28,S+0x30)` at
`0x4015ea` to report that the call executed. This is a caller write, not
part of the loan or a preserved word after that instruction. The
checker admits precisely that post-return write and checks through
stack cleanup at `0x401600`. The other caller bytes and all four
heap observation buffers remain unchanged through that cleanup.

Negative checks include byte mutations that move a wrapper write below
the scratch area or into a caller slot, mutate the marker displacement,
and overlap an observation buffer with a saved caller word, another
observation buffer, or the mapping's last byte. A same-value write into
the caller frame and a guard write followed by a putative restoring
write are rejected on write location, even if final data would match.

## Explicit premises and exclusions

- The positive adapter branch has reached the pinned setup instruction,
  with the stack pointer aligned, the prologue frame live, the input
  slots populated, the scratch area reserved and writable, and all
  address arithmetic non-wrapping.
- Successful `mmap` supplies the live, writable 96-byte requested
  region. Four successful size-32 `calloc` calls provide fresh, live,
  mutually disjoint buffers. The mapping, buffers, and full live stack
  region are disjoint. Fixed ELF operand and call-site checks bind
  these allocations to the positive case; the saved results do not
  reveal their physical addresses.
- Before setup, `memset` and `memcpy` affect only their declared
  destinations; the initial pre-object copy is already complete.
  Later observation and `munmap` are outside the write interval.
  External calls and the entry environment obey SysV conventions.
- Executable code is the pinned image and is not concurrently modified.
  There are no asynchronous writers to the modeled regions. The
  #1748 input domain excludes signed-overflow cases. The call path
  excludes faults and allocation failures.

The test does not prove real process-stack placement, unread or hidden
allocator metadata, page-rounded mapping extent, libc/kernel behavior,
whole-`main` reachability, or arbitrary callers and ABI shapes. The
captures corroborate the final 96 bytes only; all-path write counts
come from instruction replay, not dynamic capture. Default verification,
`accept-object`, admission, and policy version 68 are unchanged.

```sh
cargo test -p mumei-emit-llvm --lib pinned_f0
```
