# Assurance Matrix

`mumei claims app.mm --format both --out-dir reports` writes the matrix as
`assurance_matrix` in `reports/claimbook.json`, a table in
`reports/CLAIMBOOK.md`, and per-state counts to stdout. The MCP tool
`get_assurance_matrix(module_path)` returns the same JSON object by invoking
`claims` on a repo-relative `.mm` file with its default certificate lookup.
Use the CLI for explicit certificate, Lean opt-in, trust-inventory, chain,
external-check, observation, and controls inputs.

## Projection contract: `mumei.assurance-matrix/v1`

The object contains `schema`, `rows`, `by_state`, and the Claim Book
`trusted_base`. Each row has `subject`, `claim`, `state`, and `detail`.
Subjects are atom names, native-chain row keys, or the module for stage-wide
gaps. The same subject can have several claims. `by_state` counts **rows**,
includes zero entries, and is not a score or verdict.
Markdown's Scope column includes semantic profiles and correspondence limits,
including in Markdown-only reports.

| State | Meaning |
| --- | --- |
| `deductively_established` | Current recorded solver discharge for a source contract, within the attached `semantic_profile`; not fresh solver execution or independent acceptance. |
| `bounded` | Recorded correspondence limited to the exact profile and input domain in `correspondence`, including its exclusions; not a general equivalence claim. |
| `heuristic` | Negative-control results for the reported mutation set, not evidence for all implementations. |
| `observational` | Reported observations only. Sample counts and outcomes do not imply quantified bounds or executable correspondence. |
| `assumed` | Trusted declaration or disclosed premise/boundary, not independently established. |
| `identity_only` | Byte/fingerprint equality or matching input hashes for a self-reported external check. Neither implies semantic agreement or validates tool completion. |
| `inconsistent` | Negative evidence within the indicated scope; e.g. a solver counterexample is not a runtime reproduction. |
| `unknown` | Inconclusive solver or recorded Machine TV result, including timeout and resource exhaustion. |
| `unsupported` | Source profile or correspondence not supported. |
| `stale` | Recorded evidence no longer matches current inputs, including source changes, orphaned entries and stale external checks. |
| `unchecked` | Missing or incomplete evidence, including atoms without samples or tested mutations, or a correspondence that was not evaluated. |

Optional row fields carry the underlying evidence scope: `semantic_profile`
uses Proof Certificate evidence-generation metadata; `correspondence` carries
the existing row/cell projection including endpoints, evidence pin, bounded
profile, input domain, exclusions and recheck limits; `observation` and
`negative_controls` use the Claim Book payloads. Trust rows can include
`assumed_clauses` and `limiting_premises`. Collect the full Trust Inventory
with `--trust-inventory` for entries such as extern boundaries.

## Consumer rules and non-goals

- Preserve every row and its limits when rendering or filtering; an aggregate
  view must show `unknown`, `unsupported`, `stale` and `unchecked` counts.
  An unfamiliar schema or state must not become a success.
- Source → obligation, IR, object, native executable and runtime observations
  are distinct claims. Do not infer one edge from another or compose adjacent
  evidence into end-to-end correctness. A supplied chain cell is recorded
  evidence, not a fresh recheck. Use the supplied procedure where available.
- Use `mumei verify-cert <certificate> <input> --strict` with the intended policy for
  acceptance. V1 projects only profile-bound Z3 source discharges to the
  deductive state; legacy/profile-free or standalone Lean results remain
  visible in the Claim Book but are not promoted by the matrix.
- Standalone finite replay and model-check reports are not ingested by this
  projection. Consumers must preserve the exact input/trace/step bounds and
  model assumptions when presenting them separately. A passed bounded check,
  observed execution, hash match or external-tool completion cannot
  establish unrestricted proof.
- No new proof grade, automatic promotion, universal semantic IR, or
  whole-program correctness. Existing Claim Book, Proof Certificate,
  Trust Inventory and acceptance gates are unchanged.
