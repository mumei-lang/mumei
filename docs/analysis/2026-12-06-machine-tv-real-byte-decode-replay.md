# Machine-TV real-byte decode replay

**Follow-up:** The original mismatch and run below are historical.
[Scale-1 normalization](2026-12-06-machine-tv-scale-one-sib-normalization.md)
now makes the pinned compiled load lift with the same semantics as its
explicit-scale record. The raw artifacts and pins below remain those
of the original replay.

This v0.7.4 readiness check connects selected synthetic records from
[#1688](https://github.com/mumei-lang/mumei/pull/1688) and
[#1689](https://github.com/mumei-lang/mumei/pull/1689) to the production
x86-64 decoder. It changes neither decoding nor lifting, and adds no
instruction admission or symbolic semantics coverage.

## Results and limits

LLVM 17.0.6 compiled one IR fixture to an object. Its module assembly
selects exact encodings for the comparison; two ordinary IR loads
separately exercise compiler instruction selection without assembly.
The x86-64 Rust tests read pinned section bytes and call the production
`machine_tv::disassemble` at nonzero addresses. They need no external
assembler or objdump at test time.

| Symbolic inventory row | Real-byte records checked |
| --- | --- |
| Integer ALU | q/l add/sub, bitwise operations, inc/dec, neg/not; signed imm32 boundary; carry/borrow with register and negative immediate; one-, two-, and three-operand multiplication forms already covered in the pilot |
| Flag consumers | q/l/b CMP and TEST operand records; the tested SETcc spellings; q/l CMOV; one short JE displacement |
| Width conversion | register MOVZBL/MOVSBL/MOVZBQ/MOVSBQ, CLTD and CQTO |
| Shifts | q/l SHL/SHR/SAR with implicit, immediate and CL counts; q SHLD/SHRD with immediate and CL counts |
| SIB input memory | Two array-bound scale-8 source forms and all nine fallback source forms from #1689; separately compiled scale-8 and scale-1 loads |

The tests compare mnemonic and operand fields for 103 records from
`.text.replay`. The branch label resolves to the relative displacement
`0`, and two scale-1 records are printed without the scale field. The
two compiler-selected functions contribute two decoded records each,
with their byte offsets checked. GNU objdump 2.38 and LLVM objdump 17
agreed on the instruction offsets and byte slices across all 107
records. GNU prints an explicit scale 1 in the three relevant SIB
records, whereas LLVM omits it. LLVM objdump is a second interface to
LLVM, not an independent decoder implementation.

**Confirmed boundary mismatch, not fixed:** The compiler-selected
`48 8b 04 37 c3` function decodes as `movq (%rdi,%rsi), %rax; retq`.
`parse_input_memory_operand` accepts a single base or exactly three
address fields; the two-field scale-1 record does not match and the
complete lift returns `OutsideProfile("unsupported_instruction")`.
The same decoded records with only `,1` restored pass lifting. The
compiler-selected scale-8 sibling (`48 8b 44 f7 10 c3`) passes without
editing the decoded records. The existing symbolic scale-1 proof is
about the explicit-scale synthetic record, not admission of real
scale-1 code. This is fail-closed in the tested case, not a false
acceptance. The non-array-byte GEP and element GEP are LLVM IR
fixtures, not claims about how often the Mumei emitter generates them.

Beyond the two focused lift controls, this replay compares records,
not symbolic state transitions or whole assembly sequences. It does
not validate every spelling, encoding, operand, flag, path or memory
shape in the inventory, nor establish caller bounds, byte overlap,
write effects, or PY02-D05 acceptance.

## Unencodable, canonicalized, and untested forms

- An explicit RSP index with a base, scales 0/3/16, and a variable
  single-shift count in DL do not assemble in these LLVM 17 probes.
  Unextended SIB index bits encoding RSP instead mean no index. R12
  is encodable and present in the replay.
- These LLVM 17 probes canonicalize unsuffixed q-width `shld`/`shrd`
  to `shldq`/`shrdq`, two-operand immediate `imull` to a
  three-operand record, and explicit `shrl $1, %edi` to implicit
  count 1. The q-width aliases and explicit count spelling do not
  receive separate replay credit. An encodable three-operand `imull`
  is not thereby admitted.
- Negative or misaligned displacements, no-base SIB, 32-bit address
  size, and width-variant memory loads are not classified as
  unencodable. This replay does not check all of their rejection
  paths. Their synthetic profile checks remain separate.

## Reproduce

```sh
src=mumei-emit-llvm/src/machine_tv_decode_replay
llc-17 -O2 -filetype=obj "$src.ll" -o "$HOME/mumei-decode-replay.o"
llvm-objcopy-17 \
  --dump-section .text.replay="$HOME/mumei-decode-fixture.bin" \
  --dump-section .text.codegen="$HOME/mumei-decode-codegen.bin" \
  --dump-section .text.codegen_scale1="$HOME/mumei-decode-codegen-scale1.bin" \
  "$HOME/mumei-decode-replay.o"
objdump -dw "$HOME/mumei-decode-replay.o" > "$HOME/mumei-decode-objdump.log"
llvm-objdump-17 -d "$HOME/mumei-decode-replay.o" > "$HOME/mumei-decode-llvm-objdump.log"
python3 - <<'PY'
from pathlib import Path
pinned = Path("mumei-emit-llvm/src/machine_tv_decode_replay.hex").read_text().split("\n\n")
names = ["fixture", "codegen", "codegen-scale1"]
assert len(pinned) == len(names)
for section, name in zip(pinned, names):
    assert bytes.fromhex(section) == (Path.home() / f"mumei-decode-{name}.bin").read_bytes()
    print(f"{name}: pinned bytes match")
PY
python3 - <<'PY' > "$HOME/mumei-decode-crosscheck.log"
from pathlib import Path
import re

def read(tool):
    out = {}
    log = Path.home() / f"mumei-decode-{tool}.log"
    for line in log.read_text().splitlines():
        if m := re.fullmatch(r"Disassembly of section (.*):", line):
            current = m[1]
            out[current] = {}
        if m := re.match(r"^\s*([0-9a-f]+):\s*((?:[0-9a-f]{2}\s+)+)(\S.*)", line):
            out[current][int(m[1], 16)] = (bytes.fromhex(m[2]), m[3])
    return out

gnu, llvm = read("objdump"), read("llvm-objdump")
assert gnu.keys() == llvm.keys()
for section in gnu:
    assert {i: b for i, (b, _) in gnu[section].items()} == {
        i: b for i, (b, _) in llvm[section].items()
    }
    print(f"{section}: GNU and LLVM agree on {len(gnu[section])} offsets and byte slices")
for section, offset in [(".text.replay", 0x12a), (".text.replay", 0x138), (".text.codegen_scale1", 0)]:
    gnu_text, llvm_text = gnu[section][offset][1], llvm[section][offset][1]
    assert re.search(r"\([^)]*,1\)", gnu_text)
    assert re.search(r"\(%r\w+,%r\w+\)", llvm_text)
    print(f"{section}+{offset:#x}: GNU {gnu_text}; LLVM {llvm_text}")
PY

{ printf '%s\n' 'shld %cl, %rsi, %rdi' 'shrd %cl, %rsi, %rdi' \
    'imull $-3, %edi' 'shrl $1, %edi' | llvm-mc-17 -triple=x86_64-unknown-linux-gnu -show-encoding
  printf '%s\n' 'movq (%rsi,%rsp,1), %rax' 'movq (%rsi,%rcx,3), %rax' \
    'movq (%rsi,%rcx,16), %rax' 'movq (%rsi,%rcx,0), %rax' 'shrl %dl, %edi' \
    | llvm-mc-17 -triple=x86_64-unknown-linux-gnu -show-encoding
} > "$HOME/mumei-decode-llvm-mc.log" 2>&1  # last probe intentionally exits 1

export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings > "$HOME/mumei-decode-replay-clippy.log" 2>&1
cargo test -p mumei-emit-llvm --lib machine_tv > "$HOME/mumei-decode-replay-tests.log" 2>&1
```

The Rust run reported `272 passed; 0 failed`; this includes the
assertion that the two-field scale-1 record remains rejected.

| Raw artifact | SHA-256 |
| --- | --- |
| .text.replay (346 bytes) | `e556059c46ff7f2222f30ef500d81c091409518845ff76fcfa664797c5ba6678` |
| .text.codegen (6 bytes) | `5355674e2037227ddf6bca97d4836db29a983129b26f552369e2e11c2b00fdc0` |
| .text.codegen_scale1 (5 bytes) | `5b5df3869dc46308f50d1e7e38d497e143bb3c001c77de00c6aed51aed2b6189` |
| GNU objdump output | `bacf9fc4187df3263eba61c8be9a7cba7a9e6ec50539a2a137d6e18adb55b113` |
| LLVM objdump output | `2fd68066b363873ec06481719ee3b3b5d8f9cc43577c044c6f80ac9aceee18ca` |
| GNU/LLVM cross-check output | `9d8d2f65595a5232d2e00daa033fc93dad11464afed9e2966699350ddc63dde0` |
| LLVM MC probes | `0da31db526a13f7d81f7c5d0e66e11e5c4ea5e1b3975030e359e2a973d578345` |
| Machine-TV test output | `5f5133225a82e1947144b0ce81fe30698797ed9eea846b142fd1094512d90076` |
| Clippy output | `df9573c2049ec7e2f8bd8650b5c9f93ccd097d0ffaacbc31a7eeed85bd1bb656` |

## Patch pin

The runbook merge input is
`patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`.
Before merging, the pin below covers test, fixture and inventory commit
`866f49fd6819efde42ef47834b98a9e8c3fee8b9`, using the same command
with that commit in place of `<merge>`. It excludes this report to
avoid self-reference.

| SHA-256 of raw patch | Bytes | Git blob SHA |
| --- | ---: | --- |
| `599d8645be55a62ae2e926663f18d9592ee22e643eae3240a2ff9f7182ef0747` | 10703 | `b95f0b934a9b4cf02f612f6920371b21e5e9110d` |
