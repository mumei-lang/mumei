# Source→HIR correspondence profile v1

`mumei inspect-source-hir` is a read-only deterministic checker for a bounded
source→HIR representation-correspondence profile. It answers a narrow question:
**inside the declared pure scalar fragment, did the lowered HIR preserve the
source atom's signature, contract clauses, refined-type evidence, body shape,
binders, and variable names?**

It does not run Z3, change solver queries, write proof evidence, verify MIR or
LLVM, or establish semantic equivalence. Its report schema is
`mumei.source-hir-correspondence/v1`, represented by
[`schema/source-hir-correspondence.schema.json`](../schema/source-hir-correspondence.schema.json).

```bash
mumei inspect-source-hir input.mm
mumei inspect-source-hir input.mm --format json
```

Directory input is not supported in this first slice; invoke it once per `.mm`
file. Atoms declared in the input file are checked; imported atoms and type
declarations are used as resolution environment but are not themselves listed.
A type name is used only under the spelling the compiler resolver actually
resolves; an unresolved qualified spelling remains `unchecked` rather than
being guessed. Impl-block methods are reported under their canonical qualified
names (for example `Marker::twice`), and their atom content hashes bind that
qualified lowering identity rather than the unqualified method name. Atom
enumeration uses the source-file item list before
monomorphization can drop unused generic definitions; those generics therefore
remain visible as `unsupported` instead of disappearing from the report.

## Bounded profile

The first profile is `mumei.source-hir-pure-scalar/v1`. Its input domain is
individual atoms with:

- explicit scalar `i64`/`bool` parameter and return types, or refined types
  whose resolved chain ends in `i64`/`bool`;
- plain `requires`, `ensures`, and `cover` clauses, plus refinement predicates,
  composed only of numeric literals, variables, and supported
  arithmetic/comparison/boolean binary operators;
- bodies composed only of numeric literals, variables, supported
  arithmetic/comparison/boolean binary operators, `let` bindings, nested
  blocks, and `if` expressions.

The initial excluded behavior includes, among other cases:

- generics and `where` bounds;
- async/effect/resource/effect-state behavior;
- consumed or borrowed parameters and higher-order function contracts;
- quantifiers, invariants, decreases clauses, and trusted/unverified atoms;
- assignments, loops, arrays, structs, enums, matches, and atom calls;
- scalar numeric widths other than `i64` (for example `u64` or `i32`);
- floats, strings, bitwise/power operators, and other non-scalar or
  unsupported operators;
- implicit parameter or return types;
- expression blocks (statement blocks nested in the body remain in scope);
- explicit clause `assume`/`check` modes;
- semantics/spec-metadata overrides (`source_file` bookkeeping is not an
  override).

Outside-profile atoms are `unsupported`, not `checked`. The checker does not
inspect their body/contract correspondence in v1 because doing so could look
like partial support. This is deliberately fail-closed.

`unchecked` is distinct from `unsupported`: an atom can use the pure syntax
but still lack evidence needed by the checker, for example when a refined type
declaration is unavailable in the resolved module environment. Such an atom is
never upgraded to `checked`.

## Evidence inputs

The v1 checker uses the existing canonical elaborated contract implementation as
its contract-evidence anchor and calls the existing HIR lowering entry point; it
does not duplicate contract or lowering semantics. Semantic-contract sidecars
remain producer-disclosed input candidates, but v1 does not trust them as checker
input because their projection vocabulary already classifies disclosure without
independent validation as non-positive evidence. The consumer recheck therefore
reruns the deterministic comparison from source instead of accepting a sidecar
verdict.

## What is compared

For in-profile atoms the checker performs five deterministic comparisons:

1. `identity_binding` — the source atom content hash in canonical-contract
   evidence matches the HIR metadata for the same atom;
2. `signature` — parameter count/names/types, ownership/reference shape,
   return type, and async flag correspond;
3. `refinement_domain` — refined-type chains in canonical-contract evidence
   remain resolved and preserve names, base types, operands, predicates, and
   unit fields for the scalar profile;
4. `contract_clauses` — requires/ensures/cover order, surface text, labels,
   modes, and lowered expression shape correspond;
5. `body` — `let` binders, inferred scalar `let` types using the compiler's existing
   HIR type-inference helper, block/tail-expression structure, if branches,
   operators, literals, and variable occurrences correspond.

The negative regression classes are binder capture, contract drop, type or
refinement erasure, and name-resolution drift. Binder capture detection is
representation-level: HIR does not carry binding-scope identifiers, so the
checker detects binder renames/collisions and variable-name drift but does not
prove alpha-equivalence or capture-avoiding substitution semantics. The checker
is intentionally a comparison/diff inspection layer; it does not duplicate the
verifier or solver semantics. Parsing, closed-parse normalization, clause
splitting, and module resolution are shared upstream inputs to the comparison:
this edge does not independently prove those upstream elaboration steps correct,
and consumers must not read it as parser or canonical-elaboration validation.

## Hashes and fingerprints are not semantic-equivalence hashes

Each atom record binds three different identities:

- `atom_content_hash` — the existing source-atom content identity used by
  proof/certification surfaces;
- `canonical_contract_hash` — the canonical elaborated contract representation
  hash introduced by `inspect-contract`;
- `hir_fingerprint` — a compiler-local fingerprint of the lowered HIR
  signature, contract, and body representation.

Each hash is not a semantic-equivalence hash. The canonical contract hash has scope
`elaborated_representation_not_semantic_equivalence`. The HIR fingerprint has
scope `compiler_local_hir_representation_not_semantic_equivalence`. Neither is
a semantic-equivalence hash:

- equal hashes do not prove behavioral equivalence;
- different hashes do not prove behavioral difference;
- the HIR fingerprint is valid only as representation identity for the same
  compiler version and representation format;
- hash equality never upgrades an edge to `checked` by itself.

A `checked` result comes from the deterministic structural comparisons above,
inside the bounded profile, not from hash equality.

## Transformation-edge projection

Every atom record embeds one `mumei.transformation-edge/v1` projection for the
`source_atom -> hir` edge. The projection uses:

- `relation_kind: identity` because v1 evidence is structural representation correspondence, not a behavioral refinement proof;
- `projection.surface: source_hir_correspondence`;
- `edge_id`: the atom name plus source atom content hash, so same-named atoms do
  not share an edge identifier;
- `from.sha256`: the source atom content hash;
- `to.sha256`: the compiler-local HIR fingerprint;
- the same bounded profile, input domain, exclusions, backend compiler version,
  and consumer-recheck procedure as the report.

The edge status is derived without upgrading evidence:

| Checker result | Edge status | Meaning |
|---|---|---|
| all bounded comparisons pass | `checked` | positive scoped representation-correspondence evidence |
| required input evidence unavailable | `unchecked` | syntax may fit the profile, but evidence is incomplete |
| outside the bounded profile | `unsupported` | fail-closed exclusion, never a partial success |
| a comparison fails | `inconsistent` | source and HIR representations conflict |

The edge remains transformation metadata only. It does not prove semantic
equivalence, validate machine code, authenticate a producer, promote a proof
certificate, or compose into a whole-chain correctness claim.

## Consumer-side recheck

A consumer can recheck the producer claim without trusting a producer verdict:

```bash
mumei inspect-source-hir input.mm --format json
```

Use the same compiler version recorded in each embedded edge's
`backend.compiler_version` and the same source content, then compare the report
schema, per-atom statuses, atom content hashes, canonical contract hashes, HIR
fingerprints, and transformation-edge statuses. Because the HIR fingerprint is
compiler-local, cross-version fingerprint comparison is not a
semantic-equivalence check. This recheck reproduces the deterministic evidence
and detects producer-side tampering or nondeterminism, but it uses the same
compiler implementation; correlated compiler bugs are outside its assurance.

Process exit codes mirror the fail-closed result classes:

- `0`: at least one atom was reported and every reported atom is `checked`;
- `1`: at least one atom is `inconsistent`;
- `3`: no atom is inconsistent, but at least one is `unchecked` or
  `unsupported`, or the file contains no atoms to inspect;
- `2`: CLI usage error;
- `4`: input/loading error;
- `5`: internal serialization error.

The exit code is only a process-level summary. Consumers must still inspect
per-atom statuses, exclusions, and the boundary before using the report.

## Non-goals

This slice intentionally does not implement:

- a universal IR;
- source→HIR support for every Mumei language fragment;
- HIR optimization correctness;
- MIR, LLVM, object-code, linked-executable, ABI, runtime, or OS verification;
- solver-query or verification-verdict changes;
- treatment of compiler-local fingerprints or canonical hashes as semantic
  equivalence.

Widening the fragment requires a new schema/profile version or an explicit
additive profile revision with its own exclusions and regression tests.
