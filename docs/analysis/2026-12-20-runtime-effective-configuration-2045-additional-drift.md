# Additional pre-merge drift note for PR #2048 / #2045

Date: 2026-12-20
Assessed head: `00867e6452de6e89a941d2a27d483217c954647a`

## Finding

`mumei.env.MUMEI_SOLVER_CONFIG_FINGERPRINT` and `mumei.env.MUMEI_SOLVER_CACHE_KEY` now combine:

- `cache_reuse.verification_cache_scope`
- `integration_injection.provenance_metadata`

The second facet is appropriate: the child verifier records these values as producer-declared provenance metadata. The first facet is not accurate. `cache_reuse.verification_cache_scope` is the facet for the project verification-cache scope controlled by `--cache-scope`; these two environment variables are not that scope control and do not make the child verifier execute or bypass the project verification cache.

## Recommended correction

Replace `cache_reuse.verification_cache_scope` with `cache_reuse.orchestration_result_cache` for those two rows, while retaining `integration_injection.provenance_metadata`, if the taxonomy is intended to represent their relationship to the MCP parent result-cache key.

A stricter alternative is to remove the cache facet entirely and keep only `integration_injection.provenance_metadata`, because the child verifier only records the values and does not consume them as cache-control input. Either correction is acceptable for #2046 as long as they are not mapped to project verification-cache scope.

Regardless of the chosen static classification, #2046 must continue to treat solver fingerprint/cache-key/process metadata as producer-declared provenance, never as trusted fresh-execution evidence.
