# report.json Schema

This document defines the JSON schema for `report.json` output by `mumei verify`.
External tools (e.g., [mumei-agent](https://github.com/mumei-lang/mumei-agent)) depend on this schema.

## Output Methods

- `mumei verify --json file.mm` — outputs report to stdout
- `mumei verify --report-dir <dir> file.mm` — writes report.json to specified directory

Without `--report-dir`, per-atom reports are staged in a private temp dir and
the final `report.json` is published to the current directory when the run
ends, so concurrent runs in the same directory each print their own result;
the copy left in the directory is from whichever run finished last.
An early exit before any atom is verified — an input error, a cross-spec load
failure, or unavailable Z3 — removes any `report.json` already present in the
output directory so it cannot be mistaken for this run's result.

## Rich Diagnostics

Human-facing diagnostics are powered by [miette](https://crates.io/crates/miette): multi-span source locations, compound constraint decomposition, and expression-level dataflow tracking can all be attached to one verification error.

### Multi-span output

```text
  × Verification Error: Effect constraint not satisfied for 'perform SafeFileRead.read(path)'
   ╭─[examples/server.mm:15:9]
14 │         let path = "/tmp/" + user_id + "/config.txt";
15 │         perform SafeFileRead.read(path);
   ·         ─────────────────────────────── constraint violated here
16 │
   ╰────
   ╭─[examples/server.mm:14:20]
14 │         let path = "/tmp/" + user_id + "/config.txt";
   ·                    ──────────────────────────────────── path constructed here
   ╰────
   ╭─[std/file.mm:3:5]
 3 │     where starts_with(path, "/tmp/") && not_contains(path, "..");
   ·           ──────────────────────────────────────────────────────── constraint defined here
   ╰────
  help: Sub-constraint [2/2] 'not_contains(path, "..")' may be violated.
        user_id に ".." が含まれていないか確認してください。
```

### Compound constraint decomposition

Each `&&`-joined sub-constraint can be evaluated and reported separately:

```text
  × Verification Error: Postcondition (ensures) is not satisfied.
   ╭─[examples/basic.mm:5:1]
 4 │   ensures: result > 0;
 5 │   body: x - 1;
   ·   ──────────── verification failed here
 6 │
   ╰────
  help: ensures の条件を確認してください。body の返り値が事後条件を満たすか検討してください
```

### Rich MCP JSON example

MCP clients consume the same information through `semantic_feedback`:

```json
{
  "failure_type": "precondition_violated",
  "semantic_feedback": {
    "violated_constraints": [
      {
        "param": "path",
        "constraint": "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        "sub_constraints": [
          {
            "index": 0,
            "raw": "starts_with(path, \"/tmp/\")",
            "satisfied": true
          },
          {
            "index": 1,
            "raw": "not_contains(path, \"..\")",
            "satisfied": false,
            "explanation": "'path' must not contain \"..\""
          }
        ]
      }
    ],
    "data_flow": [
      {
        "step": "concat",
        "line": 14,
        "col": 20
      },
      {
        "step": "perform",
        "line": 15,
        "col": 9,
        "constraint": "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")"
      }
    ],
    "related_locations": [
      {
        "file": "examples/server.mm",
        "line": 14,
        "label": "path constructed here"
      },
      {
        "file": "std/file.mm",
        "line": 3,
        "label": "constraint defined here"
      }
    ]
  }
}
```

LSP diagnostics include `relatedInformation` for multi-location errors, enabling IDE inline display of all related spans.

## Top-level Fields

| Field | Type | Required | Description |
|---|---|---|---|
| `status` | `"success" \| "failed"` | Yes | Verification result |
| `z3_version` | `string` | Yes | Four-component version of the libz3 linked into this verifier |
| `atom` | `string` | Yes | Atom name being verified |
| `input_a` | `string` | No | First input description (legacy; prefer `counterexample`) |
| `input_b` | `string` | No | Second input description (legacy; prefer `counterexample`) |
| `reason` | `string` | Yes | Human-readable result description |
| `context_reachability` | `"reachable" \| "unreachable" \| "unknown"` | Ensures reports | Satisfiability of the context used to verify postconditions |
| `ensures_outcomes` | `array` | Ensures reports | Per-clause postcondition outcome (`proved`, `vacuous`, `always_false`, `fails_on_some_inputs`, `fails`, `unknown`, `skipped`, or `assumed`) |
| `violation_type` | `string` | No | `"effect_mismatch"`, `"effect_propagation"`, etc. |
| `effect_violation` | `object` | No | Effect violation details (see below) |
| `semantic_feedback` | `object` | No | Rich diagnostics (see below) |
| `counterexample` | `object` | No | Z3 counter-example values |
| `failure_type` | `string` | No | Failure category code |
| `failed_clause` | `string` | No | Failing ensures conjunct on a postcondition violation |
| `failed_clause_label` | `string` | No | Optional label for the failing ensures conjunct; absent when unlabeled |
| `counterexample_fidelity` | `"exact" \| "bounded" \| "approximate"` | No | Exact means replayed under Mumei semantics and the violation reproduced; approximate means not replayed or replay was inconclusive; bounded means a bounded-depth phase produced the counterexample |
| `counterexample_provenance` | `object` | No | Per-value raising status and lowering, optional source type/solver symbol, and omitted internal solver symbols |
| `cover_results[].witness_provenance` | `object` | Cover results | Raising provenance for the corresponding witness |
| `requires_witness` | `object` | `ensures_unsat` failures | SAT witness of the requires region captured during spec validation, in the same flat string-map shape as `counterexample`. Scaffolding evidence for requires-region non-emptiness only — never correctness, adequacy, detection, separation, or semantic-equivalence evidence. Absent when the solver result was unsat, unknown, or timed out; witness absence is never a success signal |
| `requires_witness_provenance` | `object` | with `requires_witness` | Raising provenance for the requires witness, same shape as `counterexample_provenance` |
| `requires_witness_boundary` | `string` | with `requires_witness` | Fixed non-claim boundary text for the requires witness |
| `suggestion` | `string` | No | Fix suggestion text (counterexample や unsat core を踏まえた動的な修正提案が含まれる場合がある) |
| `span` | `object` | No | Source location (`file`, `line`, `col`, `len`) |
| `type_definition_locations` | `array` | No | Constraint source locations |

`counterexample` remains an object mapping source names to rendered strings.
The final top-level JSON from `mumei verify --json` always includes
`z3_version`, including early-error and summary reports; the version is
reported as `major.minor.build.revision`.
`counterexample_provenance.values` describes the same reported source values
with a `raised` or `unraisable` status and the lowering used. Unraisable values
retain their solver rendering and include a reason; their presence makes
`complete` false and `counterexample_fidelity` `"approximate"`.
`omitted_solver_symbols` lists internal solver values that were not emitted as
source counterexample fields.

Primitive lowering labels include `int` for integer-sorted source integers,
`bitvec_i64` and `bitvec_i32` for signed bit-vectors, `bitvec_u64` and
`bitvec_u32` for unsigned bit-vectors, `real_f64` and `real_f32` for exactly
representable real values, and `ieee754_f64` and `ieee754_f32` for matching
IEEE floating-point sorts. `str_length` and `array_length` identify the
solver-side length companions of `Str` and array parameters (`len(s)`); they
are reported in reconstruction-loss values and provenance.

Ensures reports include `context_reachability` and an `ensures_outcomes` entry
for each non-trivial lowered, skipped, or assumed clause. Each outcome entry
contains the source `clause` text and its classified `outcome`; an assumed
clause may also include its optional `label`. Assumed clauses are not sent to
the solver, and their warning is included in `diagnostics`. An unknown context
is never reported as unreachable. Unless a satisfiable `ctx ∧ ¬Q` query has already
established reachability, `context_reachability` comes from the existing Phase 6
final consistency check. Reports produced before Phase 6 without that evidence
use `"unknown"`. An unreachable context remains a contradiction error. The report attaches
`context_reachability: "unreachable"`, `"vacuous"` outcomes, and a diagnostic
explaining that every ensures clause would hold vacuously.
These keys are absent from cached (unchanged) results because verification was
not recomputed for that run.

## semantic_feedback.structured_unsat_core

When `failure_type` is `"invariant_violated"`, the `semantic_feedback` object includes a `structured_unsat_core` array. Each element is a `StructuredLabel` object:

| Field | Type | Description |
|---|---|---|
| `constraint_type` | `string` | One of: `"requires"`, `"refined_type"`, `"struct_field"`, `"quantifier"`, `"u64_nonneg"` |
| `param` | `string \| null` | Parameter name (for `refined_type`, `struct_field`, `u64_nonneg`) |
| `type_name` | `string \| null` | Type name (for `refined_type`) |
| `field` | `string \| null` | Field name (for `struct_field`) |
| `description` | `string` | Human-readable bilingual description |

The existing `conflicting_constraints` (array of description strings) and `raw_unsat_core` (array of raw Z3 label strings) fields are preserved for backward compatibility.

## semantic_feedback.minimal_unsat_core

When `failure_type` is `"invariant_violated"` and Z3 reports a contradiction, the `semantic_feedback` object includes a `minimal_unsat_core` array containing a deletion-minimal subset of tracked constraints that is still contradictory.
This diagnostic helps identify which constraints should be relaxed when revising a specification.

| Field | Type | Description |
|---|---|---|
| `minimal_unsat_core` | `array[string]` | Minimal set of constraint labels causing contradiction |
| `minimal_core_size` | `number` | Size of minimal core |
| `total_core_size` | `number` | Size of full unsat core |
| `reduction_ratio` | `number` | Ratio of minimal to full core (0.0 to 1.0) |
| `suggestion` | `string` | Human-readable suggestion for fixing the contradiction |

Example:

```json
{
  "failure_type": "invariant_violated",
  "minimal_unsat_core": ["track_refined_type_n::Pos", "track_requires"],
  "minimal_core_size": 2,
  "total_core_size": 5,
  "reduction_ratio": 0.4,
  "suggestion": "Minimal conflicting constraints: [track_refined_type_n::Pos, track_requires]. Consider relaxing one of these."
}
```

## semantic_feedback Object

| Field | Type | Description |
|---|---|---|
| `violated_constraints` | `array` | Array of constraint violation objects |
| `violated_constraints[].param` | `string` | Parameter name |
| `violated_constraints[].type` | `string` | Type name |
| `violated_constraints[].value` | `string` | Violating value |
| `violated_constraints[].constraint` | `string` | Constraint expression |
| `violated_constraints[].explanation` | `string` | Human-readable explanation |
| `violated_constraints[].suggestion` | `string` | Fix suggestion |
| `violated_constraints[].sub_constraints` | `array` | Decomposed sub-constraints |
| `data_flow` | `array` | Expression-level dataflow trace |
| `related_locations` | `array` | Multi-span source locations |

## effect_violation Object

| Field | Type | Description |
|---|---|---|
| `declared_effects` | `array` | Effects declared by the atom |
| `required_effect` | `string` | Effect required by the operation |
| `source_operation` | `string` | The operation that triggered the violation |
| `resolution_paths` | `array` | Suggested resolution options |
| `caller` | `string` | Caller atom name (for propagation) |
| `callee` | `string` | Callee atom name (for propagation) |
| `caller_effects` | `array` | Caller's declared effects |
| `callee_effects` | `array` | Callee's required effects |
| `missing_effects` | `array` | Effects missing from caller |

## cross_spec.json Schema

When cross-specification verification is enabled with `mumei verify --cross-spec-verify`, Mumei writes `cross_spec.json` in the report directory.

| Field | Type | Description |
|---|---|---|
| `contract_consistency` | `array` | Contract consistency check results between caller/callee atom pairs |
| `contract_consistency[].caller_atom` | `string` | Name of the caller atom |
| `contract_consistency[].callee_atom` | `string` | Name of the callee atom |
| `contract_consistency[].is_consistent` | `boolean` | Whether the caller/callee contract pair is consistent |
| `contract_consistency[].violations` | `array[string]` | Contract violations |
| `contract_consistency[].warnings` | `array[string]` | Non-fatal consistency warnings |
| `global_invariants` | `array` | Invariants inferred from repeated atom postconditions |
| `global_invariants[].invariant` | `string` | Invariant expression |
| `global_invariants[].source_atoms` | `array[string]` | Atoms contributing the invariant |
| `global_invariants[].confidence` | `number` | Ratio of contributing atoms to total atoms |
| `circular_dependencies` | `array[array[string]]` | Detected atom dependency cycles |
| `dependency_graph` | `array` | Dependency graph nodes |
| `dependency_graph[].atom_name` | `string` | Atom name |
| `dependency_graph[].dependencies` | `array[string]` | Atoms this atom depends on |
| `dependency_graph[].dependents` | `array[string]` | Atoms that depend on this atom |
| `summary` | `object` | Cross-specification summary |
| `summary.total_atoms` | `number` | Total number of atoms |
| `summary.consistent_calls` | `number` | Number of consistent contract calls |
| `summary.inconsistent_calls` | `number` | Number of inconsistent contract calls |
| `summary.circular_dependency_count` | `number` | Number of detected circular dependencies |
| `summary.global_invariant_count` | `number` | Number of inferred global invariants |

Example:

```json
{
  "contract_consistency": [
    {
      "caller_atom": "transfer",
      "callee_atom": "validate_balance",
      "is_consistent": true,
      "violations": [],
      "warnings": []
    }
  ],
  "global_invariants": [
    {
      "invariant": "balance >= 0",
      "source_atoms": ["transfer", "withdraw"],
      "confidence": 0.5
    }
  ],
  "circular_dependencies": [],
  "dependency_graph": [
    {
      "atom_name": "transfer",
      "dependencies": ["validate_balance"],
      "dependents": []
    }
  ],
  "summary": {
    "total_atoms": 2,
    "consistent_calls": 1,
    "inconsistent_calls": 0,
    "circular_dependency_count": 0,
    "global_invariant_count": 1
  }
}
```

`mumei verify --emit sarif` also writes `report.sarif` beside the report
artifacts. It contains a SARIF 2.1.0 run with atom-level and obligation-level
findings; see [the CLI reference](CLI.md#sarif-output) for its rule mapping and
properties.

## proof_graph.json Schema

`mumei verify --emit proof-graph` writes `proof_graph.json` in the report
directory (and implies cross-spec verification, so `cross_spec.json` is written
too). The document folds the cross-spec dependency graph, each atom's contract,
its trust-boundary classification and the session protocol violations into the
single artifact the interactive visualizer (`streamlit run visualizer/app.py`)
consumes; the `visualize_proof_graph` MCP tool returns the same document.

No new verdict vocabulary is introduced: `verification_status` carries the
existing per-atom status (`verified` / `failed` / `unverifiable` /
`escalation_candidate` / `unknown`) and `health` is the existing green/yellow/red
verification health used by `visualize_std_graph`.

| Field | Type | Description |
|---|---|---|
| `version` | `string` | Proof graph schema version (currently `"1.0"`) |
| `nodes` | `array` | One entry per atom in `cross_spec.json`'s `dependency_graph[]` |
| `nodes[].atom_name` | `string` | Atom name |
| `nodes[].source_file` | `string` | File the atom was parsed from, or `"<unknown>"` |
| `nodes[].requires` | `string` | Atom precondition |
| `nodes[].ensures` | `string` | Atom postcondition |
| `nodes[].effects` | `array[string]` | Declared effect names |
| `nodes[].dependencies` | `array[string]` | Atoms this atom calls |
| `nodes[].dependents` | `array[string]` | Atoms that call this atom |
| `nodes[].trust_boundaries` | `array` | P23 trust boundaries the atom crosses |
| `nodes[].trust_boundaries[].kind` | `string` | `trusted_atom`, `extern_ffi` or `effect_pre_override` |
| `nodes[].trust_boundaries[].rationale` | `string` | Why the boundary exists |
| `nodes[].verification_status` | `string \| null` | Per-atom status from this run; an imported / prelude atom takes `verified` from a fresh sibling proof certificate (matching `content_hash`, current Lean translator metadata), otherwise `null` |
| `nodes[].health` | `string` | `green` (proven, no boundary), `yellow` (trust boundary), `red` (failed / unverifiable) |
| `nodes[].session_protocol_violations` | `array[number]` | Indices into the top-level `session_protocol_violations[]` |
| `edges` | `array` | One entry per `dependency_graph[].dependencies` pair |
| `edges[].from` | `string` | Caller atom |
| `edges[].to` | `string` | Callee atom |
| `edges[].is_consistent` | `boolean` / `null` | `true` = checked and consistent, `false` = checked and inconsistent, `null` = the pair was never examined by cross-spec analysis ("not checked" is not reported as "no mismatch") |
| `edges[].violations` | `array[string]` | Contract violations for the pair |
| `edges[].warnings` | `array[string]` | Non-fatal consistency warnings for the pair |
| `session_protocol_violations` | `array` | Same objects as `cross_spec.json`, stored once and referenced by index |
| `circular_dependencies` | `array[array[string]]` | Detected atom dependency cycles |
| `summary` | `object` | `node_count`, `edge_count`, `green_count`, `yellow_count`, `red_count`, `trust_boundary_count`, `session_protocol_violation_count`, `circular_dependency_count` |

Example:

```json
{
  "version": "1.0",
  "nodes": [
    {
      "atom_name": "payment_client_request",
      "source_file": "tests/fixtures/session_types/payment_client.mm",
      "requires": "payment_id > 0",
      "ensures": "result == payment_id",
      "effects": ["PaymentChannel"],
      "dependencies": [],
      "dependents": [],
      "trust_boundaries": [
        {
          "kind": "effect_pre_override",
          "rationale": "atom overrides the effect state machine's initial state via `effect_pre`"
        }
      ],
      "verification_status": "verified",
      "health": "yellow",
      "session_protocol_violations": [0]
    }
  ],
  "edges": [],
  "session_protocol_violations": [
    {
      "kind": "deadlock_no_progress",
      "effect": "PaymentChannel",
      "caller_atom": "payment_client_request",
      "callee_atom": "payment_server_respond"
    }
  ],
  "circular_dependencies": [],
  "summary": {
    "node_count": 1,
    "edge_count": 0,
    "green_count": 0,
    "yellow_count": 1,
    "red_count": 0,
    "trust_boundary_count": 1,
    "session_protocol_violation_count": 1,
    "circular_dependency_count": 0
  }
}
```

## `verify --json` module summary

`mumei verify --json` emits a module-level summary payload alongside the counts.
`diagnostics` carries both advisory diagnostics (fragment / untyped-array
warnings) and one entry per rejected atom, so the failure reason is available
without parsing stderr. `warnings` stays advisory-only.

| Field | Type | Description |
|---|---|---|
| `code` | `string` | `failed`, `unverifiable`, or `escalation_candidate` (advisory entries keep their own code, e.g. `untyped_array_access`) |
| `severity` | `string` | `error` for `failed`, otherwise `warning` |
| `atom` | `string` | Atom the diagnostic belongs to |
| `message` | `string` | First line of the rendered verification error |
| `tags` | `array` | Status tag plus `z3_<result>` (e.g. `z3_sat`, `z3_unknown`) |
| `escalation_reason` | `string` | Present only for entries with `code: "escalation_candidate"` |

Advisory codes produced by the recursive-contract analysis are
`recursive_contract_needs_decreases` (atom on a recursive SCC where a member
lacks `decreases`) and `recursive_contract_unsupported` (the SCC uses a
feature outside the congruent-contract fragment: effects, `ref
mut`/`consume`, `async`, type params, `trusted`, assume-mode ensures, or
non-scalar `Int`/`Bool` signatures). Both carry `severity: "hint"` and never
change the verdict.

Every entry is an object with this field set; legacy string diagnostics coming
from `report.json` are normalised to `code: "note"` / `severity: "warning"` with
the original text as `message`. Entries are de-duplicated by (`atom`, `code`,
`message`), so two atoms failing with the same message keep separate entries.

```json
{
  "status": "failed",
  "failed": 1,
  "escalation_candidates": 0,
  "diagnostics": [
    {
      "atom": "move_buffer_into_two_tasks",
      "code": "failed",
      "severity": "error",
      "message": "Verification Error: Structured concurrency ownership violation in atom 'move_buffer_into_two_tasks': captured value `buf` is moved by concurrent sibling tasks 0 and 1 of the same task_group (concurrent double move)",
      "tags": ["failed", "z3_sat"]
    }
  ],
  "warnings": []
}
```
