# Machine-TV Stage 3 coverage at develop head

This report measures the pinned develop head containing
[#1738](https://github.com/mumei-lang/mumei/pull/1738),
[#1739](https://github.com/mumei-lang/mumei/pull/1739), and
[#1740](https://github.com/mumei-lang/mumei/pull/1740), following
[#1725](https://github.com/mumei-lang/mumei/pull/1725).
It does not change admission, the default `disabled` mode,
`VERIFIER_POLICY_VERSION`, or release version. The decision remains
**no-go for caller-memory store lift and PY02-D05 admission**.

## Measurement

- Mumei: [`0959edae4f6cdcb41822a18e80af2ff8df772291`](https://github.com/mumei-lang/mumei/commit/0959edae4f6cdcb41822a18e80af2ff8df772291).
- Harness and case inputs: [mumei-demo `68dcb08be1ee356140aa29cfc9f5ab4f21979762`](https://github.com/mumei-lang/mumei-demo/commit/68dcb08be1ee356140aa29cfc9f5ab4f21979762), the same as the [F0-A0 measurement](2026-12-11-machine-tv-f0a0-production-admission-measurement.md). The harness used 8 workers, a 300-second per-command limit, and no model calls.
- The verifier was built from the clean measured source with `cargo build --bin mumei`, then copied byte-for-byte into the clean detached checkout of that exact commit for the retained run. The binary digest was checked before the benchmark and around the independent rechecks. The benchmark records both checkouts as clean.
- The measured binary's `native-bundle observe-toolchain --json` reports linked Z3 **4.14.1.0** under `LD_LIBRARY_PATH=/opt/z3-4.14.1/lib` and linked LLVM **17.0.6**. External object disassembly uses `llvm-objdump-17 -d --x86-asm-syntax=att` (LLVM 17.0.6).

The benchmark used the default `accept-object` path. Only fixed cases accepted
by that path enter the opt-in cohort. Every retained build, accepted or not,
has its source, native-bundle manifest, raw object bytes and disassembly in
the archive. Each opt-in invocation preserves its exit code, stdout and stderr.

## Default and opt-in results

| Default outcome | Fixed | Buggy |
|---|---:|---:|
| Source Z3 proven / refuted | 71 proven | 71 refuted |
| `accepted` | 58 | 0 |
| `source_refuted` | 0 | 69 |
| `source_recheck_refuted` | 10 | 0 |
| `source_outside_profile` | 2 | 2 |
| `inconclusive` | 1 | 0 |

There were zero observed buggy false acceptances. The 69 source refutations
are separate from the two source-profile exclusions, which do not establish
machine rejection. The 58 fixed acceptances out of 61 in the roadmap's
reachable cohort exclude the ten source recheck refutations from the
71-case denominator; they do not imply runtime reachability. Of the 69
retained fixed objects, 11 are outside the opt-in cohort (ten source
recheck refutations and one inconclusive result). No buggy variant produced
a retained object or entered the opt-in cohort. `PY02-D05` is
`source_outside_profile` in both variants; `GO02-D01` is inconclusive
on the fixed side.

| Independent mode, fixed accepted cases only | Exit 0 | Functions `checked_all` | Checked instructions | Unchecked | Mismatches |
|---|---:|---:|---:|---:|---:|
| Advisory | 58/58 | 183/183 | 1,173 | 0 | 0 |
| Required | 58/58 | 183/183 | 1,173 | 0 | 0 |

Both modes report the same family counts: 269 flags, 240 return, 217 width
conversion, 210 integer ALU, 130 frame, 63 call boundary, 16 control flow,
16 shift, 8 sret byte content, 3 SIB address, and 1 read-only SIB. No
unchecked-reason rows were emitted. In both modes,
`machine_tv_independent_semantics` is in `checks_performed`, not
`checks_not_performed`. This does not clear the other limitations:
`abi_runtime_semantics` and external-callee saved-register preservation are
still unperformed/assumed in 58/58 cases, and caller-memory frame separation
and base alignment validation remain unperformed in PY02-D04. All exclusion
counts are in the manifest and were cross-checked against each descriptor's
`source_machine_tv.unchecked_domains`.

## Addressing and negative controls

Natural compiler output and controlled instruction fixtures answer different
questions. The CLI descriptor reports counts by family and function, not a
per-load binding route. Do not infer the reach of the four binding routes from
`sib_address` counts alone.

| Addressing route | Natural reach in the opt-in cohort | Separate controlled evidence |
|---|---|---|
| Direct array-element binding | The single `read_only_sib` site is fixed PY02-D04's `parse_row` at object offset `0x1f`: bytes `48 8b 56 18`, `movq 0x18(%rsi), %rdx`. The array descriptor occupies the first two GPR slots, and the preceding instructions do not redefine `%rsi`; the source reads `row[3]` under its length guard. This is base-plus-displacement, not an indexed SIB byte encoding. | Scale-8 direct/displaced element proof. |
| Copy-transparent binding | No independently reported input-load site attributable to this route in the opt-in cohort. | Copy the pointer into another register, then read the original array cell. |
| Compositional binding | No independently reported input-load site attributable to this route in the opt-in cohort. | Compose `seed + 8*index + 8` via `leaq`, then read the array at `index + 1`. |
| Free qword fallback | No independently reported input-load site attributable to this route in the opt-in cohort. | Compose scales 1/2/4; the load is satisfiably different from the corresponding source array cell. |

The direct-site identification combines the pinned source, external
disassembly, ABI layout, and the single checked input-load family count.
The controlled addressing witnesses use constructed instruction sequences;
they are not extra natural sites or a runtime memory check.
In a separate test, `real_byte_decode_replay_matches_independent_scale_one_semantics`
feeds actual bytes through the production decoder and checks a scale-one
reference form; that is not a natural array-element binding observation either.

- **Observed negative controls, not buggy benchmark outcomes:** the Machine-TV
  unit suite checks a real-byte caller-memory store that remains outside the
  profile and boundary-state tampering that the independent checker rejects.
- **No coverage established by the fixed-accepted rechecks, not counted as
  unchecked instructions:** explicit profile exclusions include mixed/narrow
  loads, negative or unaligned input offsets, indexed stack accesses, indirect
  calls, and caller-side sret. The
  reference inventory in [the semantics documentation](../MACHINE_TV_INDEPENDENT_SEMANTICS.md)
  provides the reasons for those exclusions; this measurement does not
  discharge them or show whether excluded paths were encountered by cases
  that never reached an opt-in recheck.
- **Not encodable as written:** explicit `%rsp` index and scales 3 and 16
  are synthetic parser rejection controls, not object decode cases. The
  SIB no-index encoding and `%r12` with REX.X are not assertions of an
  explicit `%rsp` index.

## Decision boundary

`verified` here means byte pins and the scoped aggregate recomputation
check out. It is not a correctness result about the implementation or a
replay of the measured run. External disassembly is a digest-pinned observation
of the archived object, not an instruction trace or an attestation of the
production decoder. General caller-memory aliasing, runtime ABI, memory
ownership, frame separation, and all-path source/IR/machine write effects
remain `not_established`. The F0 scalar qword sret lane does not discharge
those premises or prove a bounded caller-memory aggregate. A default
production change is not proposed; retain the [#1712](https://github.com/mumei-lang/mumei/issues/1712)
boundary under [#1713](https://github.com/mumei-lang/mumei/issues/1713).

## Consumer re-verification

```sh
python3 scripts/verify_machine_tv_stage3_measurement.py \
  docs/evidence/machine-tv/2026-12-13-stage3-head-coverage/manifest.json
python3 -m pytest tests/test_machine_tv_canonicalization_scan.py -q
```

The verifier checks strict JSON, file digests, complete build/cohort membership
against the benchmark, source and object correspondence to each retained
manifest, independent descriptor build IDs and mode, and the control log.
It recomputes the outcome, family and exclusion counts and reconciles each
independent report with its per-function counters and status. It does not need
the producer, but does not rebuild the compiler or independently authenticate
its binary, stdout, or the recorded test execution. The archive retains the
objects for separate offline disassembly; it does not contain complete
executable bundles or the compiler executable.

To repeat collection, run the pinned demo's `scripts/run_machine_tv_bench.py`
with `--mumei-bin <binary>`, `--output <report.json>`,
`--retain-bundles <directory>`, `--jobs 8` and
`--timeout 300`. For each accepted fixed case, use the benchmark's build ID in
`mumei native-bundle recheck-machine-tv bundle case.mm --expected-build-id
<build-id> --json --independent-semantics <mode>` for both modes, using the
same measured binary and Z3 library path. Extract
`bundle/program.o` from each retained build and use the same objdump command
above. Run `cargo test -p mumei-emit-llvm --lib machine_tv` for the controls.
Repetitions need their own toolchain, timing, build and digest observations.

## Digest pins

Raw artifacts are under [`docs/evidence/machine-tv/2026-12-13-stage3-head-coverage/`](../evidence/machine-tv/2026-12-13-stage3-head-coverage/).

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| `machine_tv_bench.json` | 142330 | `389c280b94b6466760bf22e1b7c4e7d90d939336d1a20884e093d61ab1827190` |
| `retained-observations.json.gz` | 139673 | `c8e7b0446831816e7f28c2425d15e732662b5f54c60ccde323f2c539ba972b03` |
| `toolchain.json` | 615 | `f2f8decd0115ab56c2a7f45dded4727aa005f5940678f6e598de6f0625c8825d` |
| `machine-tv-controls.log.gz` | 7781 | `978524233dcba1284193d8f3cb894ea76cac105b85ad01949f089efa34ef30c1` |
| `manifest.json` | 6291 | `5d22c3e3a7b1386315574d8399a82aca847ed28d50dc78faeea4c675e5bff797` |

Measured `mumei` binary SHA-256 (not vendored):
`5b564311b7b8b463ea1bc66c5e377e0bf68af651a7ed1402c4b6a9eefe95c3ce`.
Every archived object and disassembly also has its own SHA-256 in its
record; the fixed PY02-D04 object is
`60847c767eedcf76bc5676c265a34444d0395f3fac09d0fb1fbcfdd754e031e6`.
