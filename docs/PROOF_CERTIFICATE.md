---
layout: default
title: "Proof Certificate Format — Mumei"
description: "Mumei proof certificate format, verification records, trusted imports, certificate chains, and package registry flow."
keywords: "mumei proof certificate, formal verification, verified imports, Z3, Lean4"
---

# Proof Certificate Format & Verification Flow

> Documentation for P5 — Verified Asset Distribution (Proof Certificate Chain + Package Registry + Verified Import)


## `lean_verified` acceptance contract

`lean_verified` is accepted by mumei only when all of the following are true:

1. The atom has `z3_check_result == "lean_verified"` and unchanged `content_hash`.
2. The atom-level `translator_version` equals the current `LEAN_TRANSLATOR_VERSION` compiled into mumei.
3. The atom-level `bridge_lemma_hash` equals the current `LEAN_BRIDGE_LEMMA_HASH` compiled into mumei.
4. `lean_result_metadata` (or the legacy-compatible `lean_metadata`) has `status == "lean_verified"`, a non-empty `theorem_name`, and the same current `translator_version` and `bridge_lemma_hash`.
5. The kernel-axiom audit is `passed` and reports only the standard axioms
   `propext`, `Classical.choice`, and `Quot.sound`; certificates without audit
   fields remain accepted as legacy `Unaudited` evidence.

`lean_dual_check` records an independent Lean re-proof beside the Z3 result.
It is separate from `lean_result_metadata` and does not affect certificate
proof status, `--strict`, or `all_verified`.

If translator metadata is missing or stale, certificate verification returns
`stale_translator` when `--allow-lean-verified` is enabled. A rejected or
errored kernel-axiom audit returns `axiom_rejected` instead. `verify-cert
--strict --allow-lean-verified` additionally rejects accepted legacy
`Unaudited` certificates, requiring a fresh Lean audit. The same meaning
applies to proof-certificate metadata, MCP consumers of certificate JSON, and
CLI output from `mumei verify --allow-lean-verified` /
`verify-cert --allow-lean-verified`.

The standard mumei-lean bridge path is live theorem generation for the current Z3 `unknown` obligation. For the body-semantics fixture, `abs_saturating` is emitted as `Generated.Std.Math.Abs.abs_saturating_correct`, exported as `lean_verified`, and recorded with `known_witness_used = false`. Pre-registered known witnesses remain fallback evidence and are recorded with `known_witness_used = true`; they do not replace the live generated theorem path when that path builds successfully.

`lean_result_metadata` preserves the bridge's structured provenance alongside the gate fields: `known_witness_used`, `lean_solver_time_s` (Lean wall clock, including any automatic tactic search), and `tactic_search` (`stage`, `adopted_tactic`, `candidates_tried`, `search_time_s`, `exhausted`, `timed_out`, and `supersedes_manual_lemma_reason` once a promotion replaced a `manual_lemma_reason`). These fields are provenance only — promotion still depends solely on the four conditions above, so a stale `translator_version` is refused even when a tactic was adopted and the theorem built.

Consumers must read `z3_check_result`, not `lean_result_metadata.status`. The bridge-supplied metadata is attached to an atom before the promotion gate runs, so a *refused* atom keeps the metadata it was offered: it can read `lean_result_metadata.status == "lean_verified"` with a full `tactic_search` block while its own `z3_check_result` stays `unknown` and `status` stays `escalation_candidate`. Only `z3_check_result == "lean_verified"` (with `--allow-lean-verified`) means the obligation was accepted.

`certificate_hash` covers every field above, including the provenance. `mumei verify-cert` re-derives it and fails when a certificate written by this mumei version no longer hashes to its stored value; for a certificate written by a different version the mismatch is reported as a warning, since serialization may legitimately differ across versions.

`verify-cert` also compares the certificate's parseable Z3 major, minor, and
build version with the linked runtime. A mismatch, or a missing/unparseable
version, is warned about without changing the default exit status.
`--require-z3-match` makes either condition fail after the normal verification
results are printed; it is separate from `--strict`.

### Toolchain pins

`mumei verify-cert <certificate> <input> --toolchain-pin <PATH>` checks the
toolchain values **recorded in the certificate** against the expected values in
a [`mumei.toolchain-pin/v1` file](../schema/toolchain-pin.schema.json). For
example:

```json
{
  "schema": "mumei.toolchain-pin/v1",
  "z3_version": "4.14.1",
  "core_build_profile": "release"
}
```

Supply at least one of `mumei_version`, `z3_version`,
`verifier_policy_version`, `core_git_commit`, `core_build_profile`,
`core_target_triple`, or `std_tree_digest`. Omitted fields are not checked.
Each supplied field must match exactly. Whitespace-only strings are invalid
pins and are treated as unrecorded in certificates. An unrecorded value
(including policy version `0`) never matches. Write the expected policy
version as a whole number without a decimal point or exponent. A pin file
must be a JSON object in a regular file no larger than 64 KiB, with no
symlinks in its path. Unknown schemas and fields are rejected.
Pin values are reported in mismatch diagnostics; do not put credentials in
pin files.

The command lists observed values separately from the pin result. With
`--json`, unrecorded values are `null` and `pin_verification.status` is
`unchecked`, `matched`, `mismatch`, or `invalid`. Mismatches list each
`field`, `expected`, and `observed` value. A mismatch or invalid file makes the
command exit 1; a match does not override any other verification failure.
Without a pin file, the report is observational only. If the certificate
cannot be loaded, `observed_toolchain` is `null` and pin verification is
`unchecked` with an error.

Pin verification checks recorded-vs-expected consistency. It does not
authenticate a publisher, compare against the running toolchain (see
`--require-z3-match` for the runtime Z3 check), or change proof reuse.

## Roadmap authority and vocabulary

`docs/CROSS_PROJECT_ROADMAP.md` is the single top-level roadmap for cross-repository harness work. This certificate spec is the mumei-side contract surface for that roadmap and uses these canonical fields without aliases: `harness_contract`, `intent_fidelity`, `artifact_paths`, `budget_policy_fingerprint`, and `lean_verified`. Cross-spec and no-`.mm` review artifacts use the same names as mumei-agent: `contract_consistency[]` maps to `missing_constraints[]`, `global_invariant_conflicts[]` maps to `divergences[]`, `circular_dependencies[]` maps to `drift_issues[]`, and Lean escalation remains limited to Z3 `unknown` / timeout / resource-limit obligations that cannot be closed automatically.

## Certificate Format

A proof certificate (`.proof-cert.json`) is a JSON file containing cryptographically verifiable records of atom verification results.

### ProofCertificate (top-level)

```json
{
  "file": "src/math.mm",
  "generated_at": "2026-03-28T10:00:00Z",
  "z3_version": "4.12.2",
  "atoms": [ ... ],
  "package_name": "my_math_lib",
  "package_version": "1.0.0",
  "certificate_hash": "sha256:abcdef...",
  "all_verified": true,
  "harness_contract": "contracts/nlah-harness.json",
  "intent_fidelity": {
    "natural_language_prompt_hash": "sha256:prompt...",
    "spec_traceability_score": 0.97,
    "semantic_drift_detected": false,
    "manual_review_required": false
  },
  "artifact_paths": ["reports/proof.json", "docs_out/docs.json"],
  "budget_policy_fingerprint": "sha256:budget..."
}
```

| Field | Type | Description |
|---|---|---|
| `file` | `String` | Source file path relative to project root |
| `generated_at` | `String` | ISO 8601 timestamp of certificate generation |
| `z3_version` | `String` | Version of the libz3 linked into the mumei binary that discharged the obligations |
| `atoms` | `Vec<AtomCertificate>` | Per-atom verification records |
| `package_name` | `Option<String>` | Package name from `mumei.toml` (if available) |
| `package_version` | `Option<String>` | Package version from `mumei.toml` (if available) |
| `certificate_hash` | `String` | SHA-256 hash of the serialized certificate (excluding this field) |
| `all_verified` | `bool` | `true` if every atom in the certificate passed verification |
| `harness_contract` | `Option<String>` | Harness contract path or identifier that downstream scenario runners should validate |
| `intent_fidelity` | `Option<IntentFidelityMetadata>` | Natural-language intent traceability metadata for harness review gates |
| `artifact_paths` | `Option<Vec<String>>` | Generated artifacts that a harness should collect or compare |
| `budget_policy_fingerprint` | `Option<String>` | Fingerprint of the harness retry/budget policy used for this certificate |
| `core_build_identity` | `Option<CoreBuildIdentity>` | Recorded Core Git HEAD (when available), Cargo build profile, and target triple (when available) |
| `std_tree_digest` | `Option<String>` | Lowercase SHA-256 of the observed standard-library tree |

Source certificates from `verify --proof-cert`, `build --emit proof-cert`,
and `publish` record this metadata when available. The std digest uses the
tree selected by Core's automatic prelude lookup: it searches for
`std/prelude.mm` beside the input, the executable, the working directory,
or the runtime Cargo manifest directory, then for `prelude.mm` under
`MUMEI_STD_PATH`, then in the build workspace's `std/`. A directory without
a prelude does not shadow a later candidate. The digest describes one tree,
not the full per-import resolution trace. The digest starts with the bytes
`mumei.std-tree/v1\0` and then, in bytewise order of slash-separated relative
UTF-8 paths, appends each `.mm` path and its raw contents, each preceded by an
8-byte big-endian length. Unavailable or unsupported trees
(including symlinks or a read exceeding 32 MiB per file, 256 MiB total, or
100,000 directory entries) leave the digest unrecorded; no paths or file
contents are added to the metadata.

Both fields are covered by `certificate_hash` when present. Older certificates
without them retain their original hash encoding. These fields record observations,
not a comparison against an expected pin or proof of publisher authenticity.
The Git commit identifies HEAD, not any uncommitted changes in the build checkout.

The `All verified:` line from `mumei verify-cert` reports whether the stored
claim is supported by the current re-check and integrity result; it is not a
direct echo of the certificate's `all_verified` field.

### IntentFidelityMetadata

```json
{
  "natural_language_prompt_hash": "sha256:prompt...",
  "spec_traceability_score": 0.97,
  "semantic_drift_detected": false,
  "manual_review_required": false
}
```

| Field | Type | Description |
|---|---|---|
| `natural_language_prompt_hash` | `Option<String>` | Hash of the prompt or intent artifact used to derive the specification |
| `spec_traceability_score` | `f64` | Score from `0.0` to `1.0` indicating how well code/spec artifacts trace to the original intent |
| `semantic_drift_detected` | `bool` | `true` when the harness detected meaningful drift from the original intent |
| `manual_review_required` | `bool` | `true` when the harness requires a human to review intent/spec alignment |

All top-level harness metadata fields are optional and use serde defaults, so older certificates that omit them remain loadable by existing consumers.

### Harness metadata inputs

`mumei verify --proof-cert` can set harness metadata from CLI options:

```bash
mumei verify --proof-cert src/math.mm \
  --harness-contract contracts/nlah-harness.json \
  --intent-fidelity '{"natural_language_prompt_hash":"sha256:prompt...","spec_traceability_score":0.97,"semantic_drift_detected":false,"manual_review_required":false}' \
  --artifact-paths reports/proof.json,docs_out/docs.json \
  --budget-policy-fingerprint sha256:budget...
```

The same values can be supplied via environment variables, which is useful for MCP or CI harnesses:

```bash
MUMEI_HARNESS_CONTRACT=contracts/nlah-harness.json \
MUMEI_INTENT_PROMPT_HASH=sha256:prompt... \
MUMEI_SPEC_TRACEABILITY_SCORE=0.97 \
MUMEI_SEMANTIC_DRIFT_DETECTED=false \
MUMEI_MANUAL_REVIEW_REQUIRED=false \
MUMEI_ARTIFACT_PATHS=reports/proof.json,docs_out/docs.json \
MUMEI_BUDGET_POLICY_FINGERPRINT=sha256:budget... \
mumei verify --proof-cert src/math.mm
```

CLI values take precedence over environment values. `--intent-fidelity` accepts the `IntentFidelity` JSON object. The environment form builds the same object from `MUMEI_INTENT_PROMPT_HASH`, `MUMEI_SPEC_TRACEABILITY_SCORE`, `MUMEI_SEMANTIC_DRIFT_DETECTED`, and `MUMEI_MANUAL_REVIEW_REQUIRED`. `MUMEI_ARTIFACT_PATHS` and `--artifact-paths` are comma-separated; empty entries are ignored.

`mcp_server.py::get_proof_certificate` preserves existing certificate payloads and fills only missing harness metadata from the same environment variables. `generate_doc` includes the same metadata in its returned payload (and in `mumei doc --format json` module entries when environment values are present), so harness consumers can correlate proof, docs, artifacts, and budget policy without requiring schema changes from older consumers.

### AtomCertificate (per-atom)

```json
{
  "name": "add",
  "content_hash": "sha256:...",
  "status": "proven",
  "proof_hash": "sha256:...",
  "dependencies": ["helper", "validate"],
  "dependency_hashes": {
    "atom:helper": "sha256:...",
    "effect:Log": "sha256:...",
    "type:Natural": "sha256:..."
  },
  "effects": ["Log"],
  "requires": "x >= 0",
  "ensures": "result >= x",
  "assurance_classification": {
    "schema": "mumei.assurance-classification/v2",
    "boundary": "evidence classification only; it does not upgrade solver verdicts, establish semantic equivalence, validate certificates, or model runtime resource exhaustion and panic/abort behavior; termination=proven is limited to schema-versioned structural loop-free non-recursive static-call closure evidence and excludes OS/runtime/time/resource behavior",
    "atom_identity": {
      "name": "add",
      "content_hash": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "proof_hash": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
      "canonical_contract_hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "canonical_contract_hash_algorithm": "sha256(canonical-contract-json-v1)",
      "canonical_contract_hash_scope": "elaborated_representation_not_semantic_equivalence"
    },
    "partial_correctness": { "status": "proven", "basis": "existing_verification_status" },
    "termination": { "status": "not_claimed", "basis": "structural_termination_outside_profile" },
    "success_witness": { "status": "not_checked", "basis": "no_positive_reachability_evidence" },
    "vacuity": { "status": "not_checked", "basis": "vacuity_check_not_requested" },
    "resource_exhaustion": { "status": "outside_model", "basis": "runtime_resources_not_modeled" },
    "panic_abort": { "status": "outside_model", "basis": "panic_abort_not_modeled" },
    "covers": []
  },
  "translator_version": "mumei-lean-translator-ir-v2",
  "binder_mapping": { "x": "x", "result": "result" },
  "bridge_lemma_hash": "5716cfdd945d68b4a0d75d75c5ade1934cbd76e0dfe16734a8f3dd723cfdd8e9",
  "manual_lemma_reason": null,
  "retry_policy_fingerprint": "9bb6d4f2...",
  "attempt_summary": {
    "total_attempts": 2,
    "attempts_by_action_class": { "llm_fix": 1, "lean_escalation": 1 },
    "final_action_class": "lean_escalation"
  },
  "cost_success_metrics": {
    "attempts_to_success": 2,
    "tokens_to_success": 6400,
    "solver_seconds_to_success": 4.25,
    "spec_drift_score": 0.08
  },
  "translator_ir": {
    "sort": "contract_obligation",
    "binders": [
      { "mumei_name": "x", "lean_name": "x", "mumei_type": "i64", "lean_type": "Int", "role": "param" },
      { "mumei_name": "result", "lean_name": "result", "mumei_type": "i64", "lean_type": "Int", "role": "result" }
    ],
    "theorem_goal": "(x >= 0) -> (result >= x)",
    "provenance_span": { "file": "src/math.mm", "line": 1, "col": 1, "len": 3 },
    "lowering_rules": ["type_system_mapping", "contract_lowering"]
  }
}
```

| Field | Type | Description |
|---|---|---|
| `name` | `String` | Atom name |
| `content_hash` | `String` | SHA-256 hash of the atom's proof-relevant source. Algorithm selected by top-level `version`: `"1.0"` = name + `requires` + `ensures` + body (legacy); `"1.1"` = content-hash v2 — additionally type params / `where` bounds, every parameter (name, type, `&`/`&mut`, HOF contract), return type, `forall` constraints, `invariant`, consumed params, resources, `async`, trust level, `max_unroll`, effects, effect pre/post and `spec_metadata` (e.g. `semantics: bitvec`). Excluded because they are not proof obligations: `span`, `trace_id`, and the load-attribution keys `spec_metadata.source_file` / `spec_metadata.import_alias`. Consumers (mumei-lean, mumei-agent) treat it as opaque and copy it verbatim |
| `status` | `String` | Per-atom state: `"verified"`, `"trusted"`, `"failed"`, `"skipped"`, `"escalation_candidate"`, `"unknown"`, or `"unverifiable"`. A trusted entry records `z3_check_result: "skipped"` because its body was not checked. |
| `reused_from_store` | `bool` | Optional provenance flag, omitted unless this verified Z3 proof was reused from the local proof store. |
| `verification_reuse` | `String` | Optional provenance from `verify`: `"project_cache"` or `"import"`. These skips are not trust additions. |
| `skipped_clause_details` | `Vec<String>` | Optional diagnostics from the verifier's skipped-clause report. Omitted when no skipped clause was reported. |
| `proof_hash` | `String` | Dependency-aware hash from `compute_proof_hash()` — includes transitive callee signatures |
| `dependencies` | `Vec<String>` | Direct callee atom names from `ModuleEnv.dependency_graph` |
| `dependency_hashes` | `Option<BTreeMap<String, String>>` | Per-atom hashes for resolved transitive atom contracts, referenced effect definitions, and signature-referenced refined types / structs / enums. New certificates store a map (including an empty map); absent maps in legacy certificates cannot establish dependency freshness. |
| `effects` | `Vec<String>` | Declared effect names |
| `requires` | `String` | Precondition contract text |
| `ensures` | `String` | Postcondition contract text |
| `assurance_classification` | `Option<AssuranceClassification>` | Conservative `mumei.assurance-classification/v2` classification of partial correctness, schema-versioned structural termination evidence, progress/cover evidence, vacuity evidence, and out-of-model runtime resource/panic claims. It never upgrades the verification verdict; see [Assurance Classification](ASSURANCE_CLASSIFICATION.md). |
| `forall_constraints` | `Vec<QuantifierConstraint>` | Quantifier (`forall`/`exists`) constraints extracted from `requires` at parse time — `requires` renders each quantified conjunct as `true`, so this structured form (`{q_type, var, start, end, condition}`) is the only place the hypotheses survive. Lean-side consumers restore them (e.g. elementwise non-negativity a loop step verification condition needs). |
| `z3_result_class` | `String` | Normalized solver class used for Lean routing; only `unknown` is a Lean candidate, and `sat` / `unsat` classes are not candidates. |
| `escalation_reason` | `Option<String>` | Reason a Z3-`unknown` obligation is routed to Lean |
| `logic_fragment_tags` | `Vec<String>` | Detected fragments such as arrays, quantifiers, strings, non-linear arithmetic, or temporal effects |
| `translator_version` | `String` | Lean translator contract version. Version mismatch invalidates Lean proof cache acceptance. |
| `binder_mapping` | `HashMap<String, String>` | Mumei witness/result names mapped to generated Lean binder names |
| `bridge_lemma_hash` | `String` | SHA-256-compatible identifier of the bridge lemma set used during lowering |
| `manual_lemma_reason` | `Option<String>` | Reason partial translation must be completed by a manual lemma |
| `translator_ir` | `TranslatorIRMetadata` | Typed intermediate metadata: obligation sort, binders, theorem goal, provenance span, and lowering rules |
| `lean_metadata` | `Option<LeanResultMetadata>` | Lean result metadata emitted by mumei-lean (`status`, theorem name, translator version, bridge lemma hash, proof path, diagnostics) |
| `lean_dual_check` | `Option<LeanResultMetadata>` | Independent Lean re-proof for an obligation already discharged by Z3; recorded separately and never changes proof status, strict checks, or `all_verified` |
| `retry_policy_fingerprint` | `Option<String>` | SHA-256 fingerprint of the retry budget policy used by the agent/healing process |
| `attempt_summary` | `Option<AttemptSummary>` | Total attempts, attempts by action class, and final action class before success or manual review |
| `cost_success_metrics` | `Option<CostSuccessMetrics>` | Attempts, tokens, solver seconds, and spec drift observed before success |

### Dependency freshness coverage limits

Dependency hashes cover resolved transitive callee contracts, including signature unit tags and effect pre/post states; effect definitions referenced by the atom or resolved callees, including their `parent` and `includes` closure; and refined types or structs referenced directly by an atom's signature, including unit tags. Qualified callees are keyed by their qualified registered name, such as `atom:lib::f` or `atom:Point::get`. Certificates that recorded a bare `atom:<name>` key for a qualified call are still checked against the bare-name resolution, so they keep the coverage they had when they were produced. They do not include a callee's trust level, which is enforced by that callee's own certificate status. They do not yet cover refined types nested inside generics or struct fields, or types referenced only in bodies. If a callee cannot be resolved in the importer's environment, the atom is reported as `dependency_unchecked`, never `dependency_changed`. `proof_hash` remains an internal proof-cache fingerprint and is intentionally not compared for import freshness; it hashes callee effect pre/post states so proof-cache entries are invalidated when those contracts change.


### Assurance classification migration

`assurance_classification` has its own schema version independent of the
top-level proof-certificate `version`. v2 gives `termination=proven` a precise
meaning only for `mumei.structural-termination/loop-free-static-dag/v1`; v1
reserved that vocabulary without defining a producer. Existing certificate
content hashes, proof hashes and verdict rechecking are unchanged. The exact v1
schema/boundary pair remains accepted for the non-positive evidence v1 already
defined, but v1 never projects positive termination; a reserved v1
`termination=proven` spelling is treated conservatively as unknown. Positive
termination requires regenerating current v2 assurance evidence.

Dependency freshness remains contract-oriented: it does not claim that every
callee body byte is part of the caller's proof dependency. Positive structural
termination evidence therefore is not trusted from the producer alone. Claim
Book projection re-analyzes the current source atom and transitive static call
closure, including callee body structure and trust boundaries, before
projecting `termination=proven`.

## Retry Budget Policy Schema (P8-G)

Retry budget metadata makes self-healing and Lean escalation auditable. Policies are intentionally fingerprinted and embedded indirectly so certificates can prove which retry boundary governed an atom without storing full agent logs.

```json
{
  "max_attempts": 5,
  "max_tokens": 10000,
  "max_solver_time_ms": 30000,
  "max_semantic_delta": 0.5,
  "action_class_limits": {
    "llm_fix": {
      "max_attempts": 3,
      "max_tokens": 5000,
      "max_lean_escalations": 0
    },
    "lean_escalation": {
      "max_attempts": 1,
      "max_tokens": 5000,
      "max_lean_escalations": 1
    }
  }
}
```

### Structs

```rust
pub struct BudgetPolicy {
    pub max_attempts: u32,
    pub max_tokens: u64,
    pub max_solver_time_ms: u64,
    pub max_semantic_delta: f64,
    pub action_class_limits: HashMap<String, ActionClassLimit>,
}

pub struct ActionClassLimit {
    pub max_attempts: u32,
    pub max_tokens: u64,
    pub max_lean_escalations: u32,
}

pub struct AttemptSummary {
    pub total_attempts: u32,
    pub attempts_by_action_class: HashMap<String, u32>,
    pub final_action_class: String,
}

pub struct CostSuccessMetrics {
    pub attempts_to_success: u32,
    pub tokens_to_success: u64,
    pub solver_seconds_to_success: f64,
    pub spec_drift_score: f64,
}
```

### Semantics

- `max_attempts`, `max_tokens`, and `max_solver_time_ms` stop runaway repair searches.
- `max_semantic_delta` prevents spec weakening from becoming an unreviewed false success.
- `action_class_limits` bounds strategy-specific retries such as `llm_fix`, `effect_fix`, `precondition_strengthening`, `postcondition_fix`, and `lean_escalation`.
- Repeating the same counterexample signature without a new action class yields `manual_review_required`.
- `retry_policy_fingerprint` is computed from canonical JSON serialization with sorted keys.

## Lean Escalation Translator Contract

Mumei emits a typed escalation bundle for Z3 obligations that are outside the decidable fragment (`unknown`, `timeout`, or `resource_limit`) and for trusted atoms that require higher-assurance review. The bridge is intentionally one-way:

```
escalation_bundle.json -> generated Lean source -> .olean/result certificate -> upgraded proof certificate
```

Every candidate carries `body_expr` / `body_summary` alongside `requires` / `ensures`: the bridge lowers the body into the generated theorem so `result` is tied to the computation. Without the body a generated theorem states an unprovable goal over an unconstrained `result`, and body-semantics obligations (for example the finite-field paths) could never be discharged from a bundle.

The Mumei compiler never accepts an upgraded `lean_verified` atom unless the atom source hash still matches and the translator contract metadata is current. A mismatched `translator_version` or `bridge_lemma_hash` is reported as `stale_translator`; missing Lean tooling is `lake_missing`; incomplete generated obligations are `partial_translation`. These names match the Lean bridge contract and are the only failure-class terms consumers should key on.

### Type system mapping

| Mumei | Lean 4 lowering |
|---|---|
| `i64` | `Int` plus bridge lemmas for bounded `[-2^63, 2^63)` semantics when overflow-sensitive |
| `bool` | `Bool` |
| `string` / `Str` | `String` plus string/regex bridge lemmas for operations outside Lean's kernel primitives |
| `array` / `[T]` | `List T` plus array-bounds lemmas for total `get!`/index semantics |
| `struct` | Lean `structure` with field-level types and refinements |
| `enum` | Lean `inductive` with constructor-specific fields |

### Refinement type lowering

A Mumei refinement `{v: T | P(v)}` lowers either to a Lean subtype `{v : T // P v}` when the witness is first-class, or to an explicit predicate argument when the witness is only needed in a theorem statement. `translator_ir.binders[*].refinement` records the raw predicate that produced the lowered proof obligation.

### Loop invariant and recursion encoding

`while` / `for` obligations lower to `translator_ir.sort = "loop_invariant"`. The Lean side must encode these obligations using an induction hypothesis or well-founded recursion proof. If the translator cannot identify a measure or invariant shape, it must mark the atom as `manual_lemma_required` with a non-empty `manual_lemma_reason`.

### Semantic gap bridge

The bridge lemma set covers:

- base type coercions and subtype projection
- integer overflow and bounded `i64` arithmetic
- array bounds and total list indexing semantics
- string/regex semantics
- effect-state transition semantics

Unsupported or partially translated syntax must not be treated as success. It is classified as `manual_lemma_required`, and every such atom must carry `manual_lemma_reason`.

## Proof Hash Algorithm

The `proof_hash` field uses the same algorithm as `compute_proof_hash()` in `resolver.rs`:

```
SHA-256(
  name |
  requires |
  ensures |
  body_expr |
  consumed_params.join(",") |
  resources.join(",") |
  effects.join(",") |
  trust_level |
  callee_signatures (transitive) |
  type_predicates
)
```

`dependency_hashes` is a separate freshness record; consumers must not compare
or recompute `proof_hash` to decide whether dependencies are current. Its
ordered keys use `atom:<name>`, `effect:<name>`, `type:<name>`, `struct:<name>`,
`enum:<name>`, and `resource:<name>`. Atom values
hash the same contract bytes used by the corresponding `|dep:` proof-hash
block and the parameter constraints of the trait method a call resolves to.
Effect values use the same field hashing as the proof hash's
`|effect_def:` block. Type values cover the named refined type's operand, base
type, and raw predicate; struct values cover its fields, field constraints,
and invariants. Resource values cover the resource name, priority, mode, state
fields, and invariant for declared or body-acquired resources.
Root-module atoms also key every resource in the resolved module environment;
imported atoms key every resource defined in their source module and its
transitive imports, excluding unrelated sibling imports. Every module resource
definition is part of the proof hash because initial-state and state-shadowing
checks run for every atom.
Refined-type and struct definitions widen the same way: unattributed
environments key every type and struct, and attributed atoms key every type
and struct defined in their source module and its transitive imports, because
the spec-sanity phase SAT-checks every refined type and the
projection-collision rejection scans every struct — so an unreferenced
definition's change can flip the verdict. Seeded definitions pull their
transitively referenced definitions (e.g. enums nested in a struct's fields)
into the key set too; monomorphized instance names (which never appear in a
module's raw items) are excluded.
Enum keys pin variant names, payload field names and types for enums used
directly in an atom's signature. The proof hash covers every refined-type
definition in the module.
The dependency-type closure starts from names in an atom's signature, struct
literals, enum variant patterns and constructors in its body, and the
signatures of every keyed callee. It follows struct fields, enum payloads,
refined-type bases, and generic arguments; other types referenced only in
bodies are not keyed. Legacy certificates missing a reachable `type:`,
`struct:`, `enum:`, or `resource:` key are reported as
`dependency_unchecked`.
The dependency walk follows syntactic callees through atoms registered in the
current `ModuleEnv`, independently of its dependency graph. Unresolved names
are not recorded.

When source content matches, `verify-cert` and import verification compare
each certificate key against current inputs. A mismatch is
`dependency_changed`; keys that cannot be resolved, or an absent legacy map,
are `dependency_unchecked`. Certificates without `effect:<name>` keys are
reported as `dependency_unchecked` when the current source references effect
definitions. Mismatches take precedence over unchecked keys. Non-strict
`verify-cert` exits 0 for these warning statuses in non-strict mode; `--strict`
exits 1. Non-strict imports may continue with a warning, while
`--strict-imports` rejects both statuses.

This ensures that if any callee's contract changes, all dependent atoms' proof hashes change too, triggering re-verification.

## Verification Flow

### Certificate Generation

```
mumei build --emit proof-cert src/math.mm
```

1. Parse source file
2. Run Z3 verification on all atoms
3. Compute `content_hash` (content-hash v2; certificate `version` is written as `"1.1"`) and `proof_hash` (dependency-aware hash) for each atom
4. Populate `dependencies`, `effects`, `requires`, `ensures` from `ModuleEnv`
5. Compute `certificate_hash` as SHA-256 of the serialized JSON with all object keys sorted (excluding the hash field), so the hash is reproducible from the certificate alone regardless of how unordered map fields happened to serialize
6. Write `.proof-cert.json` to output directory

### Certificate Verification

```
mumei verify-cert path/to/.proof-cert.json
```

1. Load the certificate file
2. Find the corresponding source file (from `cert.file`)
3. Re-parse the source and compute current content hashes with the algorithm the certificate's `version` declares (`"1.0"` legacy four-field hash, `"1.1"` content-hash v2) — existing `1.0` certificates keep verifying until regenerated, but only v2 certificates detect signature-only / `semantics`-only edits. Any other `version` is unsupported: every atom is reported `changed` and nothing is trusted
4. Compare each atom's stored `content_hash` against the current hash
5. Report per-atom status:
   - **proven**: content hash matches — atom unchanged since last verification
   - **changed**: content hash differs — atom has been modified
   - **unproven**: atom exists in cert but could not be matched
   - **missing**: atom exists in source but not in cert
6. Exit code 1 for a tampered certificate, `unproven`, `axiom_rejected`, or `missing`; with `--strict`, also for `changed`, `dependency_changed`, `dependency_unchecked`, or an absent `certificate_hash`; exit code 0 otherwise (see [CLI.md](CLI.md))

## Import Verification (P5-C)

When importing a module, the resolver checks these local certificate paths in
order:

1. `.proof-cert.json` in the imported module's directory
2. `proof_certificate.json` in the imported module's directory
3. `<source>.proof.json` beside the imported source (the default output of
   `mumei verify --proof-cert`)

A certificate whose `file` cannot be matched to the imported source is skipped
for that source; an empty `file` is retained as the legacy package-level form.
A parseable certificate that does match is authoritative for that lookup:
`changed`, `unproven`, or `missing` atoms are not hidden by a later fallback.
An unreadable or malformed local certificate is not hidden by the bundle
fallback either. If no local certificate applies, the resolver may use the
bundle selected by `MUMEI_PROOF_BUNDLE`.

### resolve_imports_recursive()

For each imported module (via `import` statements):
1. Look for a local certificate in the order above
2. If found: load and verify with `verify_certificate()`
3. For atoms with "proven" status: call `mark_verified()` as normal
4. For atoms with "changed" or "unproven" status: skip `mark_verified()`, print warning
5. If no cert exists: print warning (or error if `--strict-imports`)

### resolve_manifest_dependencies()

Same verification logic applies to all three dependency types:
- **Path dependencies**: `[dependencies] my_lib = { path = "../my_lib" }`
- **Git dependencies**: `[dependencies] my_lib = { git = "https://..." }`
- **Registry dependencies**: `[dependencies] my_lib = "1.0.0"`

### --strict-imports Flag

```
mumei verify --strict-imports src/main.mm
mumei build --strict-imports src/main.mm
```

When active:
- Missing certificates → **hard error** (compilation stops)
- Invalid/stale certificates → **hard error**
- Only fully "proven" certificates pass

### Taint Integration

When an imported atom fails certificate verification:
1. The atom is registered with `TrustLevel::Unverified`
2. The existing taint analysis in `verification.rs` marks values from these atoms as tainted
3. Tainted values propagate through the dependency chain

## Package Registry Integration (P5-B)

### Publishing

```
mumei publish
```

1. Load `mumei.toml`
2. Verify all source files
3. Generate proof certificate
4. Copy package to `~/.mumei/packages/<name>/<version>/`
5. Save `.proof-cert.json` in the package directory
6. Register in `~/.mumei/registry.json` with `cert_path` and `cert_hash`

### Adding Dependencies

```
mumei add my_package --version 1.0.0
```

1. Resolve package from registry
2. If `cert_path` exists in `VersionEntry`: verify the certificate
3. Report verification status (verified/unverified)
4. Add dependency to `mumei.toml`

### VersionEntry Format

```json
{
  "path": "/home/user/.mumei/packages/my_lib/1.0.0",
  "published_at": "unix:1711612800",
  "atom_count": 5,
  "verified": true,
  "cert_path": "/home/user/.mumei/packages/my_lib/1.0.0/.proof-cert.json",
  "cert_hash": "sha256:..."
}
```

The `cert_path` and `cert_hash` fields are optional (`#[serde(default)]`) for backward compatibility with existing registries.

## Related Files

| File | Role |
|---|---|
| `mumei-core/src/proof_cert.rs` | Certificate generation, verification, SHA-256 utilities |
| `mumei-core/src/resolver.rs` | Import resolution with certificate verification |
| `mumei-core/src/registry.rs` | Package registry with certificate metadata |
| `mumei-core/src/emitter.rs` | `EmitTarget::ProofCert` variant |
| `src/main.rs` | CLI commands: `verify-cert`, `--emit proof-cert`, `--strict-imports` |
