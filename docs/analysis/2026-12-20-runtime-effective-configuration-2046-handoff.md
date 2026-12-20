# Runtime effective-configuration implementation handoff (#2046)

Date: 2026-12-20
Branch: `devin/1797753215-runtime-effective-config`
Base: `develop` / `0a36806baf91e2cbf6445ea2c50a7f8c0457990e` (post-#2045 merge)

## Current state

This is a WIP implementation checkpoint. It is not ready for review. The working tree was made compile-clean before handoff and reference docs were regenerated, but the required automated regression suite and full validation have not been added or run.

Implemented in the working tree:

- additive `runtime_effective_configuration` embedded in proof certificates before certificate integrity refresh;
- producer validation helpers in `mumei-core/src/runtime_config.rs`;
- runtime schema validation in `verify-cert`, including fail-closed handling for unsupported schema, malformed shape, unknown canonical IDs/facets/lanes, semantic contradictions, and closed exact-match `--runtime-policy` evaluation;
- provenance capture for clap `value_source`, raw manifest key presence, process-start environment, MCP tool inputs, and internal `set_var` propagation;
- solver runtime capture preserving per-atom base timeout, multiplier, multiplier reasons, and effective timeout;
- explicit MCP orchestration handoff inputs: `MUMEI_ORCHESTRATION_ACTIVE`, solver timeout, wall-clock timeout, memory limit, cache outcome, and task-id source;
- runtime representation for project cache/proof-store/query-cache/import reuse lanes without promoting reuse to fresh solver execution;
- additive taxonomy/mapping annotations for new orchestration surfaces;
- JSON Schemas: `schema/runtime-effective-configuration.schema.json` and `schema/runtime-consumer-policy.schema.json`;
- regenerated CLI/env reference docs.

Manual smoke evidence already observed:

- fresh `--solver-timeout 1234` certificate: runtime validation `valid`, atom timeout base/effective 1234, multiplier 1, fresh solver invocation true;
- matching exact-match policy accepted with exit 0;
- mismatched timeout policy rejected with exit 1 (`atom_timeout_mismatch`);
- malformed policy rejected with exit 1;
- runtime schema `/v2` rejected with exit 1 (`unsupported_runtime_schema`);
- legacy `tests/fixtures/proof-cert/legacy_policy_70.proof-cert.json` remains exit 0 without `--runtime-policy`, with runtime status `runtime_provenance_not_established`;
- legacy certificate plus `--runtime-policy` exits 1 with policy status `not_established`;
- MCP handoff environment produces `integration_injection` rows for canonical MCP inputs and separately records pre-internal propagation of `MUMEI_VERIFICATION_TIMEOUT_MS`.

Validation completed at handoff:

- `cargo check -q --workspace --all-targets` passes (after fixing missing `runtime_effective_configuration` fields in test constructors);
- `cargo clippy -q --all-targets -- -D warnings` passes;
- `MUMEI_UPDATE_REFERENCE_DOCS=1 cargo test -q --bin mumei reference_docs` passes.

## Important implementation decisions already applied

- `MUMEI_ORCHESTRATION_ACTIVE` is a non-secret parent-controlled handoff declaration, not ambient environment authentication.
- Compatibility env presence alone must not be labeled integration injection.
- Parent orchestration cache hit normally means no child certificate/runtime object exists; handoff cache outcome is `disabled` or `miss` only.
- Runtime facts are producer-declared operational provenance, not consumer acceptance evidence.
- Runtime metadata absence must not break legacy freshness/integrity/toolchain/evidence-pin/z3 validation.
- Runtime policy is a closed exact-match fixture, not a general DSL.
- `MUMEI_SOLVER_CACHE_SCOPE` remains a dead-write diagnostic, not canonical effective configuration.
- The implementation now treats explicit positive `MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS` as the effective solver timeout when CLI `--solver-timeout` is absent. This is an explicit MCP handoff behavior change and must be reviewed/tested, not silently treated as compatibility env inheritance.
- `execution_state` is schema-local in `mumei.runtime-effective-configuration/v1` and uses only `resolved`, `not_evaluated`, `not_applicable`, `feature_not_executed`.

## Known incomplete work / risks

1. No automated Rust/Python regression tests have been added yet.
2. Schema tests have not been added; the two new schemas were checked manually against one generated object and one policy fixture.
3. `.github/workflows/contract-vocabulary.yml` path filters have not yet been updated for the new schema files.
4. MCP tests have not been updated for the new handoff env vars.
5. `docs/NAMING.md` currently contains only general rules; evaluate whether explicit naming notes are required by tests or review.
6. The runtime object needs a careful five-aspect review for semantic precision. In particular:
   - optional absent solver timeout provenance/resolution was corrected in source but not rebuilt/retested;
   - proof-store lane observations when disabled/missing may need refinement;
   - profile-expanded boolean provenance and clap `value_source` behavior need broad verification;
   - project-cache hit behavior needs automated verification after cache deletion/setup;
   - string constraints and array-forall multiplier fixtures need automated verification.
7. Full `cargo fmt`, `clippy`, `lib+bins`, integration, and Python tests have not been run.
8. No PR has been opened yet.

## Recommended next steps

1. Review the current diff before committing further; preserve the compile-clean checkpoint.
2. Add integration tests in a new `tests/runtime_effective_configuration_cli.rs` or equivalent, covering positive provenance, timeout multipliers, cache reuse, MCP handoff, semantic contradiction rejection, unknown schema/canonical/facet, malformed runtime object, exact-match policy acceptance/rejection, legacy absence compatibility, and secret canary absence.
3. Extend `tests/test_proof_cert_schema.py` or add a registered Python test validating runtime/policy schemas and positive/negative fixture shapes.
4. Update `.github/workflows/contract-vocabulary.yml` path filters for the new schemas.
5. Add MCP server tests asserting closed handoff facts are injected and cache outcome/task-id source are correct.
6. Run naming/reference/config tests, clippy, fast suite, full CI integration lane, and MCP pytest tests.
7. Open the draft PR from this branch, then perform the required five-aspect self-review. Do not merge or close the issue.
