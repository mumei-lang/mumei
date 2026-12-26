# Canonical elaborated contract inspection

`mumei inspect-contract` is a read-only inspection surface for the contract a `.mm` atom means after parsing, import/prelude resolution, monomorphization, clause splitting, quantifier extraction, clause-mode classification, and HIR lowering.

It answers a narrower question than verification: **what contract did the toolchain elaborate?** It does not answer whether that contract is proven.

```bash
mumei inspect-contract input.mm
mumei inspect-contract input.mm --format json
```

The command does not run Z3, write proof certificates, update the proof cache, or validate a certificate. Directory input is not supported in this first slice; invoke it once per `.mm` file. Atoms declared in the input file are the report records; imported atoms are used as resolution/verification environment (for example transitive semantic-mode selection) but are not themselves listed.

## Why this exists

The surface syntax a reviewer reads is not always the exact obligation a verifier consumes. Examples include:

- `requires assume:` and `ensures check:` clauses are retained differently in caller-facing and body-facing verification views.
- top-level quantified preconditions are extracted from the requires text into structured quantifier objects.
- compound contracts are split into conjuncts before lowering.
- `semantics:` selects a verification encoding, and an unsupported value must not silently degrade into the default encoding.
- an atom can be outside the Z3-stable fragment even when its syntax and HIR lowering are valid.

Making those transformations visible is a soundness feature, not only a UX feature.

## JSON schema

The top-level schema literal is:

```text
mumei.canonical-contract-report/v1
```

Important top-level fields:

| Field | Meaning |
|---|---|
| `version` | Mumei compiler version |
| `file` | Input file as passed to the CLI |
| `boundary` | Honesty boundary for the report |
| `atoms[]` | Per-atom canonical contract records |
| `summary` | Atom, warning, and unlowerable-item counts |
| `obligation_id_poc` | Optional [read-only trial projection](OBLIGATION_ID_POC.md) for a subset of contract predicates |

Each atom record contains:

| Field | Meaning |
|---|---|
| `name` | Atom name; impl methods use qualified names such as `Counter::get` |
| `surface` | Source-level requires/ensures/cover/decreases/effect declarations, clause labels/modes, and extracted quantifier constraints |
| `surface_contract_hash` | SHA-256 binding over the `surface` object using `canonical-contract-json-v1` |
| `surface_contract_hash_algorithm` | Currently `sha256(canonical-contract-json-v1)` |
| `core_semantics` | Read-only `mumei.core-source-semantics/v2` admission, exclusions and definedness obligations |
| `canonical` | Elaborated signature, clauses, quantifiers, verification views, type contracts, semantic mode, logic-fragment classification, effects, resources, consumption/loop bounds, trust level, and trust boundaries |
| `canonical_contract_hash` | Stable hash of the canonical representation described below |
| `canonical_contract_hash_algorithm` | Currently `sha256(canonical-contract-json-v1)` |
| `canonical_contract_hash_scope` | Currently `elaborated_representation_not_semantic_equivalence` |
| `atom_content_hash` | Existing proof-relevant atom content hash used by certificate machinery |
| `warnings[]` | Machine-readable review warnings |

### Verification views

`canonical.verification_views` exposes the four contract views used by verification:

- `body_requires`
- `caller_requires`
- `body_ensures`
- `caller_ensures`
- `dropped_conjuncts`

This is the main surface-vs-elaborated diff in the first implementation slice. For example, a `requires assume:` conjunct remains available while checking the body but is not a caller obligation; the report shows that explicitly instead of letting the reader infer it from the surface text.

### Higher-order transfers

A JSON inspection row in `higher_order_transfers` describes a call in the atom
body, including nested calls, that passes a value to a typed parameter with a
`contract(...)` annotation. Local aliases of a concrete `atom_ref` are tracked
lexically. A join retains a target only if all alternatives agree; a loop
invalidates references that it may reassign. The row compares the parameter
and the concrete `atom_ref` target: their
signatures, clause origins, flat effect sets, ownership modes, and declared
termination or cancellation components. An omitted effect set on the type is
shown as `null`, not an explicit empty list. `not_declared` makes no
termination or cancellation guarantee. An unresolved value is not treated as
having a default contract.

The verifier checks this metadata before importing callee facts. This profile
supports by-value inputs and unconstrained effects, including hierarchies.
`contract(f): resources: [Db];` permits callbacks to declare `Db` only if the
receiving atom also declares it. An omitted resource allowance is empty.
The target's resource set includes declarations and acquisitions in its own
body and in reachable direct calls and statically resolved indirect calls.
An indirect call whose resource footprint cannot be determined prevents the
transfer. Calling a callback while holding a resource requires a known
allowance and strictly higher priorities for all resources in that allowance.
`termination: total` permits targets with atom-level termination measures;
it does not make loop termination or transitive termination available as a
proof fact. Borrowing, consumption, stateful and qualified effects, and
concurrency remain fail-closed. This check does not infer transitive
termination or cancellation.

In integer semantics, Boolean slots and connectives, and integer comparisons
with addition, subtraction, and multiplication, can carry a query and a
query ID. Slots are stable across renaming, and the origin
distinguishes an omitted clause from an explicit `true`. `query_status` records
whether the clause was lowered, excluded by non-integer semantics, rejected by
checked parsing (`parse_error`), or parsed but outside the inspection query
subset (`unsupported_expression`). A query and query ID are present exactly
when the status is `lowered`. Present sources are parsed before semantics
filtering, so `parse_error` takes precedence even in bitvector semantics.
Absent-source clauses are lowered as `["bool", true]` in integer semantics;
in bitvector semantics they retain `not_int_semantics`.

New rows use the `mumei.higher-order-contract/v2` schema. Baseline validation
continues to accept legacy v1 rows with the previous clause keys, and validates
the v2 `query_status`/query consistency. New v2 rows also record the callback
resource allowance or the target's reachable `resources`, along with sorted,
deduplicated `resolved_effects` on each contract.
The latter expand `includes`; parent subeffect relationships are used during
containment checking but do not replace leaf names in the report. Older v2
rows without either field remain readable. A `parse_error` clause makes the
transfer `unresolved` with reason `contract clause does not parse`. Other
unsupported inspection expressions do not replace solver checking:
`metadata_coherent` is not a solver verdict, verification still checks both
directions of contract subsumption, and equal query IDs do not make
declarations or proofs interchangeable.

### Type contracts

`canonical.type_contracts` makes type-induced implicit obligations visible instead of leaving them implicit in the signature:

- refined parameter types are assumptions on those parameters, and refined return types are postconditions on `result`;
- for a struct-typed parameter, refined types on fields, field `where` constraints, and cross-field `invariant` clauses are assumptions on that parameter;
- for a struct-typed result, cross-field `invariant` clauses are implicit postconditions. Field-level constraints and refined field types are still shown as type-contract data because they constrain struct construction and use, but this report does not collapse all of them into a single claimed result postcondition.

Each entry records the type name, parameter/result roles, refined-type chain, struct field constraints, refined field-type chains, and struct invariants. `resolution_status` is `resolved` for a normal chain; `cyclic_refinement` is reported explicitly when the chain is cyclic. The first slice covers parameter/result interface types; struct literals constructed only inside the body are implementation proof obligations rather than interface contract entries.

### Semantic mode and logic fragments

`canonical.semantic_mode` is currently one of:

- `int` — default unbounded integer encoding
- `bitvec` — bit-vector encoding selected by bitwise use, `semantics: bitvec`, or a transitive callee requiring that encoding
- `unsupported` — the declared `semantics:` value is not recognized

`canonical.logic_fragment_tags` reuses the verifier's fragment classifier. `canonical.decidable_fragment_status` is either `inside_z3_stable_fragment` or `outside_z3_stable_fragment`. This is classification evidence only; it is not a solver outcome.

## Canonical contract hash

`canonical_contract_hash` is SHA-256 over the versioned JSON representation of the canonical contract object, including the atom binding, elaborated signature, parameter contracts, clauses, quantifiers, verification views, type contracts, effects/resources, assurance bounds, trust metadata, semantic mode, and fragment classification. `canonical-contract-json-v1` means compact UTF-8 JSON with object keys in lexicographic order and array order preserved, so a consumer can recompute the digest from the `canonical` object in the JSON report. It is intended as a deterministic correspondence key for reviews, evidence linking, and future proof-certificate binding.

It is **not** a semantic-equivalence hash. Two texts that are logically equivalent but elaborated differently can hash differently, and formatting-preserving differences in the represented canonical object can also affect the hash in this first slice. The explicit scope value is therefore:

```text
elaborated_representation_not_semantic_equivalence
```

A semantic canonicalization layer can tighten this in a later iteration without changing the meaning of solver verdicts.

## Surface binding and core-semantics admission

`surface_contract_hash` hashes only the atom's `surface` object with the same
canonical JSON routine as `canonical_contract_hash`: compact UTF-8 JSON with
lexicographically ordered object keys and preserved array order. The
`surface_contract_hash_algorithm` names that routine. The `core_semantics`
object reports the versioned, fail-closed classifier admission and its sorted
definedness obligations; its meaning and boundary are specified in
[CORE_SOURCE_SEMANTICS.md](CORE_SOURCE_SEMANTICS.md).

The `surface` object retains clause labels and assume/check modes in declaration
order. Its `forall_constraints` array also binds top-level quantifier kind,
variable, range, and condition, which parsing extracts from the requires text.

These are representation bindings and scope annotations, not proof claims.
Neither a matching surface hash nor matching core-semantics admission
establishes semantic equivalence, runtime preservation, or proof acceptance.
In particular, the hashes can show that the human-readable surface is
unchanged while the elaborated canonical representation differs.

`--baseline` compares the current report against a prior JSON report with the
same `mumei.canonical-contract-report/v1` schema:

```bash
mumei inspect-contract input.mm --format json --baseline prior-report.json
```

When supplied, JSON output adds `baseline_comparison` with the baseline path,
sorted per-atom drift entries, and `drift_count`; text output prints the same
drift kinds. A nonzero drift count exits with the existing check-failed code
`1`. An unreadable, malformed, or wrong-schema baseline exits with input-error
code `4`. A prior report from before these bindings existed is reported as
`baseline_missing_binding` and fails closed.
For a legacy core-semantics baseline without `definedness_obligations`, the
admission comparison uses only the baseline's existing `in_subset` and
`exclusions` fields; the missing new field alone does not create admission
drift.

Drift kinds are:

| Kind | Meaning |
|---|---|
| `elaboration_drift` | The surface hash is unchanged while the canonical contract hash differs |
| `surface_changed` | The surface contract hash differs |
| `core_semantics_version_changed` | The core-semantics classifier version differs |
| `core_semantics_admission_changed` | `in_subset` or `exclusions` differs, or `definedness_obligations` differs when the baseline contains that field |
| `higher_order_transfer_changed` | A callback contract transfer array differs |
| `atom_added` / `atom_removed` | An atom name appears only in the current or baseline report |
| `baseline_missing_binding` | A baseline atom lacks `surface_contract_hash` or `core_semantics` |

## Warnings

Current warning codes are:

| Code | Meaning |
|---|---|
| `empty_effective_contract` | Requires and ensures are effectively `true`, with no cover, quantifier, effect, resource, invariant, type, or termination obligation |
| `trivially_true_requires` | The requires clause itself is trivially true |
| `trivially_true_ensures` | The ensures clause itself is trivially true |
| `trivially_true_clause` | A canonical conjunct is literally `true` |
| `trivially_false_clause` | A canonical conjunct is literally `false` |
| `unlowerable_clause` | A clause did not lower to a checked HIR expression |
| `unlowerable_quantifier` | A quantifier condition did not lower to a checked HIR expression |
| `quantifier_binder_shadows_parameter` | A quantifier binder has the same name as an atom parameter and should be reviewed for capture/shadowing mistakes |
| `cyclic_refined_type_contract` | A refined type used by the atom has a cyclic declaration chain; only the direct declaration is shown |
| `outside_decidable_fragment` | The atom is outside the Z3-stable fragment under the existing classifier |
| `unsupported_semantics_value` | The atom declares an unknown `semantics:` encoding |

Warnings are review signals. They do not change verification results and do not prove unsoundness by themselves.

## Boundary

The report boundary is intentionally explicit:

```text
read-only elaborated contract inspection; no solver verdict, proof acceptance, termination proof, progress claim, semantic equivalence, or certificate validation
```

In particular:

- a `lowered` clause is not a proof;
- `inside_z3_stable_fragment` is not a verification result;
- `decreases` is displayed as contract data, not as a termination proof;
- cover clauses are displayed, not checked for reachability;
- the report does not establish source-to-HIR semantic equivalence;
- the report does not inspect runtime behavior, machine code, IO traces, panic behavior, resource exhaustion, or progress;
- `resources` are the atom's declared resource names in this first slice — resource state, priority/mode, and invariant definitions are not yet expanded into the per-atom canonical object;
- effect entries are the atom's declared effect uses and pre/post states — effect state-machine transition definitions are not yet copied into each atom record;
- extern/FFI declarations are outside the per-atom records in this first slice even when they carry `requires`/`ensures` assumptions.

Those are separate assurance layers and must remain separate in downstream evidence.

## Example

```bash
mumei inspect-contract examples/order_state_machine.mm --format json
mumei inspect-contract examples/order_state_machine.mm --format json --baseline prior-report.json
```

A consumer should first check `schema`, then read `boundary`, then inspect each atom's `canonical.verification_views`, `semantic_mode`, `decidable_fragment_status`, and `warnings`. The text format is intended for humans; the JSON format is the stable machine-readable surface.
