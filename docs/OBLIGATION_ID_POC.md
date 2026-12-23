# Obligation IDs: read-only trial

`mumei inspect-contract input.mm --format json` can include an
`obligation_id_poc` object with schema `mumei.obligation-id-poc/v1`. It
projects a small subset of declaration-level caller precondition predicates
from the canonical contract inspection introduced in
[#2015](https://github.com/mumei-lang/mumei/issues/2015). The **canonical
contract hash** describes the entire elaborated contract; it is not the
obligation **query ID**. Only the JSON inspection command computes the trial
IDs. It uses each canonical clause and its already lowered expression, not
a new parse of the displayed text. For paths that still reinterpret strings
in the verifier, see the
[inventory PR #2085](https://github.com/mumei-lang/mumei/pull/2085); this
trial does not depend on that PR.

## Identity rules

| Identity | Input tuple and source |
| --- | --- |
| `path_id` | `[atom, "requires", "contract_root", ordinal]`. The atom is the canonical declaration name in the report (qualified for methods). The ordinal is zero-based among all canonical `requires` clauses, even those this trial skips. Compare paths within the same logical input module; physical filenames and line numbers are not identity. |
| `query_id` | `["int", "i64", parameter_position, comparison, literal]`. The zero-based position comes from the canonical signature, the operator from the lowered clause, and the integer is a signed decimal string to avoid JSON number precision loss. `comparison` is one of `eq`, `ne`, `lt`, `le`, `gt`, or `ge`. |

Each ID is the lowercase SHA-256 hex digest of the compact UTF-8 JSON array
`[schema, domain, tuple]`, with domain `"path"` or `"query"` and non-ASCII
text encoded directly as UTF-8. A report with status `"ok"` includes an
`obligations` array with both tuples and both IDs. No eligible rows means
the object is absent. A repeated path ID, or a query ID shared by different
tuples, rejects the **entire** object: status `"collision"`, offending
`field` (`"path_id"` or `"query_id"`), and no rows. A repeated query
tuple at different paths is valid.

The supported shape is a plain `requires` conjunct in integer mode with
a uniquely bound, explicit by-value `i64` parameter on the left and a
lowered integer literal on the right. Ownership is outside this predicate
fragment: neither `consume x: i64` nor `consume x;` changes its IDs. An
atom rename changes the path but not an otherwise unchanged query. A
parameter rename preserves both IDs.
A changed bound at the same declaration site changes the query but not
the path. An equal query is a candidate for comparison, **not** proof of
a rename (independent atoms can have the same query). Insertion or
reordering of same-kind clauses can move their ordinals.

## Boundary and next steps

`contract_root` is the only emitted path. Its tuple identifies the
declaration's conjunct, not any particular assertion, branch, or
application of the contract. For concrete verifier obligations, use the
same declaration and clause-slot rules with a versioned sequence of path
steps, ordered from the outermost site inward:

| Step | Identity | Producer |
| --- | --- | --- |
| Branch | Structural site plus arm (for example `then`, `else`, or the zero-based match arm). | The verifier's branch traversal. |
| Loop | Structural site plus verification phase (for example entry, preservation, or exit). | The verifier when it emits the loop obligation. |
| Call | Caller-local structural site plus resolved qualified callee (including specialization, if any) and the applied clause kind/slot. | The verifier after call resolution, when it applies the clause. |

A structural site is a sequence of zero-based child positions from the
containing lowered body root. These are recipe sites, not concrete
iteration counts or source coordinates. A path must not be recovered
from line offsets or the text of a rewritten predicate. The PoC neither
emits these steps nor derives identities from proof status.

Other clause modes/kinds, nonmatching expressions, non-integer encodings,
and implicit type obligations are not included. The query is the
normalized **predicate fragment**, not the solver's full query: it does
not capture assumptions, path conditions, trait instantiations, solver
configuration, or dependency closure. It does not decide arbitrary
logical equivalence. **Even for an equal query ID, reuse requires all
existing dependency and freshness checks.** No verdict, cache key, proof
acceptance rule, or certificate is changed.

| Deferred choice | Why defer | Trade-off and when to revisit |
| --- | --- | --- |
| Stable identities across clause insertion or movement | The canonical conjunct order is already available without a new annotation. | Ordinals can shift; revisit when stable clause labels or syntax-node IDs have a defined uniqueness and migration policy. |
| Full query and concrete execution paths | The canonical report does not observe solver assumptions or instantiated calls. | A fragment cannot identify equivalent solver queries; revisit once verifier-produced records expose typed predicates, assumptions, and the resolved call/branch sites and tests can distinguish them. |

The fixture exercises atom and parameter spelling, parentheses,
changed bounds, parameter-slot changes, skipped clauses and encodings,
and shared query tuples. Collision handling is exercised with a duplicate
path and injected conflicting digests, not a search for digest collisions.
