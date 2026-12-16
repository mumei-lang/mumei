# Diagnostic fix catalog

Use this catalog with [structured feedback](STRUCTURED_FEEDBACK_SCHEMA.md).
Start with the top-level `outcome_class`, then read `raw_reason`,
`failure_type`, and any per-atom feedback before deciding what to edit.
A timeout or unsupported fragment is not a counterexample.

From the repository root, run `mumei verify --json <fixture>` on the linked
files. Use the extra flags listed below on **both** files in that pair. The
broken files report the class named in the heading; the fixed files exit 0
with `status: "success"` and `outcome_class: "passed"`. Each fix keeps or
strengthens the guarantee without adding `trusted` or `assume`. Verification
establishes the modeled contracts, not production acceptance. The bad fixes
are illustrations, not recommendations.

## `refuted`

[Broken](../examples/diagnostic_fixes/refuted/broken.mm)

```mumei
atom increment(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x + 1;
    body: x;
```

[Fixed](../examples/diagnostic_fixes/refuted/fixed.mm)

```mumei
atom increment(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x + 1;
    body: x + 1;
```

The body returns `x`, contradicting the promised increment. Return
`x + 1`; the input range and exact postcondition stay unchanged.

**Bad fix:** Replace `ensures: result == x + 1;` with
`ensures: result >= x;`. The wrong implementation would satisfy the weaker
guarantee without incrementing anything.

## `contradictory_spec`

[Broken](../examples/diagnostic_fixes/contradictory_spec/broken.mm)

```mumei
atom identity(x: i64) -> i64
    requires: x > 0 && x < 0;
    ensures: result == x;
    body: x;
```

[Fixed](../examples/diagnostic_fixes/contradictory_spec/fixed.mm)

```mumei
atom identity(x: i64) -> i64
    requires: x > 0;
    ensures: result == x;
    body: x;
```

No input can be both positive and negative. For the intended positive-input
identity function, remove the erroneous `x < 0` conjunct. This widens the
set of admitted inputs while keeping `ensures: result == x;`.

**Bad fix:** Change the precondition to `requires: x == 1;` just to make the
domain satisfiable. That excludes other positive inputs the function must
handle.

## `vacuous`

[Broken](../examples/diagnostic_fixes/vacuous/broken.mm)

```mumei
atom add_one(x: i64, y: i64) -> i64
    requires: x >= 0 && y >= 0;
    ensures: result >= 0;
    body: x + y + 1;
```

[Fixed](../examples/diagnostic_fixes/vacuous/fixed.mm)

```mumei
atom add_one(x: i64, y: i64) -> i64
    requires: x >= 0 && y >= 0;
    ensures: result == x + y + 1 && result >= 0;
    body: x + y + 1;
```

Run with `--enable-vacuity-check`. The range-only guarantee lets the
`x + y` mutant pass even though the atom must add one to the sum. Add
`result == x + y + 1` alongside the original nonnegativity guarantee.

**Bad fix:** Replace the postcondition with `ensures: true;` and rerun without
`--enable-vacuity-check`. Neither the intended sum nor nonnegativity would
then be checked.

## `timeout`

[Broken](../examples/diagnostic_fixes/timeout/broken.mm)

```mumei
atom constant_one(x: i64, y: i64, z: i64) -> i64
    requires: x > 0 && y > 0 && z > 0;
    ensures: result == 1;
    body: if x * x * x + y * y * y == z * z * z {
        0
    } else {
        1
    };
```

[Fixed](../examples/diagnostic_fixes/timeout/fixed.mm)

```mumei
atom constant_one(x: i64, y: i64, z: i64) -> i64
    requires: x > 0 && y > 0 && z > 0;
    ensures: result == 1;
    body: 1;
```

Run with `--solver-timeout 50` (milliseconds). The original implementation
makes the solver rule out an equality of positive integer cubes just to
establish that the result is always one. Return `1` directly instead. The
same inputs and exact postcondition verify at the same timeout without a
nonlinear proof obligation.

**Bad fix:** Use `ensures: result >= 0;` to avoid proving the branch
unreachable. This would accept the unwanted zero result.

## `resource_limit`

[Broken](../examples/diagnostic_fixes/resource_limit/broken.mm)

```mumei
atom add_500(x: i64) -> i64
    requires: x >= 0 && x < 1000;
    ensures: result == x + 500;
    body: {
        x
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
            + (1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
    };
```

[Fixed](../examples/diagnostic_fixes/resource_limit/fixed.mm)

```mumei
atom add_500(x: i64) -> i64
    requires: x >= 0 && x < 1000;
    ensures: result == x + 500;
    body: x + 500;
```

Five hundred separate additions exhaust the verifier's constraint budget.
Fold the constant additions into `x + 500`; the input range and exact result
are unchanged.

**Bad fix:** Mark the long implementation `trusted atom add_500` so the
verifier need not prove its body. That would replace the proof with a trust
assumption rather than reducing the obligation.

## `unsupported_fragment`

[Broken](../examples/diagnostic_fixes/unsupported_fragment/broken.mm)

```mumei
atom zero_residue(p: i64) -> i64
    requires: p > 0;
    ensures: ff_eq(result, 0, p);
    body: ff_zero(p);
```

[Fixed](../examples/diagnostic_fixes/unsupported_fragment/fixed.mm)

```mumei
atom zero_residue(p: i64) -> i64
    requires: p > 0;
    ensures: result == 0;
    body: 0;
```

Without Lean escalation, the verifier reports that the finite-field
operations need the Lean bridge. This specific atom returns the canonical zero
residue: returning integer `0` and proving `result == 0` guarantees, in
particular, equality to zero modulo every allowed positive `p`. This is not
a recipe for rewriting general finite-field obligations as integer equality.

**Bad fix:** Delete `ff_eq(result, 0, p)` in favor of `ensures: true;` and
return any integer. Callers would no longer have a zero-residue guarantee.

## `encoding_error`

[Broken](../examples/diagnostic_fixes/encoding_error/broken.mm)

```mumei
atom identity(x: i64) -> i64
    requires: true;
    ensures: result == x;
    body: input;
```

[Fixed](../examples/diagnostic_fixes/encoding_error/fixed.mm)

```mumei
atom identity(x: i64) -> i64
    requires: true;
    ensures: result == x;
    body: x;
```

The verifier cannot lower the body because `input` is not bound. Use the
declared parameter `x`; this makes the body well-formed and retains the
identity contract.

**Bad fix:** Replace the unresolved expression with `0` and change the
postcondition to `ensures: result == 0;`. That verifies a different function
rather than repairing the identity implementation.

## `unknown`

[Broken](../examples/diagnostic_fixes/unknown/broken.mm)

```mumei
atom identity(x: i64) -> i64
    requires: x > 0 && x < 0;
    ensures: result == x;
    body: x;

atom increment(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x + 1;
    body: x;
```

[Fixed](../examples/diagnostic_fixes/unknown/fixed.mm)

```mumei
atom identity(x: i64) -> i64
    requires: x > 0;
    ensures: result == x;
    body: x;

atom increment(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x + 1;
    body: x + 1;
```

The whole-file result aggregates two different failures: `identity` has
contradictory preconditions, and `increment` is refuted. Read `atom_feedback`
to distinguish them. Restore the intended positive domain of `identity`
without changing its guarantee, and repair the body of `increment` without
changing its contract. Not every `unknown` is a mixed report; inspect the
actual evidence rather than assuming a specific cause.

**Bad fix:** Delete the failing `increment` atom so the aggregate report no
longer mixes classes. Its callers still need that atom and its guarantee.
