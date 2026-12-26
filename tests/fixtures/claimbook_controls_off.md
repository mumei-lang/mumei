# Claim Book

Input: `main.mm`

## Assurance upper summary

source-contract targets: 0 checked, 0 assumed, 3 unchecked, 0 unsupported, 0 inconsistent; non-source layers and assurance properties are projected separately and do not upgrade these source-contract counts

> human-oriented upper projection of existing Claim Book evidence only; it does not replace detailed evidence, establish transformation correctness, termination, progress, runtime correctness, or semantic equivalence. Detailed JSON evidence remains authoritative.

| Assurance state | Count |
|---|---:|
| checked | 0 |
| assumed | 0 |
| unchecked | 3 |
| unsupported | 0 |
| inconsistent | 0 |

| Layer | Status | Detail |
|---|---|---|
| executable | unsupported | no transformation-edge evidence is linked into this Claim Book artifact |
| hir | unsupported | no transformation-edge evidence is linked into this Claim Book artifact |
| llvm_ir | unsupported | no transformation-edge evidence is linked into this Claim Book artifact |
| object | unsupported | no transformation-edge evidence is linked into this Claim Book artifact |
| runtime_observation | unsupported | no runtime observation evidence is attached to this Claim Book artifact |
| source | unchecked | source-contract claim states: checked=0, assumed=0, unchecked=3, unsupported=0, inconsistent=0 |

| Property | Status | Detail |
|---|---|---|
| termination | unsupported | inputs: none; unavailable atoms=3; unusable atoms=0; scoped projection, not independent validation; scope=certificate model, not runtime liveness |
| progress | unsupported | inputs: none; unavailable atoms=3; unusable atoms=0; scoped projection, not independent validation; covers: none; witness scope=solver model, not runtime/total correctness |
| resource_failure | unsupported | inputs: none; unavailable atoms=3; unusable atoms=0; scoped projection, not independent validation; outside_model=unrepresented runtime behavior |
| vacuity | unsupported | inputs: none; unavailable atoms=3; unusable atoms=0; scoped projection, not independent validation; non-vacuity scope=tested mutation operators |
| panic_abort | unsupported | inputs: none; unavailable atoms=3; unusable atoms=0; scoped projection, not independent validation; outside_model=unrepresented runtime behavior |

Trust boundaries: 1 (trusted_base_projection). projected from trusted atoms, assumed clauses, and kernel axioms; extern/FFI and skip boundaries require --trust-inventory for complete counting

Freshness: uncertified. freshness is evidence currency, not correctness; fresh=0, drifted=0, uncertified=3

Dependency freshness: not_applicable. dependency freshness is separate from source freshness; unchecked means the certificate cannot establish current dependency contracts: fresh=0, stale=0, unchecked=0, unavailable=0, not_applicable=3

Toolchain: mumei `unknown`, Z3 `unknown`; translator versions ``; bridge lemma hashes ``.

Consumer recheck: unavailable via `mumei verify-cert <certificate> <input> --strict` for input `main.mm` and certificate `main.proof.json`. no certificate is present for consumer recheck; this summary is not acceptance evidence

## Assurance Matrix

Schema: `mumei.assurance-matrix/v1`

deductively_established=0, bounded=0, heuristic=0, observational=0, assumed=2, identity_only=0, inconsistent=0, unknown=0, unsupported=0, stale=0, unchecked=11

| Subject | Claim | State | Scope |
|---|---|---|---|
| failing_value | source_to_solver_or_kernel_obligation | `unchecked` | no matching current certificate |
| failing_value | trust_boundary | `unchecked` | no trust inventory supplied |
| failing_value | runtime_observation | `unchecked` | no runtime samples linked |
| trusted_value | source_to_solver_or_kernel_obligation | `assumed` | trusted declaration; body correctness is not checked |
| trusted_value | trust_boundary | `assumed` | see assumed clauses, limiting premises, trusted base and inventory in the Claim Book |
| trusted_value | runtime_observation | `unchecked` | no runtime samples linked |
| verified_value | source_to_solver_or_kernel_obligation | `unchecked` | no matching current certificate |
| verified_value | trust_boundary | `unchecked` | no trust inventory supplied |
| verified_value | runtime_observation | `unchecked` | no runtime samples linked |
| module | solver_or_source_to_generated_ir | `unchecked` | no linked correspondence at this stage |
| module | generated_ir_to_object | `unchecked` | no linked correspondence at this stage |
| module | object_to_native_executable | `unchecked` | no linked correspondence at this stage |
| module | native_executable_to_runtime_observation | `unchecked` | runtime observations do not establish artifact correspondence |

See the JSON matrix for semantic profiles and correspondence bounds.

## Summary

| Effective grade | Count |
|---|---:|
| open (G0) | 3 |
| vouched (G1) | 0 |
| observed (G2) | 0 |
| range-sealed (G3) | 0 |
| machine-sealed (G4) | 0 |
| dual-sealed (G5) | 0 |

| Freshness | Count |
|---|---:|
| fresh | 0 |
| drifted | 0 |
| uncertified | 3 |

## Drifted or uncertified

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| `failing_value` | open (G0) | uncertified | none | no current certificate entry exists | - |
| `trusted_value` | open (G0) | uncertified | none | no current certificate entry exists | - |
| `verified_value` | open (G0) | uncertified | none | no current certificate entry exists | - |

## dual-sealed (G5)

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| — | — | — | — | — | — |

## machine-sealed (G4)

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| — | — | — | — | — | — |

## range-sealed (G3)

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| — | — | — | — | — | — |

## observed (G2)

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| — | — | — | — | — | — |

## vouched (G1)

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| — | — | — | — | — | — |

## open (G0)

| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises |
|---|---|---|---|---|---|
| `failing_value` | open (G0) | uncertified | none | no current certificate entry exists | - |
| `trusted_value` | open (G0) | uncertified | none | no current certificate entry exists | - |
| `verified_value` | open (G0) | uncertified | none | no current certificate entry exists | - |

## Trusted base

- Solver version: —
- Mumei version: —
- Translator versions: —
- Bridge lemma hashes: —
- Kernel axioms: —
- Trusted atoms: trusted_value
- Assumed clauses:
  - —
