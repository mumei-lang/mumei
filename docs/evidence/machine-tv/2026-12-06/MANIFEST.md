# Machine-TV raw evidence: #1688–#1702

This inventory accompanies [consumer-pilot #328](https://github.com/mumei-lang/mumei-audit-consumer-pilot/pull/328).
The #1701 and #1702 entries extend the evidence reviewed in
[consumer-pilot #335](https://github.com/mumei-lang/mumei-audit-consumer-pilot/pull/335).
It publishes producer outputs for independent inspection; it does not itself
establish semantic outcomes, rerun proofs, or change admission.

- **original**: unmodified local bytes match a historical SHA-256 pin.
- **regenerated**: a new run, attributed separately; no historical pin is changed.
- **not_vendored**: no safely publishable, authenticated raw bytes are supplied.
  An unpinned saved file is not labeled original.

Hashes and byte counts refer to the exact raw output. For a `.gz` entry,
use `gzip -dc FILE` before hashing or reading it. Gzip is lossless: it
keeps producer whitespace intact without committing whitespace violations.
Archive hashes and sizes are also recorded in [manifest.json](manifest.json).
The local `.gitattributes` disables line-ending conversion, preserving the LF bytes of the uncompressed evidence on checkout.
No raw log was edited or redacted. Generic build paths in historical output
identify the build workspace; no environment dump is included.

Git patches, compiled objects, and fixture source/section bytes are not
raw logs or replay JSON and are outside this inventory. The #1688 test and
decoder pins are from the PR description. No historical Clippy pin was
found for #1688; the separately generated Clippy log is not the original.
The #1700 Rust check pins are from its session verification record rather
than the design note. #1690 and #1691
cite existing #1689 evidence rather than producing new pinned outputs.
#1693 is a design document with no new raw-output pin.
The #1702 session verification record pins the Machine-TV test log, but
does not pin Clippy output; the unpinned #1702 Clippy capture is outside this inventory.

| File | Status | Raw SHA-256 | Bytes | Source PRs | Source docs |
| --- | --- | --- | ---: | --- | --- |
| [`1688-clippy.log`](1688-clippy.log) | `regenerated` | `5c59b88874139b85413592b7df9a672e88921c8108278162856e987e4c5548e3` | 1359 | [#1688](https://github.com/mumei-lang/mumei/pull/1688) | [independent-semantics-coverage](../../../analysis/2026-12-06-machine-tv-independent-semantics-coverage.md) |
| [`1688-decoder-probes.log`](1688-decoder-probes.log) | `original` | `75b1e113cfe8223a5de3463d896f3c7b1e61aa6efa108f7c6c74b7d5b6830061` | 130 | [#1688](https://github.com/mumei-lang/mumei/pull/1688) | [independent-semantics-coverage](../../../analysis/2026-12-06-machine-tv-independent-semantics-coverage.md) |
| [`1688-machine-tv.log.gz`](1688-machine-tv.log.gz) | `original` | `22fd78d5edba0dda7543caa68a954f6c4a8ccba2ea84d65b58174be9d9d6c9a5` | 25727 | [#1688](https://github.com/mumei-lang/mumei/pull/1688) | [independent-semantics-coverage](../../../analysis/2026-12-06-machine-tv-independent-semantics-coverage.md) |
| [`1689-clippy.log`](1689-clippy.log) | `original` | `3c6d0912aa82923c63c154beecc6b5339e51783aab66e1427384c528725d8cdd` | 656 | [#1689](https://github.com/mumei-lang/mumei/pull/1689) | [sib-addressing-negative-control](../../../analysis/2026-12-06-machine-tv-sib-addressing-negative-control.md) |
| [`1689-machine-tv.log.gz`](1689-machine-tv.log.gz) | `original` | `338a1a8579538dcec2a2ca31eed5f17dd8f51ff8dc76b3b4868d89b61c2121f7` | 25051 | [#1689](https://github.com/mumei-lang/mumei/pull/1689), [#1690](https://github.com/mumei-lang/mumei/pull/1690), [#1691](https://github.com/mumei-lang/mumei/pull/1691) | [sib-addressing-negative-control](../../../analysis/2026-12-06-machine-tv-sib-addressing-negative-control.md), [array-memory-go-no-go](../../../analysis/2026-12-06-machine-tv-array-memory-go-no-go.md), [MACHINE_TV_INDEPENDENT_SEMANTICS](../../../MACHINE_TV_INDEPENDENT_SEMANTICS.md) |
| [`1692-clippy.log`](1692-clippy.log) | `original` | `df9573c2049ec7e2f8bd8650b5c9f93ccd097d0ffaacbc31a7eeed85bd1bb656` | 550 | [#1692](https://github.com/mumei-lang/mumei/pull/1692) | [real-byte-decode-replay](../../../analysis/2026-12-06-machine-tv-real-byte-decode-replay.md) |
| [`1692-gnu-objdump.log.gz`](1692-gnu-objdump.log.gz) | `original` | `bacf9fc4187df3263eba61c8be9a7cba7a9e6ec50539a2a137d6e18adb55b113` | 5239 | [#1692](https://github.com/mumei-lang/mumei/pull/1692) | [real-byte-decode-replay](../../../analysis/2026-12-06-machine-tv-real-byte-decode-replay.md) |
| [`1692-llvm-mc-probes.log`](1692-llvm-mc-probes.log) | `original` | `0da31db526a13f7d81f7c5d0e66e11e5c4ea5e1b3975030e359e2a973d578345` | 777 | [#1692](https://github.com/mumei-lang/mumei/pull/1692) | [real-byte-decode-replay](../../../analysis/2026-12-06-machine-tv-real-byte-decode-replay.md) |
| [`1692-llvm-objdump.log`](1692-llvm-objdump.log) | `original` | `2fd68066b363873ec06481719ee3b3b5d8f9cc43577c044c6f80ac9aceee18ca` | 6380 | [#1692](https://github.com/mumei-lang/mumei/pull/1692) | [real-byte-decode-replay](../../../analysis/2026-12-06-machine-tv-real-byte-decode-replay.md) |
| [`1692-machine-tv.log.gz`](1692-machine-tv.log.gz) | `original` | `5f5133225a82e1947144b0ce81fe30698797ed9eea846b142fd1094512d90076` | 26190 | [#1692](https://github.com/mumei-lang/mumei/pull/1692) | [real-byte-decode-replay](../../../analysis/2026-12-06-machine-tv-real-byte-decode-replay.md) |
| [`1692-objdump-crosscheck.log`](1692-objdump-crosscheck.log) | `original` | `9d8d2f65595a5232d2e00daa033fc93dad11464afed9e2966699350ddc63dde0` | 444 | [#1692](https://github.com/mumei-lang/mumei/pull/1692) | [real-byte-decode-replay](../../../analysis/2026-12-06-machine-tv-real-byte-decode-replay.md) |
| [`1694-clippy.log`](1694-clippy.log) | `original` | `987120162f75d4312ee5eba31440436507da1e9c810aaa22379bdf231e7477e5` | 550 | [#1694](https://github.com/mumei-lang/mumei/pull/1694) | [scale-one-sib-normalization](../../../analysis/2026-12-06-machine-tv-scale-one-sib-normalization.md) |
| [`1694-machine-tv.log.gz`](1694-machine-tv.log.gz) | `original` | `1ac12223111ad9f116063554957cc93a92241022ccb866b55a30264410883af7` | 26299 | [#1694](https://github.com/mumei-lang/mumei/pull/1694) | [scale-one-sib-normalization](../../../analysis/2026-12-06-machine-tv-scale-one-sib-normalization.md) |
| [`1694-native-bundle.log.gz`](1694-native-bundle.log.gz) | `original` | `0eb9fafef58865595341ec46b47c43905b86c832619124c67dd72fe8ceeb9270` | 1977 | [#1694](https://github.com/mumei-lang/mumei/pull/1694) | [scale-one-sib-normalization](../../../analysis/2026-12-06-machine-tv-scale-one-sib-normalization.md) |
| [`1695-clippy.log`](1695-clippy.log) | `original` | `ab548eb18c48dd78853dc2af7387972c1a76f8c73dd11c4721496b1797cd3424` | 7772 | [#1695](https://github.com/mumei-lang/mumei/pull/1695) | [byte-alias-oracle](../../../analysis/2026-12-06-machine-tv-byte-alias-oracle.md) |
| [`1695-machine-tv.log.gz`](1695-machine-tv.log.gz) | `original` | `c57e3664600bf8ed953694d4b3bc9c81edcacb61f9daa0ca41647c67ef921a6f` | 31871 | [#1695](https://github.com/mumei-lang/mumei/pull/1695) | [byte-alias-oracle](../../../analysis/2026-12-06-machine-tv-byte-alias-oracle.md) |
| [`1696-clippy.log`](1696-clippy.log) | `original` | `b58ca5e692ced133f9b5cd16bc378f2e0d3f92ab77565be69a4065a9053bcec6` | 1295 | [#1696](https://github.com/mumei-lang/mumei/pull/1696) | [alias-model-limits](../../../analysis/2026-12-06-machine-tv-alias-model-limits.md) |
| [`1696-native-bundle.log.gz`](1696-native-bundle.log.gz) | `original` | `7bc01885581709e11fdae58faaf73a7afc765b7fd27ed264e042986bc298fca0` | 3202 | [#1696](https://github.com/mumei-lang/mumei/pull/1696) | [alias-model-limits](../../../analysis/2026-12-06-machine-tv-alias-model-limits.md) |
| [`1696-z3-replay.log`](1696-z3-replay.log) | `original` | `3d5959454850056d185d0253863d88e0f634d23bd16b04f8d410bd4c390cd32b` | 361 | [#1696](https://github.com/mumei-lang/mumei/pull/1696) | [alias-model-limits](../../../analysis/2026-12-06-machine-tv-alias-model-limits.md) |
| [`1697-clippy.log`](1697-clippy.log) | `original` | `e1d810a16c45ea0d66eeb358abfc2eb5bd3c4039929bbe18b964e6d8e710489f` | 7003 | [#1697](https://github.com/mumei-lang/mumei/pull/1697) | [write-effect-frame-oracle](../../../analysis/2026-12-06-machine-tv-write-effect-frame-oracle.md) |
| [`1697-machine-tv.log.gz`](1697-machine-tv.log.gz) | `original` | `284588bc35be00ecebd93e5a2a32a191666b9cfab94a47ecedd9e624052898e9` | 33164 | [#1697](https://github.com/mumei-lang/mumei/pull/1697) | [write-effect-frame-oracle](../../../analysis/2026-12-06-machine-tv-write-effect-frame-oracle.md) |
| [`1698-read-at-ir.log`](1698-read-at-ir.log) | `original` | `d417f677464dd39dbfefb8d39583ae40884db7eeb269e606681db65745414e89` | 780 | [#1698](https://github.com/mumei-lang/mumei/pull/1698) | [caller-bounds-abi](../../../analysis/2026-12-06-machine-tv-caller-bounds-abi.md) |
| [`1698-read-at-machine-tv.json`](1698-read-at-machine-tv.json) | `original` | `84de79fa460249ae995e2f9e819152966f8d888187a19706dabb7d17ddb7585b` | 7685 | [#1698](https://github.com/mumei-lang/mumei/pull/1698), [#1700](https://github.com/mumei-lang/mumei/pull/1700) | [caller-bounds-abi](../../../analysis/2026-12-06-machine-tv-caller-bounds-abi.md), [caller-abi-alignment-frame-verification](../../../analysis/2026-12-06-machine-tv-caller-abi-alignment-frame-verification.md) |
| [`1698-read-at-objdump.log`](1698-read-at-objdump.log) | `original` | `b79ca772475d8d3aeb6dd84abac664191c66e8baff1290a228d86e56c43007bd` | 629 | [#1698](https://github.com/mumei-lang/mumei/pull/1698) | [caller-bounds-abi](../../../analysis/2026-12-06-machine-tv-caller-bounds-abi.md) |
| [`1699-clippy.log`](1699-clippy.log) | `original` | `62c81810fb15e340ebce0bdcf32d55a19655c1334bbc98e4bc254aef6e0d5c17` | 1287 | [#1699](https://github.com/mumei-lang/mumei/pull/1699) | [bounded-loop-sum-oracle](../../../analysis/2026-12-06-machine-tv-bounded-loop-sum-oracle.md) |
| [`1699-machine-tv.log.gz`](1699-machine-tv.log.gz) | `original` | `0040ce913bffd4a3be11ab0dd69f9ec0a465589c26e585078d817853cb8fafb5` | 27526 | [#1699](https://github.com/mumei-lang/mumei/pull/1699) | [bounded-loop-sum-oracle](../../../analysis/2026-12-06-machine-tv-bounded-loop-sum-oracle.md) |
| [`1699-native-bundle.log.gz`](1699-native-bundle.log.gz) | `original` | `0bdaeb1903faf7cf4cbd06a63274dc88f145b98eb7ac489c94cd5aac493b8188` | 1649 | [#1699](https://github.com/mumei-lang/mumei/pull/1699) | [bounded-loop-sum-oracle](../../../analysis/2026-12-06-machine-tv-bounded-loop-sum-oracle.md) |
| [`1700-clippy.log`](1700-clippy.log) | `original` | `aea0296e5a7f39c7aa817b493e036e5d373f50c7d94146b5cc6d63b02a2dd1ad` | 1271 | [#1700](https://github.com/mumei-lang/mumei/pull/1700) | [caller-abi-alignment-frame-verification](../../../analysis/2026-12-06-machine-tv-caller-abi-alignment-frame-verification.md) |
| [`1700-machine-tv.log.gz`](1700-machine-tv.log.gz) | `original` | `385a20cc786c117cba99942cfe320f4d6eae8ba6f8f484d64903d0302051c600` | 27276 | [#1700](https://github.com/mumei-lang/mumei/pull/1700) | [caller-abi-alignment-frame-verification](../../../analysis/2026-12-06-machine-tv-caller-abi-alignment-frame-verification.md) |
| [`1701-clippy.log`](1701-clippy.log) | `original` | `281ee64a89e9ce92aac403f839a4888d6c19f5b85d04515d7780776be29b5814` | 1262 | [#1701](https://github.com/mumei-lang/mumei/pull/1701) | [call-boundary-frame-replay](../../../analysis/2026-12-06-machine-tv-call-boundary-frame-replay.md) |
| [`1701-clippy-full.regenerated.log`](1701-clippy-full.regenerated.log) | `regenerated` | `863dd4b4f2531a00e07597bc505534c5b9e95417eef2cb08507902a8b2e38db9` | 8198 | [#1701](https://github.com/mumei-lang/mumei/pull/1701) | [call-boundary-frame-replay](../../../analysis/2026-12-06-machine-tv-call-boundary-frame-replay.md) |
| [`1701-llvm-objdump.log`](1701-llvm-objdump.log) | `original` | `05a8522d13a937ef8d6b33fa123a384e12a7c8dfab0dca87378b630ae3ccff02` | 962 | [#1701](https://github.com/mumei-lang/mumei/pull/1701) | [call-boundary-frame-replay](../../../analysis/2026-12-06-machine-tv-call-boundary-frame-replay.md) |
| [`1701-machine-tv.log.gz`](1701-machine-tv.log.gz) | `original` | `269ff28123be6b71accff346b756288c6cbb65ff11c54a7fd11afb3120e35b01` | 28005 | [#1701](https://github.com/mumei-lang/mumei/pull/1701) | [call-boundary-frame-replay](../../../analysis/2026-12-06-machine-tv-call-boundary-frame-replay.md) |
| [`1702-machine-tv.log.gz`](1702-machine-tv.log.gz) | `original` | `95302e106141ed05c8fdb00fb9326a87a515c1cc4dff46fcec31ea7a8635e6f5` | 27625 | [#1702](https://github.com/mumei-lang/mumei/pull/1702) | [store-lift-decision-inputs](../../../analysis/2026-12-06-machine-tv-store-lift-decision-inputs.md) |

## Generation commands

Use the linked source notes for setup, toolchain and fixture inputs.

| Artifact | Generation command or recipe | Provenance note |
| --- | --- | --- |
| `1688-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | New run at #1688 squash merge e59064fb. No historical Clippy output digest was located in its source docs or PR; byte identity to the original run is not established. |
| `1688-decoder-probes.log` | ` printf '%s\n' '0x6b 0xff 0xfd' '0x48 0x6b 0xff 0xfd' '0x48 0x6b 0xfe 0xfd' '0x48 0x0f 0xa5 0xf7' '0x0f 0x4c 0xc6' '0x99' '0x48 0x99' \| llvm-mc-17 --disassemble -triple=x86_64-unknown-linux-gnu ` | The #1688 PR description (Raw log pins), not the analysis document. |
| `1688-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | The #1688 PR description (Raw log pins), not the analysis document. |
| `1689-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1689-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1692-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1692-gnu-objdump.log` | ` objdump -dw "$HOME/mumei-decode-replay.o" ` | Matches the reported digest. |
| `1692-llvm-mc-probes.log` | ` llvm-mc-17 -triple=x86_64-unknown-linux-gnu -show-encoding (both probe groups in the linked Reproduce section) ` | Matches the reported digest. |
| `1692-llvm-objdump.log` | ` llvm-objdump-17 -d "$HOME/mumei-decode-replay.o" ` | Matches the reported digest. |
| `1692-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1692-objdump-crosscheck.log` | ` python3 cross-check block in the linked Reproduce section (GNU vs LLVM offsets and bytes) ` | Matches the reported digest. |
| `1694-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1694-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1694-native-bundle.log` | ` cargo test --test test_native_bundle array_parameter_ ` | Matches the reported digest. |
| `1695-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1695-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1696-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1696-native-bundle.log` | ` cargo test --test test_native_bundle array_parameter_ ` | Matches the reported digest. |
| `1696-z3-replay.log` | ```` sed -n '/^```smt2$/,/^```$/ { /^```/d; p; }' docs/analysis/2026-12-06-machine-tv-alias-model-limits.md \| z3 -in ```` | Matches the reported digest. |
| `1697-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1697-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1698-read-at-ir.log` | ` sed -n '/^define .*@read_at(/,/^}/p' "$evidence/bundle/program.ll" ` | Matches the reported digest. |
| `1698-read-at-machine-tv.json` | ` cargo run --quiet -- native-bundle recheck-machine-tv --expected-build-id "$id" --json "$evidence/bundle" "$evidence/source.mm" ` | Matches the reported digest. |
| `1698-read-at-objdump.log` | ` llvm-objdump-17 -d --disassemble-symbols=read_at "$evidence/bundle/program.o" ` | Matches the reported digest. |
| `1699-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Matches the reported digest. |
| `1699-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1699-native-bundle.log` | ` cargo test --test test_native_bundle sum_quantifier_module_verifies_but_is_fail_closed_at_bundle_admission ` | Matches the reported digest. |
| `1700-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | The #1700 session verification record, not the design document. |
| `1700-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | The #1700 session verification record, not the design document. |
| `1701-clippy.log` | ` cargo clippy --all-targets -- -D warnings ` | Pinned 1,262-byte prefix of the original local capture, before the trailing Cargo Finished line. This artifact does not establish Clippy completion by itself. |
| `1701-clippy-full.regenerated.log` | ` cargo clippy --all-targets -- -D warnings ` | Independent rerun on #1701 merge f87945b0749bd8f2a3d3534b14507ccd496c580c. It includes the complete command output and exit code, not the historical capture. The original 1,262-byte prefix in 1701-clippy.log (SHA-256 281ee64a89e9ce92aac403f839a4888d6c19f5b85d04515d7780776be29b5814) is unchanged. The transcript records the commit, toolchain versions, combined stdout/stderr, and exit code. |
| `1701-llvm-objdump.log` | ` llvm-objdump-17 -dr "$HOME/mumei-call-boundary-frame.o" ` | Matches the reported digest. |
| `1701-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | Matches the reported digest. |
| `1702-machine-tv.log` | ` cargo test -p mumei-emit-llvm --lib machine_tv ` | The #1702 session verification record, not the decision document. |
