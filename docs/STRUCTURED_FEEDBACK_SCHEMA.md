# Structured Feedback JSON Schema

Mumei verifier feedback uses the `p9-de/v1` loss-vector schema so AI repair
loops can consume counterexamples deterministically.

## Top-level feedback object

```json
{
  "status": "verification_failed",
  "error_type": "postcondition_violated",
  "outcome_class": "refuted",
  "raw_reason": "Postcondition violated.",
  "location": {"file": "src/example.mm", "line": 12},
  "reconstruction_loss": {
    "schema_version": "p9-de/v1",
    "formalization": {
      "specification_space": {
        "symbol": "S",
        "definition": "The contract/specification space induced by requires/ensures clauses."
      },
      "implementation_space": {
        "symbol": "V",
        "definition": "The verified implementation space induced by the atom body and path constraints."
      },
      "metric": "L_recon(S,V,c) = ||eval_S(c) - eval_V(c)|| over the Z3 counterexample c.",
      "zero_loss_condition": "L_recon = 0 iff no counterexample component has non-zero magnitude."
    },
    "violated_property": "result >= 0",
    "counter_example": {"x": -3},
    "loss_vector": [3.0],
    "loss_components": [
      {"variable": "x", "observed": -3, "magnitude": 3.0}
    ]
  },
  "feedback_instruction": "The `ensures` clause is not satisfied for inputs: x=-3."
}
```

## Required fields

| Field | Meaning |
| --- | --- |
| `status` | `verification_failed` or `verification_passed`. |
| `error_type` | Machine-readable failure type; nullable on success. |
| `location` | Source location object `{file,line}`; nullable when unavailable. |
| `reconstruction_loss` | Nullable `p9-de/v1` loss vector payload. |
| `feedback_instruction` | Actionable repair guidance for agents. |

An `encoding_error` means the verifier could not resolve a name or encode an
expression. It is not a refuted contract: these reports have no counterexample
or reconstruction loss. The diagnostic describes what could not be resolved or
encoded.

## Normalized outcome (additive)

New feedback includes `outcome_class`; older producers can omit it.
`raw_reason` is optional and preserves the solver's reason for returning
unknown verbatim when available, otherwise the existing report reason or
diagnostic. Neither field replaces the existing `status`, `error_type`,
`failure_type`, or `reason`.

| `outcome_class` | Meaning |
| --- | --- |
| `passed` | Verification accepted the obligation, including cached or trusted acceptance; not necessarily a fresh solver proof. |
| `refuted` | A definite obligation violation, such as a counterexample to an ensures clause. Not all violations carry a model. |
| `contradictory_spec` | Spec validation found inconsistent requires or ensures clauses. |
| `vacuous` | The verifier found the context unreachable after adding body constraints, or its opt-in mutation check rejected the specification as vacuous. |
| `timeout` | The solver reported a timeout, including Z3's `canceled` reason from a primary solver configured with a deadline. |
| `resource_limit` | The solver hit its resource limit, or the verifier exhausted its constraint budget. |
| `unsupported_fragment` | The verifier could not lower a supported-language construct to this backend (including W1-2 skipped clauses), or the solver explicitly reported incompleteness for the fragment. Nonlinear or quantified syntax alone does not imply this outcome. |
| `encoding_error` | The verifier could not resolve or encode the input. |
| `unknown` | No more specific supported classification applies (e.g. ambiguous cancellation or a spurious candidate that did not validate). |

`verify --json` exposes the same classification on a single-atom report.
For a summary, non-passing atoms with the same class share that class; mixed
classes produce `unknown` and individual reasons appear in
`structured_feedback`. When only the normalized classes differ, the CLI
retains the legacy atom report and puts the per-atom feedback in
`atom_feedback`; the top-level `outcome_class` still describes the whole run.
Per-atom feedback includes `failed_clause`, `failed_clause_label`, and
`violated_constraints` when available. MCP forwards the verifier's fields
rather than reclassifying solver reasons.

## Reconstruction loss payload

`L_recon(S,V,c)` measures the reconstruction gap between:

- `S`: specification space from contracts (`requires`, `ensures`, invariants).
- `V`: implementation space from atom body/path constraints.
- `c`: Z3 counterexample assignment.

`loss_vector` is ordered by counterexample key. `loss_components` preserves the
same magnitudes with the originating variable name and observed value so agents
can choose targeted repairs instead of rewriting unrelated code.

Zero loss is valid only when every component magnitude is `0` (within solver
epsilon) or the vector is empty.

## Versioning

Schema versions are stable strings under `schema_version`.

- `p9-de/v1`: current loss vector shape.
- Additive fields are allowed in `p9-de/v1`.
- Required-field changes must use a new version such as `p9-de/v2`.

Consumers should ignore unknown fields and route unsupported
`schema_version` values to manual review instead of weakening proofs.
