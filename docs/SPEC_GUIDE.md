---
layout: default
title: "Proof-Friendly Specification Guide — Mumei"
description: "Guidance for writing Mumei specifications in Z3-decidable fragments with reliable preconditions, postconditions, and invariants."
keywords: "mumei specification guide, Z3 decidable fragment, formal methods, proof-friendly specifications"
---

# Proof-Friendly Specification Guide

This guide describes the P8-D decidable specification fragment that Mumei expects Z3 to verify reliably. Stay inside these patterns for first-pass verification; use Lean escalation for specifications that intentionally need stronger reasoning.

If verification fails, see the [Diagnostic fix catalog](DIAGNOSTIC_FIX_CATALOG.md)
for verified repairs by structured feedback `outcome_class`.

## Contract patterns

These complete examples can be copied into a `.mm` file. Run
`mumei verify <path> --json` on the linked sources to check the stated
contracts under the default verifier model. Success applies to the modeled
obligations below, not to native execution or production acceptance.

### Bounds: clamp an input to a range

When out-of-range inputs are valid, handle them in the body rather than
excluding them with `requires`. Z3 checks that the result lies in `[0, 100]`,
is unchanged inside that interval (including its endpoints), and is the
nearest endpoint outside it. A range-only postcondition would let a constant
implementation pass.

Source: [`bounds.mm`](../examples/contract_patterns/bounds.mm)

```mumei
atom clamp_percent(x: i64) -> i64
requires: true;
ensures: result >= 0 && result <= 100
    && (x < 0 => result == 0)
    && (0 <= x && x <= 100 => result == x)
    && (x > 100 => result == 100);
body: if x < 0 { 0 } else { if x > 100 { 100 } else { x } };
```

### Arrays: tie the index to the actual array length

Put the bounds in `requires` so callers must establish them before calling
the atom; an empty array has no valid index. Z3 checks the access and that the
result equals the selected element for valid indices. This is not a runtime
check or a fallback value for invalid indices.

Source: [`array.mm`](../examples/contract_patterns/array.mm)

```mumei
atom read_at(values: [i64], i: i64) -> i64
requires: 0 <= i && i < len(values);
ensures: result == values[i];
body: values[i];
```

### Aggregation: specify the accumulator as a prefix fold

Relate the accumulator to the prefix processed so far. The loop invariant
starts with the empty sum, is preserved on each step, and yields the full
prefix sum at exit when `i == n`. Z3 checks that relation, the indexed read,
and the decreasing measure `n - i`. The result for `n == 0` is zero. This
uses the default mathematical integer model; it does not prove that the
total fits in a machine `i64`.

Source: [`aggregation.mm`](../examples/contract_patterns/aggregation.mm)

```mumei
atom sum_prefix(values: [i64], n: i64) -> i64
requires: 0 <= n && n <= len(values);
ensures: result == sum(k, 0, n, values[k]);
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: 0 <= i && i <= n && acc == sum(k, 0, i, values[k])
    decreases: n - i
    {
        acc = acc + values[i];
        i = i + 1;
    };
    acc
};
```

### Effects: cover the effects of callees

Keep pure computation in an atom with `effects: []`. At an effectful call,
the verifier's static effect check requires the caller's declaration to
cover the callee's effects. Prefer the specific effect when possible;
declaring a parent also covers its children, so `Log` covers `AuditLog` here.
Z3 checks the Boolean return contracts separately. This example models
effect declarations and call containment; it does not write or verify a log.

Source: [`effect.mm`](../examples/contract_patterns/effect.mm)

```mumei
effect Log;
effect AuditLog parent: Log;

atom is_nonzero(x: i64) -> bool
effects: [];
requires: true;
ensures: result == (x != 0);
body: x != 0;

atom audit_value(x: i64) -> bool
effects: [AuditLog];
requires: true;
ensures: result == (x != 0);
body: is_nonzero(x);

atom process_value(x: i64) -> bool
effects: [Log];
requires: true;
ensures: result == (x != 0);
body: audit_value(x);
```

## Optional clause labels

`requires` and `ensures` clauses may have an optional quoted label before the
colon. Labels are diagnostic metadata: they do not change verification,
proof hashes, cache keys, or certificates. An ensures label on a conjunction
is shown for whichever top-level conjunct fails.
Labels on extern function contracts are accepted by the parser but are not
currently shown in diagnostics; caller-side precondition failures report the
callee's whole `requires` and do not carry labels.

```mumei
atom safe_div(a: i64, b: i64) -> i64
requires "divisor must be non-zero": b != 0;
ensures "bounded by dividend": result <= a && result >= 0 - a;
body: a / b;
```

## Phase contracts

`mumei_core::verification::phase_contract::PHASE_CONTRACTS` documents executor
order and facts that flow between verification phases. Facts are declared only
where data actually flows; static checks are independent of those facts.
Counterexample fidelity is diagnostic metadata and does not affect verification
results.

## Decidable Fragment

### Linear arithmetic

Use linear `i64` or `Nat` refinements with addition, subtraction, comparisons, and multiplication by constants. Prefer refinements and preconditions that expose direct lower/upper bounds:

- define `Nat`-like types as `v >= 0`
- put input ranges in `requires`, not only in prose
- express postconditions as linear equalities or inequalities over inputs and `result`
- use constant scaling (`3 * x`) instead of symbolic products (`x * y`)

Recommended:

```mumei
type Nat = i64 where v >= 0;

atom clamp_nonnegative(x: i64)
requires: true;
ensures: result >= 0 && result >= x;
body: { if x >= 0 { x } else { 0 } };

atom scaled(x: i64)
requires: x >= 0;
ensures: result == 3 * x && result >= x;
body: 3 * x;
```

Lean escalation candidates:

- multiplication of two symbolic variables, such as `x * y`
- symbolic division, modulo, or exponentiation
- nonlinear loop invariants, such as `result == i * i`
- algebraic equalities that require ring reasoning

#### Bounded low-degree nonlinear arithmetic (nlsat first)

A `nonlinear_arithmetic` atom is tried by Z3's nonlinear real/integer engine (`nlsat` + Groebner) before it becomes a Lean escalation candidate when every one of the following holds. Outside this window the atom keeps the unconditional Lean escalation behaviour described above.

- total degree of every monomial is at most 2 (`x * y`, `x * x`, `x / y`; no cubes)
- at most 3 distinct variables take part in nonlinear terms
- every such variable has a literal lower **and** upper bound in `requires` (`x >= 0 && x <= 1000`)
- a symbolic divisor has a closed bound that excludes zero (`d >= 1 && d <= 64`)
- no `%`, exponentiation, finite-field (`ff_*`) semantics, or nonlinear loop invariants

```mumei
atom bounded_product(a: i64, b: i64) -> i64
requires: a >= 0 && a <= 1000 && b >= 0 && b <= 1000;
ensures: result >= 0 && result <= 1000000;
body: a * b;
```

Z3 `sat` / `unsat` is final; only `unknown` / timeout demotes the atom to Lean, and the proof certificate keeps the nlsat reason in the failing atom's message (the `escalation_reason` stays `nonlinear_arithmetic` / `z3_timeout`).

Spec validation (the `requires`/`ensures` satisfiability and clause-implication checks in Phase 0a) uses the same nlsat-first parameters for atoms inside this window. Every Z3 `unknown`, in spec validation and in the main checks alike, is retried once with a fresh `smt`-tactic solver bounded by `min(--solver-timeout, 5000 ms)` and a 1,000,000 resource limit before it is treated as `unknown`.

#### Writing nonlinear specifications

In the measured corpus ([`NONLINEAR_SOLVER_HARDNESS_ANALYSIS.md`](NONLINEAR_SOLVER_HARDNESS_ANALYSIS.md): 140 files, 35 `nonlinear_arithmetic` atoms), Z3 decided every in-window atom, and the out-of-window atoms that Z3 also proved stayed Lean escalation candidates because the window is a syntactic check. Most of the time, the change that matters is moving an atom into the window, or moving the product out of the atom. Each rule below was checked against `mumei verify --proof-cert`; the result shown is the certificate's `escalation_reason`.

**1. Give every variable in a product a literal lower and upper bound at the top level of `requires`.** The window reads only the top-level `&&` conjuncts of `requires`. A one-sided bound is enough for Z3, but it keeps the atom outside the window:

```mumei
// escalation_reason: nonlinear_arithmetic (outside the window: no upper bounds)
atom open_product(a: i64, b: i64) -> i64
requires: a >= 0 && b >= 0;
ensures: result >= 0;
body: a * b;

// escalation_reason: none (in the window: verified by Z3 with nlsat first)
atom bounded_product(a: i64, b: i64) -> i64
requires: a >= 0 && a <= 1000 && b >= 0 && b <= 1000;
ensures: result >= 0 && result <= 1000000;
body: a * b;
```

**2. Split degree three or more into a bounded helper atom.** `x * x * x` has total degree 3 and is outside the window even with bounds. Rewriting it as `let x2 = x * x; x2 * x` does not help, because the degree is measured after substitution. Move each degree-2 step into its own bounded atom and state the caller in terms of the helper's `ensures` (see "Relational verification via atom calls in `ensures`"). The caller then contains no multiplication and is linear:

```mumei
atom sq(x: i64) -> i64
requires: x >= 0 && x <= 1000;
ensures: result >= 0 && result <= 1000000;
body: x * x;

// linear: no nonlinear tag, verified by Z3
atom sum_sq(a: i64, b: i64) -> i64
requires: a >= 0 && a <= 1000 && b >= 0 && b <= 1000;
ensures: result >= 0 && result <= 2000000;
body: sq(a) + sq(b);
```

The helper must state the fact the caller needs (here the range of `result`). Calls are opaque, so the caller knows only the callee's `ensures`.

**3. Keep products out of quantifier bodies.** Bounds written inside `forall(i, 0, n, ...)` are not top-level `requires` bounds, so a product of an array element in a quantifier body is outside the window:

```mumei
// escalation_reason: nonlinear_arithmetic
atom scaled_all(arr: [i64], n: i64, k: i64) -> i64
requires: n >= 0 && n <= 100 && k >= 0 && k <= 100 && forall(i, 0, n, arr[i] >= 0 && arr[i] <= 100);
ensures: forall(i, 0, n, arr[i] * k >= 0);
body: k;
```

State linear facts in the quantifier (`forall(i, 0, n, arr[i] >= 0 && arr[i] <= 100)`) and prove the element-wise product property in a scalar helper atom that has literal bounds (`scale_elem(x, k)` with `x >= 0 && x <= 100 && k >= 0 && k <= 100`, which is in the window).

**4. Constant division: bracket the quotient, for non-negative dividends only.** For a positive constant divisor, `result * K <= x && x < (result + 1) * K` is linear (no `nonlinear_arithmetic` tag) and Z3 verifies it when `requires` gives `x >= 0`. Mumei's signed division rounds toward zero, so the bracket is false for negative dividends (`-1 / 86400` is `0`, but the bracket needs `-1`). Z3 then returns a counterexample:

```mumei
atom days(x: i64) -> i64
requires: x >= 0 && x <= 1000000000;
ensures: result * 86400 <= x && x < (result + 1) * 86400;
body: x / 86400;
```

**5. Give a symbolic divisor a closed range that excludes zero, and avoid symbolic remainder expansions.** `a / b` with `b >= 1 && b <= 64` is inside the window; with only `b >= 1` it is outside. Fixed point `(a * b) / 1000` over bounded `a` and `b` is inside the window. A remainder expansion `a - (a / b) * b` stays outside the window even with a bounded divisor, but with a constant divisor (`a - (a / 64) * 64`) it is linear. `%` and exponentiation are always outside the window.

The spec-health implication check (`ensures clause i implies clause j under requires`) is best-effort: an `unknown` there drops the diagnostic but does not fail the atom. For bounded sign facts such as `result == a * b && result >= 0`, the main cost of that check is Z3's Gröbner heuristic, and the bounded `smt` retry decides it. Keeping the derived clause is fine.

### Struct invariants (cross-field)

A struct may relate several fields with `invariant: <expr>` clauses; `self.<field>` names a field of the struct being described:

```mumei
struct Scheduler {
    active_tasks: i64 where v >= 0,
    max_tasks: i64 where v > 0,
    invariant: self.active_tasks <= self.max_tasks
}
```

The invariant is a type-level contract, so it is injected automatically:

- struct-typed parameters **assume** it (together with the per-field `where v ...` constraints)
- every struct literal `Scheduler { ... }` is **checked** against it under the current path condition
- atoms returning the struct get an implicit postcondition `Invariant(result)`; `result.<field>` is
  symbolized like a parameter, so returning an argument unchanged, a `let` alias, a conditional
  over struct values, or another struct-returning call is covered as well

Struct fields are flattened to scalar symbols and the invariant is lowered as a quantifier-free
formula over them, so a linear invariant stays in QF_LIA and does not enlarge the decidable
fragment. Keep invariants linear (`a <= b`, `count == used + free`, `3 * x < limit`); a nonlinear
invariant (`x * y <= cap`) is an escalation candidate exactly like a nonlinear `ensures`.

Write the transition's guard in `requires` so that the literal satisfies the invariant:

```mumei
atom spawn(s: Scheduler) -> Scheduler
requires: s.active_tasks < s.max_tasks;
ensures: result.active_tasks == s.active_tasks + 1;
body: Scheduler { active_tasks: s.active_tasks + 1, max_tasks: s.max_tasks };
```

### Array and sequence access

Every array or sequence read/write must have an explicit bounds condition of the form `0 <= i && i < len(a)` or an equivalent bounded quantifier range. In current `.mm` examples this is usually written as `i >= 0 && i < n`, where `n` is the array length tracked by the contract. Prefer single-index reads/writes and length-preserving updates.

Recommended:

```mumei
atom read_at(n: i64, i: i64)
requires: n >= 0 && i >= 0 && i < n;
ensures: result == arr[i];
body: arr[i];

atom update_zero(n: i64, i: i64)
requires: n >= 0 && i >= 0 && i < n;
ensures: result == 0;
body: {
    arr[i] = 0;
    arr[i]
};
```

Avoid specifications that require Z3 to infer bounds from unrelated arithmetic or nested index expressions. State the exact index range near the access.

### Relational verification via atom calls in `ensures`

A verified atom may be called inside `requires`/`ensures`. This is the way to
state that two implementations agree (`ensures: result == calc_v1(x);` on an
atom whose body calls `calc_v2`). Regression fixtures:
`tests/test_relational_equiv_ok.mm` (proof succeeds),
`tests/test_relational_equiv_mismatch.mm` (fails with a counterexample) and
`tests/test_relational_equiv_trusted.mm` (trusted callee, cannot be proven).

How a call is encoded, in the body and in the spec alike:

- every call site gets its **own fresh symbol** `call_<atom>_<n>`; there is no
  uninterpreted function `calc_v1(x)`, so Z3 gets **no congruence**
  (`x == y` does not by itself give `calc_v1(x) == calc_v1(y)`, and two calls
  `calc_v1(x)` produce two unrelated symbols);
- the only facts known about that symbol are the callee's `ensures` (with
  `result` bound to the symbol) and, for struct results, the struct invariant;
- the callee's `requires` is checked at the call site.

Consequently a relational proof only goes through when the callee's `ensures`
is **functional** (pins `result` to an expression over its arguments, such as
`result == 2 * x + 1`). Both `calc_v1` and `calc_v2` must have such ensures
for `result == calc_v1(x)` to be provable.

For `trusted`/`unverified` atoms this limitation is structural: their body is
never verified, so every call — including two calls with identical arguments —
is a fresh symbol constrained only by the declared `ensures`. `ensures: result
== oracle(x)` over `body: oracle(x)` is *not* provable when `oracle` is
trusted with `ensures: result >= x`; the failure is reported as a spurious
counterexample depending on uninterpreted symbol `oracle (trusted_atom)`. To
relate trusted calls, strengthen the trusted `ensures` to a functional
equation, or verify the atom instead of trusting it.

### Quantifiers

Use `forall` only over bounded integer ranges or finite collections. Use `exists` when the witness is constructible from in-scope values.

Recommended:

```mumei
atom sorted_identity(n: i64)
requires: n >= 0 && forall(i, 0, n - 1, arr[i] <= arr[i + 1]);
ensures: result == n && forall(i, 0, result - 1, arr[i] <= arr[i + 1]);
body: n;
```

Keep quantifier bodies simple: linear arithmetic, a single array access pattern, or a single implication over a bounded range. Nested quantifiers, mixed `forall`/`exists`, and quantifiers over array reads are trigger-sensitive and may need Lean. Treat quantifier alternation (`forall exists`, `exists forall`) as a Lean escalation candidate unless the witness is explicitly returned or bound by the surrounding code.

### Effects and temporal state

Stateful effects should be finite state machines with explicit transitions. Keep effect preconditions local to the current state and avoid encoding unbounded histories in contracts. Path, URL, and regex constraints inside the RegLan fragment are decided by Z3 directly (`str.in_re`); regex constructs outside that fragment are outside the most reliable Z3 fragment.

Recommended:

```mumei
effect File
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Open;
    transition write: Open -> Open;
    transition close: Open -> Closed;
```

Prefer small state sets, deterministic transitions, and explicit operation order in atom bodies.

### String and regular-expression constraints

`matches(s, "pattern")` (and the aliases `match_regex` / `re_match`) compile the literal pattern into a native Z3 regular-language expression (`str.in_re`) instead of approximating it with `prefix_of`/`suffix_of`/`contains`. The compile target follows Rust `regex::is_match` semantics — substring search — so `^`/`$` anchors only take effect at the outermost edges of the pattern.

The decidable fragment covers:

- literals and concatenation, alternation `|`, grouping `(...)`;
- repetition `*` `+` `?` (including lazy `*?`/`+?`/`??`) and counted `{n}` `{n,}` `{n,m}` with bounds ≤ 64 (`{n,}` desugars to `{n}` + `*`);
- character classes `[a-z]`, `[^...]`, and escapes `\d \w \s` (plus `\D \W \S` complements), `\n \r \t \f \v \a`, `\xHH` (also inside classes), and escaped metacharacters. Unlike Rust `regex`, the class escapes are interpreted **ASCII-only** (`\w` = `[0-9A-Za-z_]`, `\s` = `[ \t\n\r\u{b}\u{c}]`) — non-ASCII word/space characters are outside the RegLan constraint;
- `.` matching any ASCII character except `\n` — Z3's `re.range` is limited to the 7-bit ASCII plane, so `.` and classes cannot address code points above U+007F (literal characters above U+007F still compile);
- outer `^`/`$` anchors (`str.in_re` handles them by dropping the implicit `Σ*` wrapper at that end).

Anything outside this fragment — lookarounds (`(?=`, `(?!`, `(?<`), backreferences (`\1`), inline flags (`(?i)`), interior anchors, word boundaries (`\b`), Unicode escapes (`\uXXXX`, `\u{...}`), malformed or whitespace bounds (`a{`, `a{ 2}`), and `{n,m}` with `m < n` — keeps the `regex_semantics` tag, fails closed as a spec-lowering error in contracts, and remains a Lean 4 delegation target.

Recommended:

```mumei
effect RegexSafeFileRead(path: Str) where matches(path, "^/tmp/[a-z]+/.*");
```

### Finite enums and tagged unions

A non-recursive `enum` with no type parameters and only scalar payload fields (`i64`, `f64`, `Str`, `bool`) is verified on a native Z3 *datatype sort*: each variant becomes a constructor with an `is-<Variant>` tester and one selector per payload field that carries the field's real sort — a `Str` payload projects as a Z3 `String`, an `f64` payload as `Real` (or IEEE 754 `Float` under `--ieee754-f64`).

What this buys over the legacy Int-tag encoding:

- **Exhaustiveness is exact**: `match` coverage is decided by the datatype completeness axiom, so a missing arm reports the uncovered constructor by name (`value = Blue -- no matching arm`) — no Int domain-constraint step.
- **Payload reasoning**: field patterns bind to selector applications with the real sort. `requires: s == Shape::Named("hi")` implies `n == "hi"` inside the `Named(n)` arm.
- **Constructor equality/injectivity**: `Shape::Point != Shape::Named("x")` and `s == Shape::Point` in `requires`/`ensures` are real equalities.
- **Construction**: `Shape::Named("x")`, `Shape::Point`, and bare `Point` (when unbound) all construct datatype values.

```mumei
enum Shape { Point, Named(Str) }

atom label_of(s: Shape) -> Str
    requires: s == Shape::Named("hi");
    ensures: result == "hi";
    body: { match s { Point => "origin", Named(n) => n } }
```

Out of scope (these keep the Int-tag encoding and the `inductive_data_type` fragment tag for Lean 4 delegation):

- empty enums (`enum Empty {}` — Z3 datatypes need ≥1 constructor; they keep the Int-tag path, so an `Empty` param tags `inductive_data_type`),
- recursive enums (`enum List { Nil, Cons(i64, List) }` — any `Self` payload),
- generic enums (`Option<T>`, `Result<T, E>` — until a monomorphisation layer exists),
- enums whose payload is another enum, a struct, or an array,
- a `match` with only literal/variable arms on a scalar target (conservatively still tagged),
- `let x = <ctor>; match x` hits a pre-existing MIR move-analysis limitation on pattern-bound locals (use `match` on the constructor expression directly or on a parameter).

For the Int-tag enums above, `Enum::Variant` in a contract still resolves — to the variant's tag index (`l == IntList::Nil` means `l == 0`), matching the `match` discriminant convention. Payload-carrying constructors (`IntList::Cons(x, t)`) are not constructible in specs and fail closed as a spec-lowering error, as do arity mismatches and unknown variant names on a known enum (`Shape::Foo` errors rather than silently dropping the clause).

A bare variant name (`Ok`, `Red`) is ambiguous when several enums declare it — note the auto-loaded prelude contributes `Option`/`Result`/`List`, so `Ok`/`Err`/`Some`/`None`/`Nil`/`Cons` are always ambiguous without a qualifier. Write `R2::Ok` instead of bare `Ok`; comparing two different enum types (`r == R1::Ok` on `r: R2`) is a spec-lowering error, not a `false` clause.

The same ambiguity applies to `match` arms: a `Variant` pattern resolves its tag against the match target's **declared enum type** (`match l` on `l: IntList` uses `IntList`'s indices), so `enum IntList { Cons(i64, Self), Nil }` keeps `Cons = 0` even though the prelude `List` numbers it `1`. The same rule covers `match result` (the atom's return type), `let`-aliases of a declared parameter, nested variant field patterns (`Cons(h, Cons(h2, t2))` — the `Self` field's enum), `match t` on a bound tail — projector constants are named `__proj_{Enum}_{Variant}_{i}` so the declared type survives binding — and `match th.t` on a struct field (the field's declared type, including nested paths like `o.inner.depth`). `let`/`assign` bindings record the inferred enum type of their value — `let e = IntList::Nil; match e` resolves `Nil`/`Cons` to `IntList`, as do `let e = if c { E::V(..) } else { E::W }` (branches must agree) and `let e = f(..)` when `f` is declared to return an enum. When the target's type cannot be determined (e.g. `match x + 1`, or a `let`-bound value whose branches disagree) and the owners disagree on indices or arity, verification fails closed with an ambiguity error rather than picking an enum at random.

Arms may also be **qualified**: `match e { Mine::Yes(v) => .., Mine::Nil => .. }` pins the owning enum by its qualifier — equivalent to the bare form when the qualifier matches the target's declared type, and a fail-closed verification error when it names a *different* enum (`match e { Other::Nil => .. }` on `e: Mine` reports "belongs to enum 'Other' but the match target is declared as 'Mine'", instead of silently matching `Mine`'s `Nil`). A qualifier that is not a known enum name resolves by the bare leaf segment, as before.

`mumei build`/codegen applies the identical rule when it emits the tag comparisons for a `match`: the compiled code uses the declared enum's variant indices (parameters and `let`-bound enum values carry their declared type through `var_types`), and an irresolvable collision fails the build with the same ambiguity error. Before this fix, codegen could pick a different owner than the verifier for a colliding name — the compiled tag checks would then disagree with the verified semantics.

Qualified constructor expressions `E::V(..)` / `E::V` work in bodies too — `Mine::Cons(x)` and `Mine::Nil` build the tagged union in place (tag `insertvalue` + per-slot `bitpreserve` payload), so `atom mk(p: i64) -> Mine { Mine::Cons(p) }` compiles and verifies, and a bound variable named like an enum still wins (`Fruit.label` reads the struct field when `Fruit` is a struct-typed binding, matching the verifier's shadow rule). Construction obeys the same limits as the enum's runtime layout: a recursive enum (`IntList::Nil`) fails the build with a clean "recursive enum" codegen error rather than overflowing the eager layout, and an arity mismatch or unknown variant is a build error (verification already rejects it before codegen is reached). The payload slots are positional unions — an enum mixing pointer (`Str`) and `f64` payloads at the same slot index cannot represent both and fails closed at the cast site. Non-equality binary operators on aggregate values (e.g. `x + s`) remain a clean codegen error. `==`/`!=` between two values of the same enum type compile to deep equality — the tag and every payload slot are compared (`Str` slots via `mumei_str_eq` content equality, `f64` slots via ordered float compare), matching the verifier's datatype equality; `undef` slots of unit variants carry no payload and are skipped. This deep-equality lowering also fixed three latent parameter bugs: enum-typed atom parameters used to be split like fat-pointer arrays, which bound `match` payloads to `0`, compared `a == b` on the tag alone, and passed only the tag when forwarding the value to a callee — parameters now bind the whole tagged-union value, so `match m { Mine::Cons(v) => v }` extracts the real payload and `consume(m)` forwards the full struct. Comparing two *different* enum types, or any struct values, is still a clean codegen error (not a crash).

## Fixed-width `i64` arithmetic (`--check-i64-overflow`)

The default `Int` encoding proves `epoch + 1 == epoch + 1` for every `epoch`, but a compiled `i64` wraps at `i64::MAX` (Go, LLVM) or panics (Rust debug builds). When a `.mm` atom is a port of native code, `--check-i64-overflow` adds one obligation per body `+`, `-` and `*`: if both operands fit in `i64`, the result must fit too, under the `requires` and the enclosing branch guards. Loop conditions (under the invariant) and
`match` guards are checked too, and a lambda body is checked at each call
with the actual arguments. A possible overflow fails with `Integer arithmetic may overflow i64`; bound the inputs in `requires` or guard the operation.

The range is that of the operands' declared type: an operation that reads a `u64`, `u32`, `u16`, `u8`, `i32`, `i16` or `i8` parameter, or a `let` computed from one, must stay within that type (`x - 1` on a `u64` fails at `x == 0` with `may overflow u64`). When the operands declare different widths or signs, the checker uses the narrowest signed/unsigned machine integer range that covers both operands, falling back to `i64` when no narrower type covers them; an integer literal adopts the other operand's type only when the literal itself fits. A function that mixes `x: i64` and `tag: u8` checks `x + 1` as `i64` and `tag + 1` as `u8`. With the flag enabled, a scalar fixed-width return type is also a result-domain obligation: a body producing a value outside `-> u16` (for example) is rejected even when the arithmetic itself was checked at a wider mixed type.

```mumei
atom next_epoch(epoch: i64) -> i64
requires: epoch >= 0 && epoch < 1000000;
ensures: result == epoch + 1;
body: { epoch + 1 };
```

Without the upper bound the atom verifies by default and is rejected with the flag. Contracts are not checked: `ensures: result + 1 > result` still means mathematical arithmetic. Unlike `--bitvec-i64`, the flag does not change the encoding, so array and nonlinear proofs stay in the `Int` theory. The flag is part of the verification cache key.

## Bit-vector `i64` (`--bitvec-i64`)

By default `i64` is encoded as a Z3 `Int`: an unbounded mathematical integer. That encoding cannot express bit patterns, and it lets a contract claim things a machine never does (`x + 1 > x` always holds). `--bitvec-i64` switches the encoding to `BV(64)`, i.e. a 64-bit two's complement machine integer.

The mode is off by default, so certificates of existing specifications are byte-for-byte unchanged. It turns on for a single atom in two ways, and both are per-atom — the rest of the module keeps the `Int` encoding:

- the atom uses a bitwise operator (`&`, `|`, `^`, `<<`, `>>`); the `Int` encoding rejects those rather than approximating them, so the bit-vector encoding is selected automatically;
- the atom declares `semantics: bitvec;` right after its signature, for contracts that depend on wrapping without naming a bitwise operator;
- the atom calls (transitively) such an atom: a caller assumes its callees' `ensures`, so it is verified in the same encoding as those contracts.

`--bitvec-i64` on the command line enables the mode for every atom of the run. The semantic mode is part of the verification cache key, so results are never shared between modes.

### What you can specify

- **Bit patterns.** `&`, `|`, `^` are `bvand`/`bvor`/`bvxor` on all 64 bits; `<<` is `bvshl` and `>>` is the sign-propagating `bvashr`. Bit-level identities are provable, e.g. `(x ^ y) ^ y == x`, `(x & 0) == 0`, `(0 - 1) >> 63 == 0 - 1`.

  ```mumei
  atom bit_and(a: i64, b: i64)
  requires: true;
  ensures: result == a & b;
  body: { a & b };
  ```

- **Bounded shifts.** Shifts are specified only for `0 <= n < 64`; state that in `requires`. An unguarded shift amount fails verification with an actionable error instead of proving a property about Z3's out-of-range behavior.

  ```mumei
  atom bit_shift_left(x: i64, n: i64)
  requires: n >= 0 && n < 64;
  ensures: result == x << n;
  body: { x << n };
  ```

- **Wrapping arithmetic and overflow predicates.** `+`, `-`, `*` wrap, `/` is `bvsdiv`, and comparisons are the signed ones (`bvslt`, …). This replaces hand-written overflow margins (`a <= 4611686018427387903`, `|a| <= 2000000000`, …) with the exact machine condition:

  ```mumei
  atom safe_add(a: i64, b: i64)
  requires: ((a + b) ^ a) & ((a + b) ^ b) >= 0;   // signs agree: no wrap
  ensures: result == a + b;
  body: { a + b };

  atom safe_multiply(a: i64, b: i64)
  semantics: bitvec;
  requires: a == 0 || b == 0 || ((a * b) / a == b && (a * b) / b == a);
  ensures: result == a * b;
  body: { a * b };
  ```

- **Arrays.** Elements and indices keep the `Int` encoding; `len(arr)` follows the mode so that `i < len(arr)` and the bounds check stay in one theory. An `i64` index is bridged with signed `bv2int` at the access, so `arr[i]` works unchanged under the flag.

- **Signed interpretation.** `i64` is signed everywhere: comparisons, division, `>>`, and the `Int` bridge (an unsigned `bv2int` of the sign-flipped value, minus `2^63`, so that the bridged term stays usable as an E-matching trigger) all read the bit pattern as a signed value. `0 - 1` is `0xFFFF…FF`, not a large positive number.

### What you cannot specify

- **Unbounded reasoning in the same atom.** Once an atom is in bit-vector mode, *all* of its `i64` arithmetic wraps. A postcondition such as `result == a + b && result >= 0` is no longer valid for arbitrary inputs — bound the inputs in `requires` or keep that atom in the default mode.
- **Mixed `Int`/`BV` semantics.** `Int`-sorted values that meet a bit-vector operand (integer literals, array elements, results of atoms verified in `Int` mode) are bridged with `int2bv`/`bv2int` at the boundary, which is the two's complement reading of the value. Contracts that need both unbounded and wrapping semantics for the same quantity are not expressible; split them into separate atoms.
- **Wrapping of array elements.** Arithmetic on two `Int`-sorted terms (e.g. `arr[i] + arr[j]`) stays unbounded even in bit-vector mode: only literals and `BV(64)` values wrap. Copy an element into an `i64` parameter or result if you need machine semantics for it.
- **Postconditions of a callee across a mode boundary.** A bit-vector atom may call an atom verified in the `Int` encoding, but that callee's `ensures` is not imported as a fact — `ensures: result > x` for `x + 1` holds for unbounded integers and fails at `i64::MAX` under wrapping. Its `requires` is still checked at the call. Give the callee `semantics: bitvec;` (or bound its inputs and re-state the needed fact in the caller) when the caller's proof depends on its postcondition.
- **Array-heavy quantified specifications under the global flag.** An `arr[i]` access mixes the `Int` array theory with the bit-vector encoding of the index, and quantified array contracts (sortedness, store chains, `forall` over a range) then reason across both theories. Z3 frequently answers `unknown` or exhausts its per-atom timeout on such atoms in bit-vector mode, even where the `Int` encoding proves them instantly. Verify array modules in the default encoding and mark only the bit-manipulating atoms with `semantics: bitvec;` instead of running `--bitvec-i64` over a whole array-heavy module.
- **Widths other than 64.** Only `i64` is encoded as a bit-vector (`BV(64)`); `f64`, `bool`, `Str` and array sorts are unchanged. There is no `i32`/`u8` bit-width modelling.
- **Deep ring/polynomial overflow theorems.** Bit-blasting a nonlinear obligation (e.g. a general 64-bit multiplication overflow characterisation over symbolic operands) is not reliably decided in practice. Such obligations keep their `integer_overflow_bridge` semantic-gap note and are Lean escalation candidates; obligations that stay inside QF_BV remain Z3's job and are not escalated.
- **Bitwise operators on non-`i64` values.** `&`/`|`/`^`/`<<`/`>>` on `f64` or `Str` operands are rejected; there is no implicit reinterpretation of a float's bits.

## Anti-patterns

With `mumei verify --warn-fragment`, the verifier emits an `outside_decidable_fragment` warning for tags that indicate the atom is outside the Z3-stable range (`nonlinear_arithmetic`, `quantifier_alternation`, `array_without_bounds`, or `inductive_data_type`). Other tags are diagnostic metadata that should still guide prompt and spec review:

| Fragment tag | Typical pattern | Recommended response |
|---|---|---|
| `nonlinear_arithmetic` | `x * y`, symbolic `/`, `%`, polynomial invariant | Bound every variable (literal lower and upper) to stay in the nlsat-first window, otherwise rewrite to linear bounds or escalate to Lean |
| `array_without_bounds` | `arr[i]` without `i >= 0 && i < n` | Add explicit bounds in `requires`, `ensures`, or quantifier range |
| `quantifier_alternation` | Mixed `forall` and `exists` obligations | Split the spec or provide a constructible witness |
| `trigger_sensitive_quantifier` | Quantifier over array access or nested quantifier | Bound the range tightly and simplify the body |
| `inductive_data_type` | Recursive/generic/non-scalar enum param, scalar-only `match` | Use a finite scalar-payload enum (verified natively — see "Finite enums and tagged unions") or escalate to Lean |
| `recursive_invariant` | While loop or recursive invariant | Keep invariants linear and local, or escalate to Lean |
| `complex_temporal_effect` | Many states/transitions or implicit history | Reduce to finite explicit transitions |
| `nested_aliasing` | Multiple `ref mut` aliases or nested mutable scopes | Split the atom or serialize mutation through one owner |
| `regex_semantics` | Regex constructs outside the RegLan fragment (lookarounds, backreferences, inline flags, interior anchors) | Rewrite into the supported fragment (see "String and regular-expression constraints"), or escalate to Lean |

### Anti-pattern examples

Avoid nonlinear arithmetic in core postconditions:

```mumei
atom area(width: i64, height: i64)
requires: width >= 0 && height >= 0;
ensures: result == width * height;
body: width * height;
```

Prefer a weaker linear contract for Z3, or send the exact multiplicative property to Lean if it is the property under review.

Avoid array access without a nearby bound:

```mumei
atom unsafe_read(i: i64)
requires: true;
ensures: result == arr[i];
body: arr[i];
```

State the length and index range explicitly:

```mumei
atom safe_read(n: i64, i: i64)
requires: n >= 0 && i >= 0 && i < n;
ensures: result == arr[i];
body: arr[i];
```

Avoid alternating quantifiers unless a witness is constructed:

```mumei
atom unstable_match(n: i64)
requires: n >= 0;
ensures: forall(i, 0, n, exists(j, 0, n, arr[i] == arr[j]));
body: n;
```

Split the property, return the witness, or escalate the obligation to Lean.

## Responding to `outside_decidable_fragment` warnings

When `mumei verify` detects logic outside the decidable fragment, it prints:

```
warning[outside_decidable_fragment]: atom `foo` uses fragments outside Z3-stable range: [nonlinear_arithmetic]
  --> vault.mm:12
  hint: simplify to linear arithmetic, or use `mumei verify --escalate-lean` to delegate to Lean 4
  see: docs/SPEC_GUIDE.md#decidable-fragment
```

In `--json` mode the same information appears in the `diagnostics` array:

```json
{
  "code": "outside_decidable_fragment",
  "severity": "warning",
  "atom": "foo",
  "message": "atom `foo` uses fragments outside Z3-stable range: [nonlinear_arithmetic]",
  "tags": ["nonlinear_arithmetic"]
}
```

## Lean Escalation

1. **Rewrite the specification** to stay inside the decidable fragment (see patterns above).
2. **Escalate to Lean 4** with `mumei verify --escalate-lean` to produce an escalation bundle that the Lean bridge can translate into a formal proof.
3. **Accept the instability** when the property genuinely requires nonlinear/inductive reasoning and a Z3 `unknown` is tolerable for your workflow.

## Property-based validation

Use property-based validation when a specification is outside Z3's most reliable fragment or you want an executable sanity check before Lean escalation.

```bash
mumei verify --property-based-test spec.mm
mumei verify --property-based-test --property-based-test-count 500 spec.mm
mumei verify --property-based-test --property-based-test-seed 12345 spec.mm
mumei verify --property-based-test --property-based-test-max-shrink-steps 128 spec.mm
```

The validator synthesizes generators from refinement types and `requires` bounds:

```mumei
type Nat = i64 where v >= 0;
type Bounded = i64 where v >= MIN && v <= MAX;
```

- `Nat` generates boundary values near `0` plus deterministic random values in a bounded non-negative range.
- `Bounded` generates values inside the inferred `MIN..MAX` range.
- Complex predicates are scanned for direct comparisons such as `v >= n`, `v < n`, and `v == n`; unrecognized constraints fall back to a conservative integer range.
- Array-typed parameters generate small arrays, boundary lengths, and element values composed from the element generator.

On failure, Mumei shrinks the counterexample before reporting it:

## Z3 timeout profiling

When Z3 returns `unknown` or times out during the final consistency check, Mumei writes a deterministic solver resource heatmap to `<output_dir>/<atom_name>_heatmap.json` and includes a short summary in the verification error help text. The Lean bridge can carry this heatmap into escalation metadata so Lean proof work can target the constraints that consumed the most solver resources.

The heatmap includes:

- `total_rlimit`: total Z3 resource-limit units consumed since solver setup
- `constraints`: tracked constraints with `constraint_id`, `rlimit_consumed`, `time_ms`, and `source_location`
- `timeout_reason`: the timeout classification, such as `z3_unknown`

Use the top-consuming constraints to prioritize Lean 4 lemmas for nonlinear invariants, simplify or split expensive specifications, and identify recurring constraint patterns that push Z3 outside the reliable fragment.

- integers shrink toward `0` and inferred bounds using binary-search-like candidates
- arrays shrink by shortening length first, then shrinking individual elements
- `--property-based-test-seed` makes a failure reproducible

Best practices:

1. Keep refinement predicates close to simple bounds (`v >= 0`, `v <= max`) so generator synthesis is precise.
2. Put input-domain assumptions in `requires`; property-based validation discards generated inputs that do not satisfy preconditions.
3. Use a fixed seed in CI when investigating a failure.
4. Treat property-based success as a sanity check, not a proof. Z3/Lean verification remains the source of formal assurance.

## Recommended Templates

### Bank transfer template

```mumei
atom transfer(balance: i64, amount: i64)
requires: balance >= 0 && amount > 0 && amount <= balance;
ensures: result == balance - amount && result >= 0;
body: balance - amount;
```

Use the precondition to make invalid transfers uncallable, and keep the postcondition linear. If the product must encode fees or exchange rates, model constant rates first; symbolic rates are Lean escalation candidates.

### Linear refinement template

```mumei
type Bounded = i64 where v >= MIN && v <= MAX;

atom linear_step(x: i64, delta: i64)
requires: x >= MIN && x <= MAX && delta >= 0 && delta <= LIMIT;
ensures: result == x + delta && result >= x;
body: x + delta;
```

### Bounded array read template

```mumei
atom get(n: i64, i: i64)
requires: n >= 0 && i >= 0 && i < n;
ensures: result == arr[i];
body: arr[i];
```

### Length-preserving update template

```mumei
atom set(n: i64, i: i64, value: i64)
requires: n >= 0 && i >= 0 && i < n;
ensures: result == value;
body: {
    arr[i] = value;
    arr[i]
};
```

### Array operation template

```mumei
atom replace_with_max(n: i64, i: i64, value: i64, max_value: i64)
requires: n >= 0 && i >= 0 && i < n && value <= max_value;
ensures: result <= max_value;
body: {
    arr[i] = value;
    arr[i]
};
```

Keep the modified index explicit and prove one local property at a time. Permutation, sortedness preservation after arbitrary swaps, or nested mutable aliasing should be treated as Lean escalation candidates.

### Bounded universal template

```mumei
atom preserve_sorted(n: i64)
requires: n >= 0 && forall(i, 0, n - 1, arr[i] <= arr[i + 1]);
ensures: forall(i, 0, result - 1, arr[i] <= arr[i + 1]);
body: n;
```

### Constructible witness template

```mumei
atom choose_nonnegative(x: i64)
requires: true;
ensures: result >= 0 && (result == x || result == 0);
body: { if x >= 0 { x } else { 0 } };
```

Use this style instead of an existential postcondition when the returned value is the witness.

### Whole-array property templates

These patterns state properties of a whole array with bounded `forall` / `exists`, and every template here has been verified. Write the loop invariant with the same shape as the `ensures` and with the loop counter `i` in place of `n`. The invariant then carries the property over the prefix `[0, i)`, and at loop exit `i == n` gives the `ensures`.

All elements satisfy a predicate (boolean flag result):

```mumei
atom all_gte(arr: [i64], n: i64, threshold: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: result >= 0 && result <= 1 && (result == 1 => forall(k, 0, n, arr[k] >= threshold)) && (result == 0 => exists(k, 0, n, arr[k] < threshold));
body: {
    let all = 1;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && all >= 0 && all <= 1 && (all == 1 => forall(k, 0, i, arr[k] >= threshold)) && (all == 0 => exists(k, 0, i, arr[k] < threshold))
    decreases: n - i
    {
        if arr[i] >= threshold { all = all } else { all = 0 };
        i = i + 1;
    };
    all
};
```

Maximum (minimum is symmetric): every element is bounded by the result, and some element equals it.

```mumei
atom arr_max(arr: [i64], n: i64) -> i64
requires: len(arr) == n && n >= 1;
ensures: forall(k, 0, n, arr[k] <= result) && exists(j, 0, n, arr[j] == result);
body: {
    let m = arr[0];
    let i = 1;
    while i < n
    invariant: i >= 1 && i <= n && forall(k, 0, i, arr[k] <= m) && exists(j, 0, i, arr[j] == m)
    decreases: n - i
    {
        if arr[i] > m { m = arr[i] } else { m = m };
        i = i + 1;
    };
    m
};
```

First matching index (`-1` when absent):

```mumei
atom find_first(arr: [i64], n: i64, t: i64) -> i64
requires: len(arr) == n && n >= 0;
ensures: (result == 0 - 1 && forall(k, 0, n, arr[k] != t)) || (result >= 0 && result < n && arr[result] == t && forall(k, 0, result, arr[k] != t));
body: {
    let r = 0 - 1;
    let i = 0;
    while i < n && r < 0
    invariant: i >= 0 && i <= n && ((r == 0 - 1 && forall(k, 0, i, arr[k] != t)) || (r >= 0 && r < n && arr[r] == t && forall(k, 0, r, arr[k] != t)))
    decreases: n - i
    {
        if arr[i] == t { r = i } else { r = r };
        i = i + 1;
    };
    r
};
```

Bounds on an aggregate. The sum itself cannot be named (see below), but bounds derived from per-element bounds can be stated:

```mumei
atom total_bounded(arr: [i64], n: i64, cap: i64) -> i64
requires: len(arr) == n && n >= 0 && cap >= 0 && forall(i, 0, n, arr[i] >= 0 && arr[i] <= cap);
ensures: result >= 0 && result <= n * cap && forall(k, 0, n, arr[k] <= result);
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && acc >= 0 && acc <= i * cap && forall(k, 0, i, arr[k] <= acc)
    decreases: n - i
    {
        acc = acc + arr[i];
        i = i + 1;
    };
    acc
};
```

Counts can be pinned at the extremes with positive `exists` witnesses, as in `result == n || exists(k, 0, n, arr[k] < threshold)` (see `fold_count_gte` in `std/list.mm`). Prefer this witness form over `forall(...) => result == n`. A quantifier in the antecedent of an implication becomes a negated `forall` that Z3 must skolemize, and that is harder to prove.

### Bounded `sum` and `count`

`sum(k, lo, hi, e)` sums the integer expression `e` over the half-open range `[lo, hi)` and is zero when `hi <= lo`. `count(k, lo, hi, p)` counts the indices where the Boolean predicate `p` holds; it is equivalent to summing `if p { 1 } else { 0 }`.

```mumei
atom total(arr: [i64], n: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: result == sum(k, 0, n, arr[k]);
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && acc == sum(k, 0, i, arr[k])
    decreases: n - i
    {
        acc = acc + arr[i];
        i = i + 1;
    };
    acc
};
```

These folds are supported only with the Int encoding; under `--bitvec-i64`, clauses using them are unverifiable. A fold body must not depend on an enclosing binder, and calls inside it cannot have arguments that depend on the fold binder. The recursive-function encoding unfolds the definition but does not prove induction over the range, so properties such as nonnegativity or monotonicity must be carried in the loop invariant when needed. A ghost prefix array with a bounded `forall` remains an alternative when callers need additional prefix facts.

Current limitations:

- Callers can use a callee `ensures` that quantifies over an array argument. For example, once `n >= 1`, a caller of `all_gte` can conclude `arr[0] >= threshold` from `result == 1`.
- Calls inside a bounded quantifier or fold body whose arguments depend on the bound variable are rejected (unverifiable).
- Run `mumei verify --enable-vacuity-check` on such contracts. A range-only postcondition, such as `0 <= result <= n`, lets body mutants survive. That surfaces as `Specification is vacuous`.

See [`ARRAY_FOLD_SPEC_EXPRESSIVENESS_ANALYSIS.md`](ARRAY_FOLD_SPEC_EXPRESSIVENESS_ANALYSIS.md) for the analysis behind these templates.

### Finite temporal effect template

```mumei
effect Session
    states: [Idle, Active, Closed];
    initial: Idle;
    transition start: Idle -> Active;
    transition finish: Active -> Closed;
```

Keep transition names aligned with `perform` operations so MIR temporal analysis can track them directly.

### State machine template

```mumei
effect Transfer
    states: [Draft, Authorized, Settled, Rejected];
    initial: Draft;
    transition authorize: Draft -> Authorized;
    transition settle: Authorized -> Settled;
    transition reject: Draft -> Rejected;
```

Represent protocols as finite states plus explicit transitions. Avoid temporal specs that depend on unbounded histories such as "was never authorized by an expired user"; encode those checks as separate bounded predicates or escalate them.

### Struct invariant template

```mumei
struct Account {
    balance: i64 where v >= 0,
    reserved: i64 where v >= 0,
    invariant: self.reserved <= self.balance
}

atom reserve(a: Account, amount: i64) -> Account
requires: amount >= 0 && a.reserved + amount <= a.balance;
ensures: result.reserved == a.reserved + amount && result.balance == a.balance;
body: Account { balance: a.balance, reserved: a.reserved + amount };
```

State the relation once on the struct and let every constructor and struct-returning atom
inherit it; `requires` only needs the guard that keeps the transition inside the invariant.

## Metrics and review cadence

Use `mumei verify --emit decidable-metrics --output decidable_metrics.json <file.mm>` to collect decidable-fragment warning metrics as JSON. The report includes `total_atoms_checked`, `atoms_with_warnings`, and per-tag `warning_counts`, which should be aggregated with P8-C metrics for generated specifications.

Track the following quarterly:

- `outside_decidable_fragment` warning rate: `atoms_with_warnings / total_atoms_checked`
- Z3 `unknown` rate from verification reports
- first-pass verification success rate for AI-generated specifications
- per-fragment warning counts for the tags in the anti-pattern table

Use the P8-C feedback loop after each quarterly rollup:

1. Identify fragment tags with the highest warning rate or largest regression.
2. Add or update atom-generation prompt guidance for those tags.
3. Add regression examples that reproduce the warning pattern.
4. Prefer Lean escalation templates when a warning represents intentional nonlinear, inductive, trigger-sensitive, or temporal reasoning.
5. Re-run the rollup and confirm progress toward the P8-D targets: 20% quarterly warning-rate reduction, Z3 `unknown` under 5%, and at least 85% first-pass verification success.

## Escalation Metrics and Feedback Loop

Lean escalation metrics track which Z3-stable obligations need Lean, which translated successfully, and which categories need prompt or guideline updates.

Collect escalation metrics with `mumei verify --emit escalation-metrics <file.mm>`. The command writes `<file>.escalation-metrics.json`; pass `--no-emit escalation-metrics` to suppress emission in wrapper flows that request metrics by default. The JSON includes:

- `escalation_attempts`: Lean escalation candidates emitted from verification.
- `lean_successes`: candidates accepted as `lean_verified`.
- `partial_translation`: candidates where the Lean translator only produced a partial proof artifact.
- `manual_required`: candidates requiring a manual lemma or human review.
- `by_failure_reason`: escalation counts grouped by reason, such as Z3 unknown, timeout, resource limit, spurious counterexample, or trusted atom review.
- `successes_by_failure_reason`: `lean_verified` counts grouped by failure reason.
- `by_logic_fragment`: escalation counts grouped by fragment tag.
- `low_success_categories`: failure reasons whose success rate is below 50%.

Use the manual feedback loop when `low_success_categories` is non-empty:

1. Identify fragment tags with the highest warning rate or largest regression.
2. Add or update atom-generation prompt guidance for those tags.
3. Add regression examples that reproduce the warning or low-success pattern.
4. Prefer Lean escalation templates for intentional nonlinear, inductive, trigger-sensitive, or temporal reasoning.
5. Re-run the rollup and confirm progress toward the P8-D targets.

P8-C success targets:

- Z3 `unknown` obligation Lean escalation success rate: at least 70%.
- partial translation rate: below 20%.
- `lean_verified` certificate re-verification success rate: 100%.
- low-success category detection rate: 100%.

## Specification Validation

Before a proof obligation is submitted to Z3, Mumei runs `check_spec_satisfiability()` on each atom. This validation rejects specifications whose preconditions or refinements are already impossible, so proof attempts do not proceed from contradictory assumptions.

The validator checks:

- `requires` satisfiability with the atom parameters and refinement constraints asserted in Z3.
- refinement type satisfiability for all available refined types.
- each top-level `ensures` conjunct against `requires`.
- pairwise `ensures` relationships with `requires ∧ ensures_i ∧ ¬ensures_j`.

A contradiction is reported as `SpecContradiction` with a kind such as `requires_unsat`, `refinement_unsat`, or `ensures_unsat`. Reports include `natural_language_explanation` and `suggested_fix` fields so humans and agents can see which clause is impossible and how to revise it. Treat these errors as specification bugs: relax the over-constrained clause, split the atom into clearer cases, or revise the natural-language requirement before attempting proof repair.

### Cross-specification consistency

`mumei verify` runs cross-spec checks by default and writes `cross_spec.json` under the report directory. Use `--cross-spec-files` to merge additional `.mm` files into the same `ModuleEnv` before checking caller/callee contract consistency, global invariants, and dependency cycles:

```bash
mumei verify --report-dir reports/cross-spec \
  --cross-spec-files specs/account.mm,specs/ledger.mm \
  specs/transfer.mm
```

The report includes:

- `contract_consistency[]`: caller/callee pairs, `caller_file`, `callee_file`, and violations such as a caller only guaranteeing `x >= 0` while a callee requires `x >= 5`.
- `global_invariants[]`: repeated postcondition invariants and the `source_files` that contributed them.
- `global_invariant_conflicts[]`: directly contradictory postcondition bounds across atoms or files, with a natural-language `message` and `suggested_fix`.
- `dependency_graph[]` and `circular_dependencies[]`: cross-file atom call relationships.
- `agent_artifact_mapping[]`: mechanical correspondence for human/MCP consumers: `contract_consistency[]` ↔ mumei-agent `missing_constraints[]`, `global_invariant_conflicts[]` ↔ `divergences[]`, and `circular_dependencies[]` ↔ `drift_issues[]`.

When reading a conflict, first compare the reported files, then decide whether the bounds should be unified, made conditional with stronger `requires`, or split into domain-specific atoms.

### Traceability metadata

Atoms carry optional traceability fields:

- `trace_id`: stable ID for the originating prompt, ticket, regulation clause, or forge task.
- `spec_metadata`: key/value links such as `source`, `requirement_id`, `prompt_hash`, or `reviewer`.

Proof certificates include `spec_validation_result`, which records `is_satisfiable`, `contradiction_details`, validation status, traceability hash, and traceability coverage. The hash is SHA-256 over `trace_id`, sorted `spec_metadata`, `requires`, and `ensures`, binding the formal contract to its natural-language source.

For MCP workflows, pass traceability through `validate_logic` or `forge_blade`:

```json
{
  "source_code": "atom increment(n: i64) -> i64 requires: n >= 0; ensures: result > n; body: n + 1;",
  "trace_id": "REQ-42",
  "spec_metadata": {
    "source": "forge_task",
    "requirement_id": "REQ-42"
  }
}
```

A complete traceability record should include a non-empty `trace_id`, at least one metadata key, a meaningful `requires`, and a meaningful `ensures`; this yields 100% coverage and satisfies the ≥95% coverage target.

### Spec Vacuity Checking

Mumei can detect specifications that are too weak using mutation testing. When
enabled, Phase 1i tests up to ten deterministic, single-site changes from the
same mutation engine used by [`mumei controls`](CONTROLS.md). Each mutant is
checked through the real verifier against the original contract. A surviving
mutant is reported as vacuous; only a structured rejection counts as a kill.
Unknown, timeout, unsupported, translation, and other unmarked errors are
unanalyzable rather than kills. No-op changes such as flipping `Pow` to itself
are omitted.

Vacuity checking is opt-in because it performs additional verification attempts:

```bash
MUMEI_ENABLE_VACUITY_CHECK=1 mumei verify spec.mm
mumei verify --enable-vacuity-check spec.mm
```

Use this check in AI-generated-code workflows to catch semantic evasion such as replacing meaningful `requires` or `ensures` clauses with `true`.

### Unreachable verification contexts

Postcondition verification also checks whether the `requires` and body
constraints can hold together. An unreachable context remains an error under
the existing contradiction check. The report classifies its ensures clauses
as vacuous and includes a diagnostic explaining that they would hold
vacuously. This reachability check is distinct from the mutation-based vacuity
check above.

## Contract Isolation Sandbox

Mumei enforces strict separation between specifications (contracts) and implementations to prevent specification gaming by AI agents.

### Contract Hash Verification

The compiler computes SHA-256 hashes for contract portions (`requires`, `ensures`, `invariant`, `effects`) and stores them in a manifest file. When `mumei-agent` modifies code, the compiler verifies that contract hashes remain unchanged.

```bash
# Generate contract manifest
mumei verify --emit-contract-manifest file.mm

# Verify contract integrity (automatic in agent workflow)
```

### Intent Drift Detection

The `IntentTracker` in `mumei-agent` monitors specification changes and warns when intent drift exceeds the configured threshold. This provides a soft guardrail alongside the hard hash-based enforcement.

## Translation Validation Layer

Mumei includes a translation validation layer to ensure semantic consistency between Mumei source code, Z3 SMT-LIB, and Lean 4 representations.

### Semantic Gap Notes

The translator automatically generates semantic gap notes highlighting differences between representation layers:

- Integer overflow semantics (2's complement wrap vs unbounded)
- Array bounds checking (implicit vs explicit)
- String/regex semantics (approximate vs exact)
- Effect state transitions (state machine vs linear logic)

### Bridge Lemmas

Bridge lemmas in Lean 4 formalize the semantic mappings:

- `mumei_i64_overflow_bridge` — Integer overflow behavior
- `mumei_array_bounds_bridge` — Array bounds checking
- `mumei_regex_bridge` — String/regex semantics
- `mumei_effect_transition_bridge` — Effect state preservation

See `mumei-lean/docs/LEAN_TRANSLATOR_SPEC.md` for the complete formal specification.

## Lean escalation policy

Escalate to Lean when the intended property is inherently nonlinear, inductive, trigger-sensitive, or recursive. A warning does not mean the specification is wrong; it means the spec is outside the Z3-stable fragment and should be reviewed before relying on first-pass SMT automation.
