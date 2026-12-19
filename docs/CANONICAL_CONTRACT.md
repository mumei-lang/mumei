# Canonical elaborated contract inspection

`mumei inspect-contract` is a read-only inspection surface for the contract a `.mm` atom means after parsing, import/prelude resolution, monomorphization, clause splitting, quantifier extraction, clause-mode classification, and HIR lowering.

It answers a narrower question than verification: **what contract did the toolchain elaborate?** It does not answer whether that contract is proven.

```bash
mumei inspect-contract input.mm
mumei inspect-contract input.mm --format json
```

The command does not run Z3, write proof certificates, update the proof cache, or validate a certificate. Directory input is not supported in this first slice; invoke it once per `.mm` file.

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

Each atom record contains:

| Field | Meaning |
|---|---|
| `name` | Atom name; impl methods use qualified names such as `Counter::get` |
| `surface` | Source-level requires/ensures/cover/decreases/effect declarations |
| `canonical` | Elaborated signature, clauses, quantifiers, verification views, semantic mode, logic-fragment classification, effects, resources, consumption/loop bounds, trust level, and trust boundaries |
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

### Semantic mode and logic fragments

`canonical.semantic_mode` is currently one of:

- `int` — default unbounded integer encoding
- `bitvec` — bit-vector encoding selected by bitwise use or `semantics: bitvec`
- `unsupported` — the declared `semantics:` value is not recognized

`canonical.logic_fragment_tags` reuses the verifier's fragment classifier. `canonical.decidable_fragment_status` is either `inside_z3_stable_fragment` or `outside_z3_stable_fragment`. This is classification evidence only; it is not a solver outcome.

## Canonical contract hash

`canonical_contract_hash` is SHA-256 over the versioned JSON representation of the canonical contract object, including the atom binding, elaborated signature, parameter contracts, clauses, quantifiers, verification views, effects/resources, assurance bounds, trust metadata, semantic mode, and fragment classification. It is intended as a deterministic correspondence key for reviews, evidence linking, and future proof-certificate binding.

It is **not** a semantic-equivalence hash. Two texts that are logically equivalent but elaborated differently can hash differently, and formatting-preserving differences in the represented canonical object can also affect the hash in this first slice. The explicit scope value is therefore:

```text
elaborated_representation_not_semantic_equivalence
```

A semantic canonicalization layer can tighten this in a later iteration without changing the meaning of solver verdicts.

## Warnings

Current warning codes are:

| Code | Meaning |
|---|---|
| `empty_effective_contract` | Requires and ensures are effectively `true`, with no cover, quantifier, effect, resource, invariant, or termination obligation |
| `trivially_true_requires` | The requires clause itself is trivially true |
| `trivially_true_ensures` | The ensures clause itself is trivially true |
| `trivially_true_clause` | A canonical conjunct is literally `true` |
| `trivially_false_clause` | A canonical conjunct is literally `false` |
| `unlowerable_clause` | A clause did not lower to a checked HIR expression |
| `unlowerable_quantifier` | A quantifier condition did not lower to a checked HIR expression |
| `quantifier_binder_shadows_parameter` | A quantifier binder has the same name as an atom parameter and should be reviewed for capture/shadowing mistakes |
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
- the report does not inspect runtime behavior, machine code, IO traces, panic behavior, resource exhaustion, or progress.

Those are separate assurance layers and must remain separate in downstream evidence.

## Example

```bash
mumei inspect-contract examples/order_state_machine.mm --format json
```

A consumer should first check `schema`, then read `boundary`, then inspect each atom's `canonical.verification_views`, `semantic_mode`, `decidable_fragment_status`, and `warnings`. The text format is intended for humans; the JSON format is the stable machine-readable surface.
