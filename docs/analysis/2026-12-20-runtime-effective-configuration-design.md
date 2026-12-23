# Runtime effective-configuration vertical slice design (#2046)

Date: 2026-12-20
Status: dependency-aware design draft; implementation waits for the #2045 canonical taxonomy/static mapping interface to merge.

## Boundary and non-goals

This object is operational/provenance metadata. It does not change the semantic comparison semantics of `evidence_generation` or `mumei.evidence-pin/v1`, does not make producer declarations consumer acceptance, and does not turn solver process metadata into trusted fresh-execution evidence. Runtime facts are producer-declared evidence about how the producer believes the run was configured and which lanes executed. Consumer policy is evaluated separately by `verify-cert` and is never written back into producer facts.

Secret values and environment dumps are prohibited. Runtime capture uses a closed whitelist of registered surfaces. Sensitive values are represented only as presence/redacted markers; if a secret value is required to understand evidence identity, the producer must fail closed instead of emitting it.

## Confirmed dependency interface from #2045

The runtime object must version the exact artifacts it conforms to:

- central taxonomy: `conformance/option-taxonomy.v1.json`
- capability contract: `conformance/capability-contract.v1.json`
- generated repo-local mapping: `inventory/mumei-option-surface-mapping.v1.json`
- curated annotations: `inventory/mumei-option-annotations.v1.json`
- conditional fixtures: `tests/fixtures/option-mapping/conditional-applicability.json`

The #2045 implementer confirmed that the central vocabulary now includes:

- provenance kinds: `environment`, `integration_injection`, `internal_propagation`, `producer_recorded`, plus CLI/config/profile/default kinds already present in the draft (`explicit_cli`, `explicit_mcp`, `config_file`, `profile_expansion`, `default`, `derived`, `unknown`)
- applicability/execution-state names needed by this slice: `resolved`, `not_evaluated`, `not_applicable`, `feature_not_executed`

Canonical IDs used here are examples from the draft mapping and must be drift-tested against the merged artifact, not hard-coded as independent truth:

- `mumei.cli.verify.solver_timeout`, `mumei.config.proof.timeout_ms`, `mumei.env.MUMEI_VERIFICATION_TIMEOUT_MS`
- `mumei.cli.verify.bitvec_i64`, `mumei.cli.verify.ieee754_f64`, `mumei.cli.verify.check_i64_overflow`, `mumei.cli.verify.enable_vacuity_check`
- `mumei.cli.verify.profile`, `mumei.config.verify.profile`
- `mumei.cli.verify.cache_scope`, `mumei.config.proof.cache`, `mumei.cli.verify.proof_store`, `mumei.config.proof.store`
- `mumei.cli.verify.allow_lean_verified`, `mumei.cli.verify.escalate_lean`, `mumei.cli.verify.strict_imports`
- `mumei.env.MUMEI_QUERY_CACHE`, `mumei.env.MUMEI_ENABLE_VACUITY_CHECK`
- `mumei.cli.verify.property_based_test`, `mumei.cli.verify.property_based_test_count`, `mumei.cli.verify.property_based_test_seed`, `mumei.cli.verify.property_based_test_max_shrink_steps`
- `mumei.mcp.verify_with_orchestration.timeout_ms`, `mumei.mcp.verify_with_orchestration.enable_cache`, `mumei.mcp.verify_with_orchestration.task_id`

Facet IDs used for derived effective settings include `solver_resource.timeout`, `solver_resource.worker_stack`, `solver_resource.property_test_budget`, `semantic_model.integer_encoding`, `semantic_model.f64_model`, `additional_assurance.fixed_width_overflow_check`, `additional_assurance.vacuity_check`, `additional_assurance.loop_detection`, `cache_reuse.proof_cache`, `cache_reuse.proof_store`, `cache_reuse.verification_cache_scope`, `cache_reuse.query_cache`, `trust_admission.lean_verified_acceptance`, `trust_admission.strict_imports`, `trust_admission.external_proof_bridge`, and `profile_expansion.verify_profile`.

`MUMEI_SOLVER_CACHE_SCOPE` is intentionally absent from the #2045 static mapping because it is a write-only internal propagation with no reader or registry entry. The runtime object must not present it as a canonical configuration surface. The dead write is represented only in controlled producer diagnostics/coverage notes as `dead_write_no_reader`; it is not interpreted as effective configuration. A separate cleanup can remove the write later, but this slice does not silently treat it as evidence-relevant.

## Proposed additive certificate field

Add an optional additive field to `ProofCertificate`:

```text
runtime_effective_configuration: RuntimeEffectiveConfiguration
schema = "mumei.runtime-effective-configuration/v1"
```

The field is embedded in the proof certificate because the vertical slice needs one artifact whose hash binds the proof result and runtime provenance together. The certificate hash must therefore cover the exact serialized runtime object. This is a compatibility posture, not a semantic-equivalence claim: old typed consumers that drop unknown additive fields during serde reserialization cannot re-establish certificate integrity and must report integrity-not-established rather than treating the shortened artifact as either equivalent or proven tampering.

Top-level shape:

```text
runtime_effective_configuration
  schema
  taxonomy          { schema_version, taxonomy_revision }
  static_mapping    { schema_version, mapping_revision }
  producer          { name, version, producer_schema_revision }
  lane_binding      { capability_id, execution_lane_id, invocation_surface? }
  surface_inputs    [ SurfaceInputFact ]
  effective_settings[ EffectiveSettingFact ]
  lanes             [ LaneExecutionFact ]
  atoms             [ AtomRuntimeFact ]
  coverage          { complete_for_slice, unmapped_evidence_affecting_surfaces, notes }
  semantic_crosscheck { state, checks }
```

### SurfaceInputFact

One row per assurance/evidence-relevant input surface, even when absent, so explicit values and defaults remain distinguishable:

```text
canonical_id
surface_kind             cli_option | config_key | environment_variable | mcp_parameter
spelling                 canonical spelling when applicable
value                    tagged closed value object, absent, or redacted/presence-only
provenance_kind          central taxonomy vocabulary
capture_point            argv_pre_profile | manifest_parse | process_start |
                         mcp_tool_input | pre_internal_propagation | post_resolution
resolution_state         central taxonomy vocabulary
applicability_state      applicable | not_applicable | conditionally_applicable | unknown
secret_value_policy      not_sensitive | redacted | presence_only
source_detail            stable machine string; never raw attacker-controlled text
```

Required capture rules:

1. CLI provenance is captured from clap `ArgMatches::value_source` or an equivalent mechanism before profile expansion. `Cli::parse()` alone loses this information, so parsing must be changed to `Cli::command().get_matches()` plus conversion, or an equivalent provenance-preserving path.
2. Manifest provenance is captured by parsing the manifest as a raw TOML value before serde defaults are applied. An explicitly present `[proof] timeout_ms = 10000` and absent key defaulting to 10000 must produce different provenance facts.
3. Profile provenance is captured before strict/audit expansion. Expanded flags use `profile_expansion` unless the same flag was explicitly supplied on the CLI.
4. Environment provenance is captured at process start before `verify` writes `MUMEI_VERIFICATION_TIMEOUT_MS`. The pre-write ambient/injected value and the post-resolution internal propagation value are separate rows/facts. They must not be conflated.
5. MCP provenance is captured at the tool boundary and propagated to the child process through registered non-secret integration variables.

### EffectiveSettingFact

Derived, canonical-facet-level settings:

```text
facet_id
value                    tagged closed value object or absent
input_refs               canonical IDs of contributing surface inputs
resolution_state         resolved | conflicted | unknown
provenance_kind          selected source provenance
applicability_state      applicable | not_applicable | not_evaluated
execution_state          resolved | not_evaluated | not_applicable | feature_not_executed
detail                   stable machine string
```

The base solver timeout is one effective fact. Per-atom effective timeout is not flattened into it.

### LaneExecutionFact

Execution lanes are separated from configuration presence:

```text
execution_lane_instance_id         verify-main | verify-project-cache | verify-proof-store |
                         verify-query-cache | verify-import-reuse | lean-escalation |
                         mcp-orchestration-parent | ...
capability_id            verify_contract or other capability-contract ID
execution_state          resolved | not_evaluated | not_applicable | feature_not_executed
applicability_state      applicable | not_applicable | not_evaluated
detail                   stable machine string
```

Configuration presence alone never implies lane execution. In particular, project-cache presence/configuration must not imply the cache lane executed.

### AtomRuntimeFact

Atoms are referenced by index, not by raw atom name, because certificate atoms already carry names and diagnostics must not echo attacker-controlled names. The object can internally align rows by index during validation.

```text
atom_index
semantic_model
  integer_encoding      { facet_id, value, provenance_kind, input_refs, resolution_state, crosscheck }
  f64_model             same shape
solver_timeout
  base_ms               value plus selected provenance/input refs
  multiplier            1 | 2 | 3
  multiplier_reasons    string_constraints | array_forall
  effective_ms          base_ms * multiplier
  resolution_state      resolved | not_evaluated
solver_execution
  execution_state       resolved | not_evaluated | not_applicable | feature_not_executed
  fresh_solver_invocation boolean
  reuse_kind            none | project_cache | proof_store | import | unknown
  detail                stable machine string
cache_reuse
  project_cache         { applicability_state, execution_state, outcome, detail }
  proof_store           same shape
  query_cache           same shape
  import_reuse          same shape
property_based_test
  configured            boolean
  count/seed/max_shrink_steps effective values with provenance refs
  execution_state       resolved | not_evaluated | not_applicable | feature_not_executed
assurance_checks
  vacuity_check/fixed_width_overflow/loop_detection effective facts where applicable
```

`fresh_solver_invocation` is authoritative only when generated at the actual execution point. Existing `solver_process_metadata` is not trusted as fresh-execution evidence because it is currently attached from environment state before reuse labels are applied. Runtime facts must be recorded after the project-cache/proof-store/import-reuse decision, or in a path that knows that decision.

## Current-code behavior the schema must represent

### Timeout provenance and derivation

Current `verify` resolution is `solver_timeout.unwrap_or(proof_cfg.timeout_ms)` and then writes `MUMEI_VERIFICATION_TIMEOUT_MS` internally. The executor also reads that variable as an external override. Therefore the same variable has three roles that must remain separate:

1. ambient external environment value captured at process start;
2. MCP/integration-injected value captured before internal propagation;
3. internal self-write carrying the resolved verify base timeout.

The ambient/injected value is shadowed in the current `verify` lane. This is recorded faithfully as shadowed/not selected; it is not rewritten into CLI or default provenance. Native lanes do not perform the same scoped write, so ambient values there are a separate lane behavior and outside the initial verify vertical slice except as a documented boundary.

Per-atom timeout is not the run-wide base value. The executor multiplies by 2 or 3 for string constraints and array-forall shapes. Each atom must record `base_ms`, `multiplier`, `multiplier_reasons`, and `effective_ms`.

### Project cache and proof store

`verify` currently loads/saves project verification cache unconditionally and does not consult `[proof].cache`; `build` does consult it. Therefore runtime facts are lane-specific. In `verify`, `[proof].cache` presence is not evidence that a conditional lane was enabled in the same way as `build`. The object must represent:

- surface input presence/provenance;
- lane applicability;
- whether the lane executed;
- hit/miss/reuse outcome.

Proof-store enablement is distinct from proof-cache presence. Import reuse is distinct again. A cache-hit/import-reused atom must not receive fresh solver execution provenance.

### Query cache

`MUMEI_QUERY_CACHE` is a process-start input. Its OnceLock initialization means the first evaluation state is the effective process state. Runtime capture records the input and whether the query-cache lane executed for an atom only when instrumentation can establish it; otherwise `not_evaluated`, never guessed.

### Semantic/evidence cross-check

Producer checks before writing the certificate, and `verify-cert` checks again:

- runtime integer encoding must agree with per-atom `evidence_generation.semantic_model.integer_encoding` when evidence-generation metadata exists;
- runtime f64 model must agree with `evidence_generation.semantic_model.f64_model`;
- fixed-width overflow and vacuity effective facts must agree with the corresponding evidence-generation fields;
- import-reused atoms with intentionally absent evidence-generation metadata are `not_evaluated`/reuse-labeled, not contradictory default-mode facts.

A contradiction is a fail-closed producer/consumer error. The runtime object must not silently repair or override evidence-generation metadata.

## MCP orchestration provenance

Current `verify_with_orchestration` passes timeout and identity through environment variables while invoking child `cargo run -- verify` without `--solver-timeout`. It also uses the same `timeout_ms` as wall-clock cancellation input and solver fingerprint input. This conflation must be exposed.

Process-start environment alone cannot distinguish an externally ambient variable from an MCP parent injection. The runtime producer must not infer `integration_injection` merely because `MUMEI_VERIFICATION_TIMEOUT_MS`, `MUMEI_TASK_ID`, or related compatibility variables happen to be present. The parent must pass explicit non-secret orchestration markers/canonical injected inputs. If an old compatibility path lacks those markers, the rows are `environment`, `unknown`, or `producer_recorded` according to what can actually be established; they are never promoted to `integration_injection` by guesswork. The explicit marker is only the parent process's declaration inside a controlled handoff path, not cryptographic authentication of arbitrary ambient environment; runtime facts remain producer-declared operational provenance rather than consumer-established trust evidence.

Minimum propagation design:

- keep existing `MUMEI_TASK_ID`, `MUMEI_GENERATION_ID`, `MUMEI_SOLVER_CONFIG_FINGERPRINT`, `MUMEI_SOLVER_CACHE_KEY`, `MUMEI_VERIFICATION_TIMEOUT_MS`, and `MUMEI_SOLVER_PROCESS_START_TIME` for compatibility;
- add registered integration inputs for facts currently unavailable or ambiguous inside the child, subject to final `docs/NAMING.md` review:
  - `MUMEI_ORCHESTRATION_ACTIVE` as the explicit marker that the parent is performing MCP orchestration handoff;
  - `MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS` for the parent-declared solver timeout input, kept distinct from compatibility `MUMEI_VERIFICATION_TIMEOUT_MS` behavior;
  - `MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS` for cancellation policy;
  - `MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB` for worker memory bound;
  - `MUMEI_ORCHESTRATION_CACHE_POLICY` (`enabled`/`disabled` or equivalent closed value);
- only when `MUMEI_ORCHESTRATION_ACTIVE` is present and internally consistent may the corresponding handoff rows use `integration_injection` provenance;
- capture the MCP surface rows `mumei.mcp.verify_with_orchestration.timeout_ms`, `enable_cache`, and `task_id` as integration injection provenance only on that explicit handoff path;
- record memory limit and wall-clock cancellation timeout as resource-bound facts rather than hiding them inside an opaque fingerprint;
- carry closed parent-side handoff facts for conditional execution, not just raw input presence: whether `enable_cache` was explicitly supplied or defaulted, whether the parent cache lookup was disabled or missed before the child ran (a parent cache hit normally means no child certificate exists), and whether `task_id` was caller-supplied or generated. Exact encoding is implementation-controlled—separate registered variables or a small non-secret handoff manifest are both acceptable—but values must be closed and must not become free-form text;
- do not change the child solver behavior silently in this slice. If the injected timeout is not selected as the child solver base timeout because no `--solver-timeout` is passed, the object must show that inconsistency explicitly. Any decision to make the timeout effective is a separate explicit behavior/specification change, not a hidden side effect of provenance capture.

Names are subject to `docs/NAMING.md` and registry validation. They are positive, non-secret integration variables and must be added to `src/env_registry.rs` and reference docs. Free strings are minimized: task identity is recorded only because task correlation is required, through the registered non-secret task field; arbitrary source details, diagnostics, and attacker-controlled text are not copied into the runtime object. Stable machine detail codes are preferred.

## `verify-cert` consumer behavior

`verify-cert` validates runtime configuration independently of producer claims:

1. Parse the certificate as raw JSON before typed deserialization enough to inspect additive runtime metadata without dropping it.
2. If runtime metadata is absent, report runtime provenance as `runtime_provenance_not_established`. Do not treat absence as default-mode or consumer acceptance. Absence alone must not break legacy certificate freshness, integrity, toolchain-pin, evidence-pin, or z3 validation. It is fail-closed/not-established only for consumer paths or policies that explicitly require runtime facts.
3. If present, require exactly `mumei.runtime-effective-configuration/v1` in this slice. Unknown versions fail closed.
4. Reject malformed objects, wrong types, duplicate/inconsistent atom indices, contradictory semantic runtime facts, unknown canonical IDs/facet IDs, unsupported lifecycle states, and declared unmapped evidence-affecting surfaces.
5. Validate canonical IDs/facets against the merged #2045 taxonomy/mapping artifact version embedded in the binary or test fixture. Do not echo untrusted canonical IDs, atom names, extension keys, or raw schema values in diagnostics. Use stable reason codes and atom indices.
6. Validate producer/consumer separation: runtime facts are inputs to policy evaluation, not acceptance evidence by themselves.

A minimal consumer policy input is sufficient for the vertical slice. Recommended shape: `--runtime-policy <path>` accepting a closed `mumei.runtime-consumer-policy/v1` fixture with exact-match requirements over canonical surface/facet values, provenance kinds, execution states, and freshness/reuse outcomes. This is intentionally not a general expression language: no boolean algebra, variable binding, arithmetic constraints, or runtime-pin DSL. Policy evaluation results are emitted as consumer output (`accepted`, `rejected`, `not_established` with stable reasons) and are never serialized back into the producer certificate.

## Positive fixture matrix

| Fixture | Purpose | Required assertions |
|---|---|---|
| explicit CLI solver timeout | distinguish `--solver-timeout=5` from default | CLI row `explicit_cli`, base timeout provenance `explicit_cli`, manifest absent/default row distinct |
| default solver timeout | default 10000 distinguishable | no CLI row value, manifest absent, effective provenance `default` |
| manifest solver timeout | config key explicit even when value equals default | raw key presence `config_file`, not serde default |
| MCP injected timeout | distinguish explicit integration handoff | orchestration-active marker and canonical injected rows present, pre-write compatibility env row separate, internal propagation row separate, MCP wall-clock/memory/cache rows present |
| string-constraint atom | per-atom timeout multiplication | base ×2 effective timeout, reason `string_constraints` |
| array-forall atom | per-atom timeout multiplication | base ×3 effective timeout, reason `array_forall` |
| combined shape if present | multiplier precedence | base ×3, both reasons preserved without ambiguity |
| audit profile expansion | profile-derived assurance flags | vacuity/loop detection `profile_expansion`; explicit CLI overrides remain `explicit_cli` |
| strict profile expansion | strict trust/assurance expansion | profile and explicit flags distinguishable |
| project cache hit | cache reuse not fresh execution | `reuse_kind=project_cache`, `fresh_solver_invocation=false`, no fresh solver provenance |
| proof-store reuse | store reuse not fresh execution | same pattern with `proof_store` |
| import reuse | imported verified atom | `reuse_kind=import`, evidence-generation absence handled as reuse/not evaluated |
| query cache enabled/disabled | cache lane state | input provenance and lane execution separated |
| `MUMEI_ENABLE_VACUITY_CHECK=1 mumei verify` | build-only applicability | surface present but `not_applicable`; effective vacuity not enabled solely from it |
| MCP cache enabled/disabled | integration cache input | policy/resource facts visible outside opaque fingerprint |

## Negative fixture matrix

| Negative case | Required result |
|---|---|
| external/MCP env injection labeled as internal propagation | reject/producer test failure |
| internal `set_var` provenance replacing ambient/injected provenance | reject/test failure |
| per-atom effective timeout flattened to one run-wide value | schema/fixture validation failure |
| project-cache-hit atom marked freshly solver-executed | consumer reject |
| proof-store/import-reused atom marked freshly solver-executed | consumer reject |
| runtime semantic integer/f64/overflow/vacuity values contradict evidence-generation | fail closed |
| unknown runtime schema version treated as v1 | fail closed |
| malformed runtime object silently ignored | fail closed |
| unknown canonical ID or facet ID accepted | fail closed |
| declared unmapped evidence-affecting surface accepted | fail closed |
| native-only bounded-aggregate applicability reported on verify lane | fail closed |
| MCP memory/wall-clock limits available only inside opaque fingerprint | policy fixture fails completeness check |
| runtime producer facts written back as consumer acceptance | schema/consumer test failure |
| fake sensitive sentinel value appears in certificate, stdout, stderr, policy output, or docs | secret hygiene test failure |
| broad environment dump appears | schema/secret hygiene failure |
| stale `solver_process_metadata`/fingerprint treated as fresh execution proof | consumer reject |

## Implementation outline after #2045 merge

1. Import or generate typed access to the merged taxonomy/mapping versions; add drift tests so runtime canonical IDs/facets cannot diverge.
2. Add provenance-preserving CLI parsing and a narrow runtime-capture module in the CLI crate.
3. Add raw-manifest key presence capture for `[proof]` and `[verify]` keys used by verify.
4. Capture process-start registered environment inputs before internal propagation.
5. Extend verification execution internals to return per-atom runtime facts at the actual execution decision point. Prefer widening the limited `verify_with_verification_config` call path over global mutable state.
6. Apply cache/reuse labels before serializing atom runtime facts; do not use `solver_process_metadata` as fresh-execution evidence.
7. Build the additive runtime object and run producer semantic cross-checks before saving the certificate.
8. Add runtime validation and minimal consumer-policy evaluation to `verify-cert` without changing evidence-pin semantics.
9. Register any new MCP integration variables and regenerate reference docs.
10. Add positive/negative fixtures and end-to-end producer/consumer tests; then run fast path, focused tests, full Python tests, schema/contract lanes, pre-commit, and relevant integration lanes.

## Open coordination points

- Final #2045 artifact hash/revision is not yet merged; implementation must re-read merged artifacts rather than copying draft IDs.
- Exact representation of defaulted/absent/conflicted resolution states must follow the merged taxonomy vocabulary.
- If the merged #2045 taxonomy lacks precise facets for worker memory, parent orchestration cache policy/outcome, orchestration handoff identity, or runtime consumer policy, do not overload inaccurate facets such as worker stack, project-cache scope, or generic strictness. Recommended handling is a small additive taxonomy/mapping revision in #2046 with explicit version/revision drift tests.
- MCP tool input defaults may not distinguish caller-omitted values from explicitly supplied equal values without a tool-boundary signature change. If that distinction cannot be captured compatibly, record it honestly as `producer_recorded`/default-resolution rather than fabricating `explicit_mcp`.
- The dead `MUMEI_SOLVER_CACHE_SCOPE` write should be cleaned in a separate justified change or retained only as a controlled negative/diagnostic; it is not effective configuration.
