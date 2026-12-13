# Pinned F0 adapter and caller-object contract

This test-only record covers the controlled adapter portion of reopening
condition 2 in [#1746](https://github.com/mumei-lang/mumei/issues/1746).
It does not enable store lifting, alter native admission, or change the
default verifier.

## Digest pins

The tests verify every artifact before decoding it. The exact pins are:

| artifact | SHA-256 |
| --- | --- |
| program.o (both cases) | ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855 |
| program.ll (both cases) | 3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824 |
| adapter executable (both cases) | 5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce |
| case.mm PY03-D01 / PY03-D06 | 3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241 / d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f |
| MANIFEST.md | 7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb |
| four config pins | 0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b; 321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2; 0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7; 36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07 |
| four result pins (D01) | f3fb88919e6531867cef01e9f347bf87f2b21b7c028d5b6affc475d997765db6; d0371db570398902f15e3d6b759b2089a91ac9428435ead77e8e94c697c33e5e; 0c42f53baea947ee7e30ad4f471d8e79d50b1c1319452cbee7297546d64303d6; 16824691e8cbdfc4cebda8a9c476f699bd4ecb426cbba9d1cf7cf68bf7e3bd27 |
| four result pins (D06) | b353b481f81ded0cc7b075b86bdd6b020351b5f852e1a70f9f2238570d8ddeac; f5d394bf9e4bc697efd51e60780c85b955075f513a6755b6e419a44b865feddb; 0872eb0f52cdaf427eca84b3fc4489214e2367879bc2e606d7532fcda556ce31; 55ee48d353c199849258cc01a82daed1385d3795fc8a150a17b1d19ac167c1d5 |

## Adapter machine-language TV

The test checks the linked transfer bytes against program.o and independently
replays main's call preparation (0x4015ad), sret_invoke6, and main's immediate
continuation through stack cleanup (0x401600). The reached indirect call at
0x401c88 reads %rbx, which must name the unique pinned transfer entry (also
named sret_target). The replay verifies:

- the hidden result pointer and six INTEGER arguments, including the incoming
  stack qword, at callee entry;
- call-site alignment, both return addresses, and %rax propagation into main;
- restoration of %rsp and preservation of %rbx, %rbp, and %r12–%r15. The
  verified transfer subset contains no writes to those registers or the stack.

The replay binds its actual call operands to the [#1748 all-path oracle](2026-12-13-machine-tv-f0-all-path-store-entry.md).
For each of eight pinned positive captures, exactly one of five verified
exits supplies the concrete %rax and ordered qword stores. The final 96
modeled bytes agree with the saved object and both guards. The captures
provide final bytes, not a record of dynamic writes.

## Caller-owned object contract

Successful mmap is the contract boundary: it supplies a fresh, writable
96-byte range disjoint from the live stack and capture buffers. The caller
initializes a 32-byte guard, the central 32-byte object, and a second 32-byte
guard, lends only the object to transfer, observes the bytes while the range
is live, and then releases it. Fixed executable byte/operand checks bind
the allocation, object offset, initialization, capture sources, and release
to instruction sites. These checks are not whole-main control-flow replay.
The replay checks overflow-safe bounds, 8-byte alignment, and separation
from its modeled frame. Each transfer store is checked against the live loan
before applying it; a guard write is rejected even if it is later restored
or would leave the guard unchanged.

Negative controls reject target and operand mutations, unsupported call
encodings, bad alignment or continuation, loss of %rbx, incorrect return
pointers, invalid allocation geometry, frame overlap, guard writes, and
stores or observations after release.

## Explicit exclusions

The pinned executable dynamically calls mmap, memset, calloc, memcpy, munmap,
and other libc entry points. Their libc, kernel, loader, allocator, and
process-wide runtime semantics are not verified. The positive path assumes
that libc follows SysV callee-saved rules, calloc succeeds with fresh
disjoint buffers, memset/memcpy affect only their declared ranges, and munmap
releases the mapping after observation. Config parsing, result serialization,
other adapter paths (including injected faults and allocation errors), the
actual stack address, and physical layout of capture buffers are not
replayed. Arbitrary callers, other ABI classes such as SSE/variadic arguments,
and general indirect calls are excluded. The existing transfer domain excludes
its signed-overflow cases. Unsupported shapes fail closed in the test.
The default path, accept-object, and policy version 68 are unchanged;
store lift and PY02-D05 remain no-go.

    cargo test -p mumei-emit-llvm --lib pinned_f0
