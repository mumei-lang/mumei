# #2045 draft interface drift check for runtime effective configuration (#2046)

Date: 2026-12-20
Assessed draft: PR #2048 head `7e1094d7422addc5046c0ba9bcb2d48f0d44591d`
Status: draft dependency review only. This is not final interface approval; the head may still move before merge.

## Verdict

The draft interface is broadly sufficient as the base for #2046:

- every currently existing canonical ID required by the #2046 issue is present;
- the controlled provenance vocabulary includes `internal_propagation` and `integration_injection`;
- the controlled state vocabulary includes exact `resolved`, `not_evaluated`, `not_applicable`, and `feature_not_executed` names;
- conditional fixtures already cover the most important lane-applicability examples (`MUMEI_ENABLE_VACUITY_CHECK` in verify, bounded aggregates, fixed-width overflow, profile expansion, and `--output`/`--out` alias identity);
- trust-boundary kinds include `integration_provenance`, `consumer_policy`, `artifact_integrity`, and `secret_boundary`.

However, several small gaps should be corrected or explicitly carried into a #2046 additive taxonomy/mapping revision. They should not be hidden by inaccurate reuse of existing facets.

## Confirmed adequate interface elements

| Area | Draft status |
|---|---|
| semantic model IDs | `mumei.cli.verify.bitvec_i64` and `mumei.cli.verify.ieee754_f64` map to `semantic_model.integer_encoding` / `semantic_model.f64_model` |
| assurance IDs | `check_i64_overflow`, `enable_vacuity_check`, property-test settings map to suitable assurance/resource facets |
| timeout IDs | CLI, config, env, and MCP timeout surfaces exist and map to `solver_resource.timeout` |
| trust IDs | strict imports, Lean acceptance/escalation, proof-store reuse have suitable trust facets |
| project/proof cache IDs | CLI/config/env rows for proof cache/store/query cache exist |
| MCP IDs | `verify_with_orchestration.timeout_ms`, `.enable_cache`, `.task_id` exist |
| provenance vocabulary | `explicit_cli`, `explicit_mcp`, `environment`, `internal_propagation`, `config_file`, `profile_expansion`, `default`, `integration_injection`, `derived`, `producer_recorded`, `unknown` are present |
| state vocabulary | `resolved`, `unresolved`, `absent`, `defaulted`, `conflicted`, `unknown`; `applicable`, `not_applicable`, `not_evaluated`, `feature_not_executed`, `conditionally_applicable`, `unknown` are present |
| secret policy vocabulary | `not_sensitive`, `redacted`, `presence_only`, `omitted`, `fail_closed_if_semantic` are sufficient |
| primary lane bindings | `verify-main`, `verify-cert-main`, and `lean-bridge` exist |
| dead write boundary | `MUMEI_SOLVER_CACHE_SCOPE` remains absent from the mapping as an intentional static-inventory negative fixture, matching the approved design |

## Gaps and recommended minimal additions

### 1. `[proof].cache` static applicability overclaims `verify` behavior

`mumei.config.proof.cache` is marked applicable for both `verify_contract` and `build_artifact`, with condition “applies whenever the owning capability executes.” Current `verify` loads/saves project verification cache unconditionally and does not consult `[proof].cache`, while `build` does consult it.

This is not just runtime uncertainty; it is a lane-specific static mismatch. Recommended correction in the repo-local annotation/mapping layer:

- make the row `conditionally_applicable` rather than unconditionally applicable;
- add a conditional fixture showing `[proof].cache` is applicable to build lanes but not effective/applicable in the current verify lane;
- let #2046 runtime facts record the actual current behavior instead of silently conforming to the over-broad static row.

No central taxonomy addition is needed for this item.

### 2. MCP `enable_cache` is mapped to the wrong cache facet

`mumei.mcp.verify_with_orchestration.enable_cache` currently maps to `cache_reuse.verification_cache_scope`. That facet means module/global verification-cache scope, but the MCP flag controls the parent orchestration result cache keyed by source/solver fingerprint.

Recommended minimal central taxonomy addition:

- `cache_reuse.orchestration_result_cache` with role `cache_or_reuse_identity`

Then update the repo-local annotation for the MCP flag to use it. Parent cache lookup outcome (`disabled`, `miss`, or no-child-certificate-on-hit) remains a runtime execution fact, not a static surface.

### 3. Worker memory has no accurate facet

MCP worker memory is neither `solver_resource.worker_stack` nor the existing solver `resource_limit` facet. Those represent stack reservation and solver rlimit-style resource bounds, not the worker `RLIMIT_AS` memory cap.

Recommended minimal central taxonomy addition:

- `solver_resource.worker_memory` with role `solver_resource_bound`

No additional facet is needed for wall-clock cancellation if the runtime object models it distinctly as an external worker invocation timeout: existing `solver_resource.external_tool_timeout` is accurate enough, and the canonical input/runtime field keeps it distinct from the solver timeout. Do not flatten it into `solver_resource.timeout`.

### 4. Import reuse lacks an accurate reuse/trust facet

The draft has facets for project cache, query cache, and proof-store reuse, but no import-reuse facet. `trust_admission.external_certificate_acceptance` is broader and must not be used as a substitute for the specific import-reuse lane.

Recommended minimal central taxonomy additions:

- `cache_reuse.import_reuse` with role `cache_or_reuse_identity`
- `trust_admission.import_reuse` with role `trust_admission`

This mirrors the proof-store pattern, where reuse identity and trust admission are separate facets. A separate proof-bundle facet is not required unless implementation exposes proof-bundle acceptance as a distinct lane from import reuse.

### 5. Runtime consumer policy has no precise facet

`verify-cert --runtime-policy` will be a new consumer input in #2046. Existing `consumer_policy.strictness`, `evidence_pin`, and `toolchain_pin` do not precisely describe runtime effective-configuration policy.

Recommended minimal central taxonomy addition:

- `consumer_policy.runtime_policy` with role `consumer_policy`

The existing `verify_certificate` capability input group `consumer_pins` is broad enough; no capability-contract input rename is needed.

### 6. Integration provenance rows are under-classified

Several existing orchestration handoff variables are present in the inventory but classified as `operational.general`/`operational_only`:

- `mumei.env.MUMEI_GENERATION_ID`
- `mumei.env.MUMEI_SOLVER_CONFIG_FINGERPRINT`
- `mumei.env.MUMEI_SOLVER_CACHE_KEY`
- `mumei.env.MUMEI_SOLVER_PROCESS_START_TIME`
- `mumei.env.MUMEI_CANCEL_REASON`

These are provenance metadata, not fresh-execution evidence. Recommended repo-local annotation revision:

- use existing `integration_injection.provenance_metadata` with role `integration_provenance` where appropriate;
- do not promote solver fingerprint/process metadata to trusted execution evidence;
- add `integration_injection` to allowed provenance kinds for rows that can be carried by the explicit MCP handoff, especially `MUMEI_VERIFICATION_TIMEOUT_MS` and `MUMEI_TASK_ID`.

No new taxonomy facet is strictly required for the orchestration-active marker or handoff facts: existing `integration_injection.provenance_metadata` is adequate, while the new canonical IDs themselves distinguish the active marker, solver timeout, wall-clock timeout, memory, and cache handoff inputs.

### 7. MCP optional/defaulted inputs need provenance annotations beyond `explicit_mcp`

The MCP rows currently list only `explicit_mcp` provenance. Runtime provenance must distinguish caller-supplied values from defaults or generated values:

- `timeout_ms` and `enable_cache` can be caller-omitted and defaulted;
- `task_id` can be caller-supplied or generated by the parent.

Recommended repo-local annotation revision:

- include `default` for defaulted MCP inputs;
- include `derived` or `producer_recorded` for generated task identity, according to final runtime capture semantics;
- keep `explicit_mcp` only for actually caller-supplied input, never infer it when the tool boundary cannot distinguish omission from an explicitly supplied equal value.

No central vocabulary addition is needed.

### 8. Internal execution lane bindings are absent

The contract has `verify-main` but no stage lane bindings for the execution lanes #2046 must distinguish:

- project cache;
- proof store;
- import reuse;
- query cache;
- MCP orchestration parent handoff.

If these lane IDs are intended to be interoperable consumer-visible lane instances rather than runtime-schema-local implementation detail, add small capability-contract stage bindings such as:

- `verify-project-cache` → `verify_contract`
- `verify-proof-store` → `verify_contract`
- `verify-import-reuse` → `verify_contract`
- `verify-query-cache` → `verify_contract`
- `mcp-orchestration-parent` → `verify_contract`

Recommendation: add them explicitly rather than overloading `verify-main` for every conditional sublane. Keep them as stage bindings; do not create new capabilities or move repo-local inventory into the central taxonomy.

## Items intentionally not treated as gaps

- Solver process metadata/fingerprint rows being operational is correct in spirit. They must not become trusted fresh-execution evidence. The needed change is provenance/annotation precision, not evidence promotion.
- Wall-clock cancellation does not need a new facet if represented as a distinct runtime resource field using existing `solver_resource.external_tool_timeout` plus distinct canonical input IDs.
- The orchestration handoff marker does not need a new facet if canonical IDs plus `integration_injection.provenance_metadata` are enough; adding a more specific facet would be acceptable but is not necessary for the minimal slice.
- `MUMEI_SOLVER_CACHE_SCOPE` should remain absent from canonical configuration rows. The runtime object may mention it only as a controlled dead-write diagnostic, never as effective configuration.

## Implementation consequence for #2046

The base #2045 interface is usable, but #2046 should plan a small explicit additive revision rather than inaccurate facet reuse:

1. central taxonomy additions: `cache_reuse.orchestration_result_cache`, `solver_resource.worker_memory`, `cache_reuse.import_reuse`, `trust_admission.import_reuse`, `consumer_policy.runtime_policy`;
2. capability-contract stage lane bindings if consumer-visible sublane identity is required;
3. repo-local mapping/annotation corrections for `[proof].cache`, MCP cache/default provenance, and integration handoff metadata;
4. version/revision drift tests proving runtime canonical IDs, facets, provenance kinds, states, and lane bindings exactly match the merged artifacts plus the explicit additive revision.

These are small controlled-vocabulary additions, not a backflow of repo-local inventory into the central taxonomy.
