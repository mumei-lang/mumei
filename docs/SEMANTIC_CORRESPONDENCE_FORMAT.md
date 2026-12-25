# Semantic correspondence export format v1

`mumei evidence export-smt-correspondence` writes a producer bundle for the
narrow `mumei.pure-i64-comparison-bitvector/v1` fragment. The bundle is an
input to independent validation; it is not a validation report, solver result,
Evidence record, proof certificate or proof authority.

## Bundle members

The output directory contains exactly:

- `correspondence-manifest.json`
- `source.mm`
- `semantic-contract.json`
- `solver-input.smt2`

`source.mm` is the exact input byte string. The manifest binds exact member
bytes with lowercase hexadecimal SHA-256 digests and byte sizes. Member limits
are 65,536 bytes for the manifest, source and solver input, and 1,048,576
bytes for the semantic contract. The exporter also rejects sources over 512
lexer tokens (including EOF), lexical nesting deeper than 48, prefix-operator
runs deeper than 48, expansion depth over 48 or more than 4,096 emitted AST
nodes. Consumers must reject missing, extra, oversized, symlinked or
non-regular members before interpreting them. On Unix the exporter writes
members with mode `0600` before umask, hence no group or other permissions.
Export-path checks are not a protection against a concurrent local writer
replacing path components during the write; export only to a directory
controlled by the producer.

## Canonical JSON and identity digests

`json-utf8-compact-sorted-object-keys/v1` means:

1. encode JSON as UTF-8 with no insignificant whitespace;
2. sort object keys lexicographically at every object depth;
3. preserve array order;
4. use ordinary minimal JSON string escaping required by the JSON grammar;
   non-ASCII Unicode scalar characters are emitted directly as UTF-8 rather
   than as `\uXXXX` escape aliases, and `/` is not escaped;
5. hash the resulting bytes with SHA-256 and encode the digest as 64 lowercase
   hexadecimal characters.

The admitted fragment's parameter names and clause text cannot contain JSON
quotes, backslashes or control characters, so escaping does not change their
identity bytes; the fixed rule still matters for independent implementations
of the canonicalization function.

Consumers must reject duplicate object keys at any depth in bundle JSON
rather than applying last-value-wins parsing.

This canonical JSON rule applies to the identity objects hashed below. Bundle
JSON members are exact bytes bound by their member digests; their object key
order is producer serialization detail, not part of semantic validation. The
v1 exporter writes each bundle JSON object as compact JSON followed by one LF
byte.

`mumei.pure-i64-specification-identity-json-sha256/v1` is the SHA-256 digest
of the canonical JSON encoding of this object:

```json
{
  "ensures": "<canonical clause text>",
  "params": [{"name": "<parameter name>", "type": "i64"}],
  "profile": "mumei.pure-i64-comparison/v1",
  "requires": "true",
  "return_type": "i64"
}
```

`params` is in atom parameter order and may be empty. The legacy profile value
is part of the existing specification identity; it is not the external route
profile. The external route profile remains
`mumei.pure-i64-comparison-bitvector/v1` in the contract root.

Clause text is the checked parser's canonical token rendering, not raw source
bytes and not an HIR/MIR/LLVM representation. It preserves the source-level
tokens and expression structure while insignificant whitespace and comments
are absent. For the ASCII token subset admitted by this fragment, ordinary
clause rendering concatenates the canonical token spellings with at most one
ASCII space: no space is emitted before `(`, `[`, `)`, `]`, `}`, `,`, `;`,
`:` or `.`, and no space is emitted after `(`, `[` or `.`; otherwise adjacent
tokens are separated by one space. A braced implementation body has its own
canonical delimiter spacing: it starts with `{`, every nested `{` is preceded
by one space, every closing `}` is preceded by one space, and ordinary tokens
inside use the same smart-spacing rule. The exact source bytes remain bound
by `source_sha256` and the `source.mm` member digest.

`mumei.body-expression-utf8-sha256/v1` is the SHA-256 digest of the parser's
canonical body-expression text encoded as UTF-8. For a braced body the outer
braces are included. This is an implementation identity only; it is not proof
of equivalence and is independent from the specification digest.

## Source fragment admission

The v1 source fragment is deliberately smaller than the `.mm` grammar.
Lexing first skips Unicode whitespace and `//` line comments (through, but not
including, the next LF byte; there are no block comments in v1). The admitted
token stream then satisfies:

- exactly one `atom` item and no other module item; the atom name is one
  identifier, not a keyword. Here an identifier starts with a Unicode
  alphabetic character or `_` and continues with zero or more Unicode
  alphanumeric characters or `_`;
- exactly one explicit nonempty `requires`, `ensures` and `body` clause;
  `requires` and `ensures` may appear in either order, while `body` is final.
  Every clause, including `body`, has exactly one terminating `;` and no
  tokens follow the body terminator;
- the canonical requires text is exactly `true`;
- an explicit `i64` return type and zero to sixteen parameters in source order;
- every parameter is explicitly `i64`, has a unique identifier as its
  name, and is not named `result` or a keyword. Parameters are
  comma-separated, and one trailing comma before `)` is admitted;
- the implementation body is one pure integer expression, braced or unbraced:
  integer literals, parameters, parentheses and integer
  `if c { t } else { e }` expressions only. Branch conditions use the Boolean
  forms below. Comparison operands in implementation branch conditions use the
  implementation-body integer-expression grammar, so a nested integer `if` is
  admitted there. Local bindings, calls, loops, arrays, strings, floats,
  arithmetic, conversion, mutation and every effect/ownership/quantifier
  surface are outside v1;
- `ensures` uses Boolean literals, integer comparisons, `&&`, `||`, `=>`,
  logical `!` and parentheses only. Comparison operands before `result`
  substitution are integer literals, parameters, parenthesized forms or
  `result`; a direct integer `if` in `ensures` is outside v1 even though an
  `if` substituted from the implementation body is canonicalized;
- integer literals are decimal ASCII digits in the non-negative `i64` range;
  leading zeroes are accepted by the lexer but canonical token rendering is
  the decimal value without leading zeroes. A unary-minus character immediately
  before an integer literal, with no whitespace or comment between them, is
  folded into the literal in the parsed expression AST. Canonical clause and
  body text still render unary minus as a separate `-` token followed by one
  ASCII space; folding applies to the AST used for solver encoding. This means
  the negative `i64` minimum is not representable in v1 because its
  non-negative magnitude is out of lexer range;
- only the token vocabulary needed for those forms is admitted: `atom`,
  `requires`, `ensures`, `body`, `if`, `else`, Boolean literals, integer
  literals, identifiers, comparison operators, `&&`, `||`, `=>`, unary `!`,
  unary-minus integer literals, `->`, `,`, `:`, `;`, parentheses and braces.
  Even an empty `effects: []` clause is outside v1 because its tokens are not
  in this vocabulary.

## Canonical solver input

The solver input is exact UTF-8 text in this order:

```text
(set-logic QF_BV)
(zero or more declarations, in parameter order)
(assert (and true (not ENSURES_AST)))
(check-sat)
```

Each line is terminated by exactly one LF (`\n`) byte. There are no blank
lines, trailing spaces, tabs or CR bytes. Each declaration for
zero-based parameter index `i` is exactly:

```lisp
(declare-fun input_i () (_ BitVec 64))
```

There is exactly one assertion and one final `check-sat`. `push`, `pop`,
`check-sat-assuming`, `define-fun`, solver-specific `set-option`, `get-*`,
`exit`, string literals and quoted symbols are outside the canonical input.
User-controlled atom and parameter names are not solver symbols.

Before applying the encoding table, the checked parser's existing comparison-chain
surface normalization is part of the v1 input language for `requires` and
`ensures`: a chain such as `a < b <= c` denotes the conjunction of adjacent
comparisons `(a < b) && (b <= c)`, with source order preserved; the resulting
conjunction AST is left-associated for exact output purposes. Nested
comparison chains inside a comparison operand remain rejected by the checked
parser. Mixed equality/relational chain shapes whose operands become Boolean
are outside v1; the exporter does not reinterpret them as integer chains.
Implementation-body conditions do not receive that normalization in
the checked body parser, so a comparison chain there is outside v1 rather than
being reinterpreted. The table below applies to the resulting binary
comparison and Boolean AST.
Parentheses are grouping only and emit no node. The outer implementation
braces and the block required at each `if` branch are structural; additional
nested block expressions and blocks with zero or multiple statements are
outside the fragment. Within such a structural block, the single expression
may have at most one trailing `;`; that terminator appears in canonical body
text but has no expression-AST node. In an implementation-body condition,
unary logical `!`
is parsed into the same AST as `if a { false } else { true }`, so those two
spellings cannot be distinguished there by the exporter and have the same
encoding. An explicit conditional spelling in `ensures` itself is outside v1;
use logical `!` there.

Comparison operands are integer expressions only. Boolean equality such as
`true == false` is outside v1 even though the underlying parser can represent
it.

Binary operators in the admitted Boolean fragment bind, from loosest to
tightest, as left-associative `=>`, then left-associative `||`, then
left-associative `&&`, then equality (`==`, `!=`), then ordering comparisons
(`<`, `<=`, `>`, `>=`). Unary logical `!` and folded negative literals bind
tighter than every binary operator. Parentheses override this order. Operators
outside this list are not in v1.

The v1 encoding table is exhaustive:

| source-level form | canonical SMT-LIB form |
| --- | --- |
| parameter index `i` | `input_i` |
| signed i64 literal | two's-complement form as `#x` followed by exactly 16 lowercase hexadecimal digits |
| `x == y` | `(= X Y)` |
| `x != y` | `(not (= X Y))` |
| `x < y` / `x <= y` / `x > y` / `x >= y` | `bvslt` / `bvsle` / `bvsgt` / `bvsge` |
| `a && b` / `a || b` / `a => b` / `!a` | binary `(and A B)` / binary `(or A B)` / binary `(=> A B)` / `(not A)` |
| Boolean literal | `true` / `false` |
| integer `if c { t } else { e }` | `(ite C T E)` |
| `result` in `ensures` | recursive substitution of the body expression AST |
| obligation | `(assert (and true (not ENSURES_AST)))` |

Arithmetic, division, remainder, shifts, bitwise operators, conversions,
local bindings, calls, arrays, strings, floats, quantifiers, loops, effects,
ownership, heap access and mutation are not in the fragment. Unary logical
`!` is recognized only through the parser's exact desugaring; general unary
minus is outside except when the parser has folded it into an integer literal.

## P2 arithmetic/bitvector profile

`mumei.pure-i64-arithmetic-bitvector/v1` is an exporter-only extension of the
v1 source fragment. Export first attempts the unchanged
`mumei.pure-i64-comparison-bitvector/v1` profile. It uses P2 only when v1
rejects the source as unsupported; a source admitted by v1 always retains the
v1 manifest, contract and solver-input bytes. No CLI option selects P2.

P2 keeps the same one-atom module shape, `i64` parameters and return type,
source/token/depth/node limits, and `ensures` grammar as v1. `ensures`
comparison operands remain integer literals, parameters or `result`, with no
arithmetic in the clause. `requires` uses the same Boolean contract-position
grammar: `true`/`false`, comparisons over integer literals and parameter
names, `&&`, `||`, `=>`, logical `!`, parentheses and the checked parser's
comparison-chain normalization. It cannot refer to `result` or contain
arithmetic. Only a parsed literal `false` is rejected structurally; semantic
unsatisfiability of `requires` is not detected by correspondence export or
recheck and remains the Core verifier's vacuity check. Its clause is recorded
as a trusted caller precondition.

The implementation-body integer grammar extends v1 with binary `+`, `-`, `*`,
`/` and `%`. Core's parser precedence and associativity are preserved:
`*`, `/` and `%` bind more tightly than `+` and `-`; both levels are
left-associative and bind more tightly than comparisons. Negative integer
literals retain the checked parser's existing folded AST representation.
Inside body `if` conditions, comparison operands may use `+`, `-` and `*`,
but may not use `/` or `%`.

P2 uses the same declarations, bit-vector literals, signed comparisons,
Boolean operators, logical negation and `ite` encoding as v1. Arithmetic
operators encode exactly as follows, preserving operand order:

| source operator | canonical SMT-LIB operator |
| --- | --- |
| `a + b` | `(bvadd A B)` |
| `a - b` | `(bvsub A B)` |
| `a * b` | `(bvmul A B)` |
| `a / b` | `(bvsdiv A B)` |
| `a % b` | `(bvsrem A B)` |

P2 walks the body integer-expression tree once, post-order and left-to-right.
For each `/` or `%`, after walking its left operand `a` and right operand `b`,
it appends this definedness formula using their encoded terms `A` and `B`:

```lisp
(and (not (= B #x0000000000000000))
     (not (and (= A #x8000000000000000)
               (= B #xffffffffffffffff))))
```

This excludes both a zero divisor and the signed `i64::MIN / -1` overflow
case. P2 applies the same conservative `i64::MIN % -1` exclusion to
remainder, although that pair does not overflow for remainder. For an
`if c { t } else { e }`, the walk pushes encoded condition `C` for `t` and
`(not C)` for `e`. An obligation with no active path is emitted as `D`; under
one path it is `(=> G D)`; under multiple paths it is
`(=> (and g1 g2 ...) D)`, with guards ordered outermost first. The list is
appended to the conclusion in traversal order, independently of how many
times `result` occurs in `ensures`.

The P2 solver input has the same `QF_BV` logic, parameter declarations, LF
line endings, single-space formatting and final `(check-sat)` as v1. Its
assertion is:

```lisp
(assert (and REQ (not CONCL)))
```

`REQ` is the encoded `requires` clause. If there are no definedness
obligations, `CONCL` is the encoded `ensures`; otherwise it is
`(and D1 ... Dn ENS)`. `ENS` uses the v1 contract encoding with `result`
recursively replaced by the encoded body.

P2 manifests retain `validation_method`,
`canonicalization: "smtlib2-structural-ast/v1"`,
`integer_model: "wrapping_i64"` and `solver_logic: "QF_BV"`, and set
`source_profile` to `mumei.pure-i64-arithmetic-bitvector/v1`. The exporter
configuration fingerprint uses that profile value. The contract has the same
profile, with numeric semantics
`arithmetic: "wrapping_bitvector_64"`,
`division: "signed_truncating_bitvector_64_definedness_obligation"` and
`comparisons: "signed_bitvector_64"`; shifts, bitwise operations and
conversions remain `not_in_profile`. Its transformation relation is
`requires_and_negated_definedness_and_postcondition_after_result_substitution`.
Its specification identity uses
`mumei.pure-i64-arithmetic-specification-identity-json-sha256/v1` over the
canonical JSON object with the P2 internal profile value
`mumei.pure-i64-arithmetic/v1`, canonical requires and ensures text,
parameter-order binders of type `i64`, and return type `i64`. The obligation
ID and implementation identity retain the v1 formats. In addition to v1
assumptions, the contract records
`requires_clause_is_a_trusted_caller_precondition`.

P2 encodes wrapping 64-bit machine semantics. Core's verifier interprets
integer arithmetic over unbounded `Int`, so the two may legitimately
disagree: for example, `result > x` for the body `x + 1` is not true for every
wrapping `i64` input. That disagreement is expected and must not be “fixed” by
changing verifier decisions. P2 remains pilot-only: export is not validation,
solver execution, proof evidence, Core acceptance or proof authority.

## Boundary

The contract's transformation edge is exactly
`specification → canonical_smt_counterexample_input` with validation fixed to
`not_executed_by_exporter`. Exporter output must not be interpreted as semantic
correspondence, solver success, artifact validity, Evidence acceptance or
proof authority. Those require the independent structural validator and the
separate consumer gates.

## Non-promoting candidate diagnostic

`mumei evidence diagnose-external-proof-candidate <DIR> --source <CURRENT.mm>`
compares a candidate bundle with the obligation Core derives again from the
caller's current source. It runs no solver, validator or proof checker, and it
writes no file.

The candidate directory must contain exactly the four bundle members above.
Missing, extra, oversized, symlinked or non-regular members are rejected before
any diagnostic is printed. A proof artifact is therefore not an accepted
member: its recheck is a separate step that this command does not perform.

The diagnostic checks:

- the closed v1 form of the manifest and contract: strict JSON, exactly the v1
  keys, the fixed v1 values and well-formed variable fields. This is checked
  even when the current source is unsupported;
- the manifest's digests and sizes against the member bytes;
- the source bytes, atom, specification, implementation and obligation
  identities against the current source;
- the whole contract and the exact solver input bytes against Core's own
  export;
- the remaining manifest fields, including the exporter identity. A bundle
  from another Mumei version does not match and must be exported again.

`obligation_identity` alone is not enough. Another body under the same
specification has the same obligation ID, and is reported through
`implementation_identity`.

| Outcome | Exit | Meaning |
| --- | --- | --- |
| `identity_matched` | 0 | Every check matched. The obligation is still open. |
| `not_matched` | 1 | At least one check is `mismatched` or `not_evaluated`. |
| `current_source_unsupported` | 2 | The current source is outside the profile, for example a module with two atoms. `current_obligation` is `null`, which does not mean that nothing is left to prove. |

An input that cannot be read also exits 1, with an empty standard output.

`--json` prints
[`mumei.external-proof-candidate-diagnostic/v1`](../schema/external-proof-candidate-diagnostic.schema.json).
In every outcome it lists the obligations the profile does not cover and the
promotion requirements that are not established. `promotion` is always
`not_eligible`, and the current obligation's `closure` is always
`not_established`. The comparison against Core's own export is not independent
correspondence validation. The result is not Evidence or a proof certificate,
and it does not change a verdict, Claim Book, trust inventory, proof reuse,
Seal Grade or default routing.
