# Machine-TV independent ISA semantics pilot — phase-2 design

Date: 2026-12-06
Status: docs-first design only; implementation prohibited

## Boundary

This design follows `2026-12-05-machine-tv-independent-isa-semantics-feasibility.md`. It selects implementation connection points inside the public mumei repository only. It does not implement a semantics, prove translation correctness, claim ISA completeness, hardware equivalence, soundness, adequacy, semantic equivalence, authenticity, defect absence, or outcome quality. v0.7.4 readiness only.

## Selected pilot artifact boundary

The minimum pilot artifact should be a versioned **instruction-stream artifact** between disassembly and state-transition encoding:

```
machine object bytes + function/offset window
  -> decode artifact (exact bytes, offsets, lengths, normalized operands)
  -> independent semantics input
  -> per-instruction transition outcomes / outside_profile / decode_failure
```

Recommended artifact name: `machine-tv-instruction-stream/v0` ( additive; no existing evidence rewrite ).

Required fields:

- `schema` exact key;
- `stream_version`;
- `build_id` when available;
- `object_sha256` and exact byte-window digest;
- `function` or symbol identity when available, otherwise explicit `not_established`;
- `isa_profile` naming the admitted x86-64 subset;
- `instructions[]` entries with exact keys: `offset`, `byte_length`, `bytes_hex`, `mnemonic_class`, `operand_width_bits`, `operands`, `flags_read`, `flags_written`, `memory_operand`, `control_flow_kind`;
- `outside_profile_reason` for fail-closed unsupported forms;
- `boundary` denying correctness/semantic-equivalence claims.

`mnemonic` text alone is not sufficient because it loses width, operand and flag structure. Raw machine bytes remain pinned so decode output can be replayed.

## Emit-layer connection point

The implementation seam is in `mumei-emit-llvm/src/machine_tv.rs` at the point where disassembled `Instruction` values are currently consumed by the embedded interpreter.

Phase 2 should introduce only the contract boundary:

1. keep the current decoder/interpreter behavior unchanged;
2. add a pure serialization/admission layer that converts the existing admitted instruction representation into `machine-tv-instruction-stream/v0` or fails closed;
3. version any future semantics adapter separately as `machine-tv-reference-semantics/v0`;
4. record implementation identity/version and outcome counts in additive evidence, not as proof of correctness.

`translation_validation.rs` remains upstream and out of scope. `native_bundle` evidence may later carry references/digests, but phase 2 should not alter acceptance semantics.

## Minimal pilot scope

Include only deterministic integer/control-flow forms already exercised by the current lane:

- register-register and register-immediate moves;
- integer add/sub/mul forms already admitted;
- simple comparisons and conditional/unconditional jumps within the selected window;
- direct returns;
- memory operands only when scale/base/displacement representation is already explicit.

Exclude initially: floating point, vector state, system instructions, asynchronous signals, concurrency/atomics, self-modifying code, external calls, undefined flags preservation, and any implicit memory ordering claim.

## Cross-check design

Add a small reference encoder/interpreter only after the stream contract exists:

- current optimized Machine-TV encoder = implementation A;
- simple reference encoder over the same stream = implementation B;
- compare normalized transition outcomes for initial machine states and deterministic mutation cases;
- outcomes: `agree`, `diverge`, `unknown`, `outside_profile`, `decode_failure`;
- divergence artifacts must pin input bytes, stream digest, initial state, implementation ids, and first diverging instruction;
- agreement is process evidence only.

## Validation gates

1. strict JSON duplicate rejection and exact schema keys;
2. object/window digest recomputation;
3. byte offsets/lengths contiguous within each instruction encoding;
4. unsupported constructs fail closed as `outside_profile`, never guessed;
5. cross-check outcome counts exactly cover stream instructions or declared initial-state evaluations;
6. no row/instruction may be silently dropped;
7. missing build/object provenance is `not_established`.

## Smallest implementation sequence

1. instruction-stream schema + validator + synthetic fixture;
2. serializer/admission probe behind tests only;
3. reference-semantics contract + comparison report schema;
4. tiny deterministic fixture corpus;
5. optional evidence reference in native bundle, without changing acceptance meaning.

## Non-goals

No external formal ISA dependency, no production acceptance change, no exhaustive x86-64 semantics, no proof of translation correctness, and no v1.0-quality assurance target.
