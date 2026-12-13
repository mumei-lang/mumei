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
| adapter executable (both cases) | 5be27c1aa24ad82366d6eb8a715e5dd4547f7b1800a105313f1fbbc3d0833fce |
| case.mm PY03-D01 / PY03-D06 | 3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241 / d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f |
| MANIFEST.md | 7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb |
| four config pins | 0281f12d4c1a180bcbda277cd163785a4df6c1f34b9f847cafda16af0435d25b; 321e2f6f3a3c9f1cacec08f9f8d5f4b6a4e6d014ecff2e4bb98816f6bc4dc9a2; 0bcdab095c98fbc9b3ef21a69aa2cffe2a4e11f61c3fbfb1c2128f1046d5e3c7; 36b13abde161cda4fb8afa20cf0364a7ac695e1bade270a2726f5d8aa6d94f07 |
| four result pins (D01) | f3fb88919e6531867cef01e9f347bf87f2b21b7c028d5b6affc475d997765db; d0371db570398902f15e3d6b759b2089a91ac9428435ead77e8e94c697c33e5e; 0c42f53baea947ee7e30ad4f471d8e79d50b1c1319452cbee7297546d64303d6; 16824691e8cbdfc4cebda8a9c476f699bd4ecb426cbba9d1cf7cf68bf7e3bd27 |
| four result pins (D06) | b353b481f81ded0cc7b075b86bdd6b020351b5f852e1a70f9f2238570d8ddeac; f5d394bf9e4bc697efd51e60780c85b955075f513a6755b6e419a44b865feddb; 0872eb0f52cdaf427eca84b3fc4489214e2367879bc2e606d7532fcda556ce31; 55ee48d353c199849258cc01a82daed1385d3795fc8a150a17b1d19ac167c1d5 |

## Adapter machine-language TV

The test independently decodes the pinned executable and checks the linked
transfer bytes against program.o. It resolves sret_target to the same address
as transfer, checks the executed main dispatch, and interprets the reached
call *%rbx wrapper. The wrapper replay verifies:

- the hidden result pointer and six INTEGER arguments, including the incoming
  stack qword, at callee entry;
- the 16-byte stack reservation, callee-entry alignment, return address, and
  rax propagation;
- restoration of rsp and rbx after the call.

The wrapper replay is composed with the five all-path exits established by
the PR7 test in the same pinned program.o slice. All eight positive captures
also pass the result/object checks.

## Caller-owned object contract

The pinned successful configuration describes a 96-byte mmap-bounded
allocation: 32 bytes before guard, 32-byte result object, and 32 bytes after
guard. The test checks overflow-safe range construction, 8-byte alignment,
initialization, call execution, post-call capture completion, unchanged outer
guard, expected four-leaf result bytes, and rax equal to the borrowed object
pointer. A small lifetime model rejects stores after release and stores outside
the object, including one-byte boundary crossings. The static adapter replay
also checks that its spill slots are in the modeled call scratch range and
disjoint from the object allocation.

Negative controls mutate wrapper bytes, target dispatch, allocation geometry,
returned pointer, alignment, guard bytes, frame overlap, and release lifetime;
each is rejected at the specific contract boundary.

## Explicit exclusions

The pinned executable dynamically calls mmap, memset, calloc, memcpy, munmap,
and other libc entry points. Their libc, kernel, loader, allocator, and
process-wide runtime semantics are therefore an explicit contract assumption,
not machine-TV evidence here. The test does not establish arbitrary callers,
arbitrary function pointers, arbitrary ABI classes, SSE/variadic arguments, or
indirect calls other than the reached call *%rbx whose target is resolved above.
Runtime stack-map facts outside the modeled wrapper scratch range are also
excluded. Unsupported shapes remain fail-closed. accept-object, the default
path, and policy version 68 are unchanged.

    cargo test -p mumei-emit-llvm --lib pinned_f0
