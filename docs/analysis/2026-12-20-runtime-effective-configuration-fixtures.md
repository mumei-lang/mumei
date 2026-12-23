# Runtime effective-configuration fixture design (#2046)

Date: 2026-12-20
Status: design-only fixture matrix; implementation waits for merged #2045 canonical artifacts.

This file expands the fixture matrix in the runtime effective-configuration design into concrete test cases. Fixture names are proposals. Exact canonical IDs and state strings must be read from the merged #2045 artifacts at implementation time.

## Test layering

1. Rust unit tests for capture helpers:
   - clap value-source extraction;
   - raw manifest key-presence extraction;
   - process-start environment snapshot versus post-resolution internal propagation;
   - per-atom timeout derivation and reuse labeling;
   - semantic cross-check validation.
2. Rust integration tests for CLI producer behavior using temporary projects and `mumei verify --proof-cert`.
3. Rust/Python schema tests for closed runtime schema validation and canonical-ID drift against #2045 artifacts.
4. Python MCP tests for `verify_with_orchestration` provenance propagation.
5. End-to-end `verify` -> `verify-cert` producer/consumer tests with positive and negative policy fixtures.
6. Secret-hygiene tests using obviously fake sentinel values.

## Producer positive fixtures

### P01 explicit CLI solver timeout

Input shape:

- command: `mumei verify --proof-cert --solver-timeout=5 --output <cert> <input.mm>`
- no `[proof] timeout_ms` in manifest.

Expected facts:

- `mumei.cli.verify.solver_timeout` value `5`, provenance `explicit_cli`, capture point `argv_pre_profile`.
- `mumei.config.proof.timeout_ms` absent or explicitly recorded as absent/defaulted without value `5` provenance.
- base solver timeout effective fact value `5`, selected provenance `explicit_cli`.
- internal propagation row for `mumei.env.MUMEI_VERIFICATION_TIMEOUT_MS` value `5`, provenance `internal_propagation`, distinct from any ambient/injected row.

### P02 default solver timeout

Input shape: no CLI timeout and no manifest timeout.

Expected facts:

- CLI timeout row absent/not explicitly supplied.
- manifest timeout key absent.
- effective base timeout `10000`, provenance `default`.
- default provenance distinguishable from P01/P03 even when P03 also uses value `10000`.

### P03 manifest solver timeout explicitly equal to default

Manifest:

```toml
[proof]
timeout_ms = 10000
```

Expected facts:

- raw manifest key presence is true.
- effective base timeout provenance `config_file`.
- not mislabeled as `default` merely because the value equals 10000.

### P04 string-constraint atom timeout

Use a minimal atom whose requires/ensures or symbolic effect argument triggers one of the executor string-constraint recognizers, for example a contract containing `starts_with(...)`.

Expected facts:

- atom solver timeout `base_ms` equals the selected run base timeout.
- `multiplier=2` when only string constraints are present.
- `effective_ms=base_ms*2`.
- `multiplier_reasons` contains `string_constraints`.
- no other atom in the same run inherits this per-atom multiplier.

### P05 array-forall atom timeout

Use a minimal array contract such as a non-negative-length array with `forall(i, 0, n, arr[i] >= 0)`.

Expected facts:

- `multiplier=3` when array-forall is present without string constraints.
- `effective_ms=base_ms*3`.
- `multiplier_reasons` contains `array_forall`.
- base and effective timeout remain separate fields.

### P06 combined string plus array-forall shape

Expected facts:

- `multiplier=3`.
- both `string_constraints` and `array_forall` reasons are preserved, or a stable combined reason is used consistently.
- fixture documents whichever implementation semantics the executor actually uses; it must not guess precedence.

### P07 audit profile expansion

Command includes `--profile audit` and does not explicitly pass vacuity/loop flags.

Expected facts:

- profile row provenance `explicit_cli`.
- vacuity and loop-detection effective settings provenance `profile_expansion`.
- strict imports/array types/warn fragment rows also reflect expansion where in slice scope.

Variant P07b: `--profile audit --enable-vacuity-check` must keep vacuity provenance `explicit_cli`, not downgrade it to profile expansion.

Variant P07c: manifest-only audit profile must use `config_file` for the profile input and `profile_expansion` for expanded flags, with no CLI provenance.

### P08 project-cache hit

Run the same source twice without changing proof-relevant content. Ensure project cache is present and reused.

Expected facts for second run:

- project-cache lane executed.
- atom `reuse_kind=project_cache` or equivalent controlled vocabulary.
- `fresh_solver_invocation=false`.
- no fresh solver execution provenance is attached merely because solver metadata environment fields exist.
- cache hit does not erase the original evidence-generation semantic identity.

### P09 proof-store reuse

Run with proof-store enabled in a temporary store, then rerun under reusable conditions.

Expected facts:

- proof-store lane execution/applicability separate from project-cache lane.
- reused atom `reuse_kind=proof_store`.
- `fresh_solver_invocation=false`.

### P10 import reuse

Use two modules where one imports an already verified atom/module through the existing import verification path.

Expected facts:

- import-reuse lane executed.
- reused atom `reuse_kind=import`.
- absent evidence-generation metadata on import-reused atom is represented as reuse/not evaluated, not as a default semantic mode.

### P11 query cache enabled

Set `MUMEI_QUERY_CACHE=1` before invoking verify.

Expected facts:

- `mumei.env.MUMEI_QUERY_CACHE` value is process-start `environment` provenance unless the explicit orchestration handoff marker establishes integration injection.
- query-cache lane state is either accurately recorded or `not_evaluated`; presence of the variable alone is not execution evidence.

### P12 vacuity env var not applicable to verify

Set `MUMEI_ENABLE_VACUITY_CHECK=1` and run `mumei verify` without `--enable-vacuity-check`.

Expected facts:

- env input row is present with value `1` or non-sensitive equivalent.
- applicability is `not_applicable` for the verify lane.
- effective vacuity setting is false/not enabled from that variable.
- evidence-generation cross-check remains consistent.

### P13 MCP orchestration provenance

Invoke or mock `verify_with_orchestration` with distinctive non-secret values:

- timeout `1234`;
- task id fake fixed test identifier;
- cache enabled and disabled variants;
- memory limit fake small positive value;
- worker wall-clock input distinct if supported.

Expected facts in child certificate/runtime object:

- the explicit orchestration-active marker is present and internally consistent before any row uses `integration_injection` provenance;
- MCP surface rows identify integration injection only through that explicit handoff, not by guessing from compatibility variables;
- canonical injected solver timeout, pre-write compatibility `MUMEI_VERIFICATION_TIMEOUT_MS`, and internal propagation after child resolution are distinct rows/facts;
- memory limit and wall-clock cancellation timeout appear as resource-bound facts, not only inside `solver_config_fingerprint`;
- task identity appears only through the registered non-sensitive task field because correlation is required; unrelated free-form details are omitted;
- cache policy input is explicit; parent cache lookup outcome (`disabled` or `miss` before child execution) is a closed handoff fact; cache lane execution remains separate. A parent cache hit is tested at MCP level as no fresh child certificate/runtime object rather than falsely represented as fresh child execution;
- caller-supplied and generated task IDs are distinguishable through closed handoff facts.

### P14 secret hygiene canary

Set a fake sensitive-looking value in an environment variable that is in the registry and classified sensitive, plus fake sentinel values in non-applicable positions where useful.

Expected facts:

- no sentinel value appears in certificate bytes, stdout, stderr, `verify-cert` output, policy output, logs, fixture snapshots, or docs.
- sensitive rows are presence/redacted only.
- no environment dump key inventory beyond the closed whitelist appears.

## Producer/consumer negative fixtures

### N01 ambient env provenance rewritten as internal propagation

Construct a runtime object or producer test harness where ambient `MUMEI_VERIFICATION_TIMEOUT_MS` is labeled `internal_propagation` even though it existed at process start.

Expected result: producer consistency test failure or consumer rejection with stable reason. Raw value is not echoed.

### N02 internal propagation erased

Object records only the ambient/injected timeout row and omits the post-resolution internal self-write even though verify performed it.

Expected result: fixture validation failure because provenance history is incomplete for the slice.

### N03 flattened timeout

Object emits only a single run-wide timeout for atoms with different multipliers.

Expected result: schema/fixture validation failure. Consumer must not reconstruct effective timeout by guessing.

### N04 cache hit marked fresh

Object marks a project-cache-hit atom `fresh_solver_invocation=true`.

Expected result: `verify-cert` fail closed or policy rejection; never accepted as fresh solver execution.

### N05 proof-store/import reuse marked fresh

Same as N04 for proof-store and import reuse.

### N06 semantic contradiction: integer encoding

Runtime atom fact says bitvector while evidence-generation metadata says mathematical integer, or vice versa.

Expected result: fail closed. Reason is stable and does not echo untrusted atom names.

### N07 semantic contradiction: f64 model

Runtime says IEEE754 while evidence-generation says the other supported model, or vice versa.

### N08 semantic contradiction: assurance flags

Runtime vacuity/fixed-width overflow effective facts contradict evidence-generation fields.

### N09 unknown runtime schema version

Certificate contains `mumei.runtime-effective-configuration/v2` or another unknown value.

Expected result: fail closed as unsupported version; never interpreted as v1.

### N10 malformed runtime object

Examples:

- field is array instead of object;
- atom index wrong type;
- multiplier non-integer or zero;
- provenance kind outside vocabulary;
- duplicate atom indices.

Expected result: fail closed with stable malformed-object reason.

### N11 unknown canonical ID

Add a canonical ID not in the merged #2045 artifact.

Expected result: fail closed. The offending untrusted string is not echoed in stderr/JSON diagnostics.

### N12 unknown facet ID

Add a derived setting facet not in the taxonomy.

Expected result: fail closed.

### N13 declared unmapped evidence-affecting surface

Set `coverage.unmapped_evidence_affecting_surfaces` non-empty or use an escape-hatch field claiming incomplete mapping.

Expected result: fail closed. Runtime facts cannot be treated as complete effective configuration.

### N14 lane mixing

Examples:

- `MUMEI_ENABLE_BOUNDED_AGGREGATES` reported applicable on ordinary verify;
- `MUMEI_ENABLE_VACUITY_CHECK` reported applicable on verify;
- build-only/proof-cache semantics imported into verify without lane distinction.

Expected result: lane consistency validation failure.

### N15 producer self-certification as consumer acceptance

Runtime object includes fields such as `consumer_accepted`, `policy_passed`, or equivalent positive acceptance claims.

Expected result: closed schema rejection; producer facts cannot encode consumer verdicts.

### N16 stale solver process metadata treated as fresh execution

Certificate has solver process metadata/fingerprint but runtime reuse outcome says cache/import reuse.

Expected result: reuse outcome wins for runtime execution state; stale metadata is not used as freshness proof. If metadata is contradictory enough that consistency cannot be established, fail closed.

### N17 legacy certificate without runtime object

Expected result: not a malformed object. Runtime provenance is `runtime_provenance_not_established`; semantic-sensitive consumption remains governed by evidence-generation gates. Legacy freshness, integrity, toolchain-pin, evidence-pin, and z3 validation remain usable when those validations independently pass. Only a runtime policy or consumer path explicitly requiring runtime facts becomes fail-closed/not-established. The absence must not be interpreted as default-mode runtime configuration.

### N18 integration injection inferred without explicit handoff marker

Certificate/runtime object labels compatibility environment variables as `integration_injection` merely because they are present, while `MUMEI_ORCHESTRATION_ACTIVE` or the final registered equivalent marker is absent/inconsistent.

Expected result: producer consistency failure or consumer rejection. The rows may be `environment`, `unknown`, or `producer_recorded` according to what is established, but never fabricated integration injection provenance.

### N19 unnecessary free-form producer text

Runtime object copies arbitrary source details, diagnostics, command lines, or attacker-controlled text beyond the minimum registered non-secret correlation fields.

Expected result: closed schema/secret-hygiene failure. Stable machine detail codes are acceptable; free-form text is not.

## Consumer policy fixture proposal

`mumei.runtime-consumer-policy/v1` should be intentionally narrow. Proposed positive policy shape:

```json
{
  "schema": "mumei.runtime-consumer-policy/v1",
  "requirements": [
    {
      "kind": "surface_value",
      "canonical_id": "mumei.cli.verify.solver_timeout",
      "value": 5,
      "provenance_any_of": ["explicit_cli"]
    },
    {
      "kind": "atom_execution",
      "atom_index": 0,
      "fresh_solver_invocation": true,
      "execution_state": "resolved"
    },
    {
      "kind": "atom_timeout",
      "atom_index": 0,
      "base_ms": 5,
      "multiplier": 1,
      "effective_ms": 5
    }
  ]
}
```

Negative policy fixtures mutate one requirement at a time and must produce `rejected`/`not_established` consumer output without modifying the producer certificate. Complex expression logic, implications, variable binding, or a general pin DSL are non-goals.

## Certificate compatibility fixture

Produce a certificate with runtime metadata, then simulate an old typed consumer that parses and reserializes while dropping unknown additive fields.

Expected assertions:

- shortened serialization cannot re-establish the original certificate hash;
- compatibility documentation classifies this as integrity not established;
- the difference is not reported as semantic evidence equivalence and not automatically as proof tampering beyond what hash verification can establish.

## Drift gates

- every canonical ID used in runtime implementation/tests exists in merged #2045 mapping;
- every facet ID exists in taxonomy;
- provenance/execution/applicability states are members of central vocabulary;
- lifecycle state `active` and no `deprecated`/`withdrawn` IDs are silently consumed;
- MCP/env/CLI inventory generation artifacts and runtime whitelist stay synchronized;
- no runtime fixture hard-codes unregistered environment variables.
