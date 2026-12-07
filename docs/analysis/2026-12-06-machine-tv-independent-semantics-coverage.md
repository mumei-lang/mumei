# Machine-TV admitted scalar forms: independent semantics coverage

This v0.7.4 readiness pilot compares the existing lifter against separate
architectural expressions over symbolic inputs. It adds no instruction
admission and does not change the evidence schema. Tests use synthetic
instruction records; they do not prove decoding from object bytes, full
instruction-state equivalence, or equivalent behavior for every x86-64
form. See the [form and observable inventory](../MACHINE_TV_INDEPENDENT_SEMANTICS.md#current-proved-slice).

The new checks cover carry/borrow including sign-extended immediates, byte
comparison and flag consumers, 32-bit destination writes, implicit
accumulator conversions, register multiplication, and immediate/implicit/
CL count handling for shifts. Wrong references that drop the incoming
carry, omit the CL mask, or use incorrect upper bits have satisfiable
counterexamples. These are test sensitivity controls, not benchmark
defects or measurements.

## Cases that cannot reach a completed lift

| Reason | Tested cases |
| --- | --- |
| `unsupported_instruction` | `adcl`, 32-bit source with `sbbq`, `%dl` as a shift count, 32-bit `shrdl`, three-operand `imull`, 64-bit destination spelled with `movsbl`, and explicit operands on `cltd` |
| `unsupported_flags` | Integer parity after byte CMP; carry after a nonzero shift; ZF after a symbolic CL shift when zero and nonzero counts are both possible; carry/borrow input after INC or IMUL |
| Existing SIB rejections (not widened here) | Negative or non-qword-aligned displacement, RSP index, unencodable scale, input-memory writes, and width-variant input loads |

The immediate IMUL spelling with two textual operands is not counted as a
decoded form. LLVM 17 prints both destination-as-source encodings with three
operands: `6b ff fd` as `imull $-3, %edi, %edi` (rejected), and
`48 6b ff fd` as `imulq $-3, %rdi, %rdi` (admitted). The lifter-only
two-operand shorthand is not used for the new coverage claim.

Quotient/remainder results and selected stack-source ALU forms have finite
CPU observations, not independent symbolic proofs. Memory fallback address
agreement for every non-8 SIB scale and caller-memory modeling are separate
work. Neither an unmodeled flag nor a rejected form is counted as proved.

## Reproduce

```sh
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test -p mumei-emit-llvm --lib machine_tv
```

The CPU/differential and symbolic pilot module is enabled on x86-64 test
builds. A symbolic check expects UNSAT for a proposed difference; a
wrong-reference control expects SAT.

## Prior evidence pins

`patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`

| PR | Merge | SHA-256 of raw patch bytes | Bytes | Git blob SHA of raw patch bytes |
| --- | --- | --- | ---: | --- |
| [#1653](https://github.com/mumei-lang/mumei/pull/1653) | `6411d4d2916b4e8319b62fe3f1bcf733a3070e41` | `0ae0c56f49361ee16bc391317ab3986db596ed60cb759ffab4c27a86f6c26994` | 18010 | `01f301404f4b5545e11c1970e6d44322c5784b8f` |
| [#1655](https://github.com/mumei-lang/mumei/pull/1655) | `20eb7e64f0a6d97e51cdb2f0ca559bad44f1bc39` | `4a74e724745643ca8f9b063a5d81eb74829926d05223354ad9837d0f5af6798b` | 13961 | `4464d44ba9e63836ee251b07fdcf84e8c0a3f0cf` |
