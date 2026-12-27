---
layout: default
title: "Compiler Architecture — Mumei"
description: "Mumei compiler architecture, verification pipeline, HIR/MIR lowering, Z3 checking, LLVM emission, and proof certificate flow."
keywords: "mumei, compiler architecture, formal verification, Z3, LLVM, proof certificates"
mermaid: true
---

# 🏗️ Mumei Compiler Architecture

## C4 views

Three zoom levels: the ecosystem in context, its containers (repositories), and the components inside `mumei`.

### Level 1: System context

```mermaid
flowchart LR
  dev["<b>Developer or AI coding agent</b><br/>[Person]"]
  eco["<b>Mumei ecosystem</b><br/>[Software System]<br/>Checks code against contracts<br/>and issues evidence"]
  llm["<b>LLM provider</b><br/>[External System, optional]"]
  ci["<b>Consumer or CI</b><br/>[External System]<br/>Accepts or rejects evidence"]
  dev -- "existing code, specs, .mm" --> eco
  eco -- "counterexamples, certificates" --> dev
  eco -. "generation, repair" .-> llm
  eco -- "proof certificates" --> ci
  classDef person fill:#08427b,stroke:#073b6f,color:#fff
  classDef system fill:#1168bd,stroke:#0b4884,color:#fff
  classDef ext fill:#999999,stroke:#8a8a8a,color:#fff
  class dev person
  class eco system
  class llm,ci ext
```

### Level 2: Containers

```mermaid
%%{init: {"flowchart": {"wrappingWidth": 240}}}%%
flowchart TB
  dev["<b>Developer or AI coding agent</b><br/>[Person]"]
  subgraph eco["Mumei ecosystem [Software System]"]
    agent["<b>mumei-agent</b><br/>[Container: Python CLI, MCP]<br/>Proposes: audit, extract-spec, migrate, heal"]
    core["<b>mumei</b><br/>[Container: Rust CLI, Z3]<br/>Decides .mm contracts"]
    lean["<b>mumei-lean</b><br/>[Container: Python, Lean 4]<br/>Decides selected Z3 unknowns"]
    demo["<b>mumei-demo</b><br/>[Container: scenarios, benchmarks]<br/>Measures; never strengthens evidence"]
  end
  llm["<b>LLM provider</b><br/>[External System, optional]"]
  ci["<b>Consumer or CI</b><br/>[External System]<br/>verify-cert, claims"]
  dev -- "existing code or spec" --> agent
  dev -- ".mm contracts" --> core
  agent -- "candidate .mm" --> core
  agent -. "generation, repair" .-> llm
  core -- "unknown obligations" --> lean
  lean -- "lean_verified" --> core
  core -- "counterexample → heal" --> agent
  core -- "proof certificate" --> ci
  demo -. "measures" .-> core
  classDef person fill:#08427b,stroke:#073b6f,color:#fff
  classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
  classDef ext fill:#999999,stroke:#8a8a8a,color:#fff
  class dev person
  class agent,core,lean,demo container
  class llm,ci ext
  style eco fill:none,stroke:#444,stroke-dasharray:5 5
```

### Level 3: Components of `mumei`

```mermaid
%%{init: {"flowchart": {"wrappingWidth": 240}}}%%
flowchart TB
  user["<b>Developer, mumei-agent or CI</b><br/>[Person / Container]"]
  subgraph core["mumei [Container: Rust CLI, Z3]"]
    cli["<b>CLI commands</b><br/>[Component: src/commands]<br/>verify, build, verify-cert"]
    front["<b>Front end</b><br/>[Component: mumei-core]<br/>parse, resolve, monomorphize, lower to HIR"]
    verifier["<b>Verifier</b><br/>[Component: mumei-core, Z3]<br/>proves requires / ensures / effects"]
    cert["<b>Proof certificates</b><br/>[Component: mumei-core proof_cert]<br/>certificates, escalation bundles"]
    emit["<b>Emitters</b><br/>[Component: mumei-emit-*]<br/>LLVM IR, Rust, Python, JSON, proofbook"]
  end
  lean["<b>mumei-lean</b><br/>[Container: Python, Lean 4]"]
  user -- ".mm source" --> cli
  cli --> front --> verifier
  verifier -- "verified / counterexample / unknown" --> cert
  verifier -- "verified only" --> emit
  cert -- "unknown obligations" --> lean
  lean -- "lean_verified" --> cert
  cert -- "certificate or counterexample" --> user
  classDef person fill:#08427b,stroke:#073b6f,color:#fff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000
  classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
  class user person
  class cli,front,verifier,cert,emit component
  class lean container
  style core fill:none,stroke:#444,stroke-dasharray:5 5
```

## Pipeline

```
source.mm → parse → resolve → monomorphize → lower_to_hir → verify (Z3) → codegen (LLVM IR)
                                                    ↑                          ↑
                                      HIR: Expr/Stmt separation         lower_to_mir (Phase 4b)
                                      Resource Hierarchy Check           CFG-based MIR for
                                      Effect Containment Check           borrow checking (future)
                                      Async Safety Verification
                                      LinearityCtx wiring (Phase 4a)
```

## Workspace Structure (Phase 2)

The repository is a Cargo workspace with 3 library crates + 1 CLI binary:

| Crate | Role |
|---|---|
| `mumei-core` | Core library: parser, HIR, verification, MIR, emitter trait, resolver, manifest, registry, FFI |
| `mumei-emit-llvm` | LLVM IR emitter (`LlvmEmitter` + `codegen.rs`) |
| `mumei-emit-json` | Verified JSON metadata emitter (`VerifiedJsonEmitter`, `--emit verified-json`) |
| `mumei` (root) | CLI binary (`main.rs`, `lsp.rs`, `setup.rs`) |

## Project Structure

```text
mumei/
├── mumei-core/             # Core library: parser, HIR, verification, MIR, emitter trait
├── mumei-emit-llvm/        # LLVM IR emitter (LlvmEmitter + codegen)
├── mumei-emit-json/        # Verified JSON metadata emitter (VerifiedJsonEmitter)
├── mumei-emit-proofbook/   # Markdown proof-certificate emitter
├── mumei-emit-rust/        # Rust FFI binding emitter
├── mumei-emit-python/      # Python FFI binding emitter
├── mumei-ffi-tests/        # Generated Rust property tests for FFI contracts
├── src/                    # CLI binary (main.rs, lsp.rs, setup.rs)
├── std/                    # Standard library (.mm files)
├── runtime/                # C runtime library (mumei_runtime.c)
├── visualizer/             # std/ dependency graph generation scripts
├── scripts/                # Install script, utility scripts (install.sh, etc.)
├── benchmarks/             # Dafny-style and SV-COMP-style benchmarks
├── paper/                  # Technical paper
├── editors/vscode/         # VS Code extension (LSP client + counter-example decorations)
├── examples/               # Example programs
└── tests/                  # Integration tests (.mm files)
```

The complete top-level layout also includes `runtime/`, `visualizer/`,
`scripts/`, `benchmarks/`, and `paper/`.

## Source Files

| File | Role |
|---|---|
| `mumei-core/src/parser/` | Modular recursive descent parser with proper lexer |
| `mumei-core/src/parser/mod.rs` | Public API (`parse_module`, `parse_expression`, `parse_body_expr`, `parse_atom`, `tokenize`), `ParseContext` struct |
| `mumei-core/src/parser/token.rs` | `Token` enum (60+ variants), `SpannedToken` with line/col/len tracking |
| `mumei-core/src/parser/lexer.rs` | `Lexer` struct — converts source string to `Vec<SpannedToken>` with span info |
| `mumei-core/src/parser/ast.rs` | All AST type definitions (`Expr`, `Stmt`, `Item`, `Atom`, `StructDef`, `EnumDef`, etc.) |
| `mumei-core/src/parser/expr.rs` | Expression/statement parsing with Pratt parser (operator precedence via binding power table) |
| `mumei-core/src/parser/item.rs` | Top-level item parsing — fully migrated to recursive descent (no regex), `contract()` clause parsing for higher-order function parameters |
| `mumei-core/src/mir.rs` | MIR (Mid-level IR) definitions — CFG-based BasicBlocks, three-address code, basic HIR → MIR lowering |
| `mumei-core/src/mir_analysis.rs` | MIR dataflow analyses — liveness (backward), drop insertion, move analysis (forward), ConflictingMerge detection |
| `mumei-core/src/parser/pattern.rs` | Pattern parsing for match arms |
| `mumei-core/src/ast.rs` | `TypeRef`, `Monomorphizer` — generic type expansion engine |
| `mumei-core/src/resolver.rs` | Import resolution, circular detection, prelude auto-load, incremental build cache |
| `mumei-core/src/verification.rs` | Z3 verification, `ModuleEnv`, `LinearityCtx`, law expansion, equality propagation, resource hierarchy, BMC, async recursion depth, inductive invariant, trust boundary, `call_with_contract` (Phase B higher-order function verification) |
| `mumei-emit-llvm/src/codegen.rs` | LLVM IR generation — `resolve_return_type()`, Pattern Matrix, StructType, malloc/free, nested extract_value |
| `mumei-core/src/hir.rs` | HIR (High-level IR) definitions, AST → HIR lowering, `HirEffectSet` on `HirAtom`/`HirExpr::Call`/`HirExpr::Perform`. Stmt variants: `Let`, `Assign`, `ArrayStore` (`arr[i] = v` — lowers to Z3 `Array::store`), `While`, `Block`, `Acquire`, `Expr`. |
| `mumei-core/src/emitter.rs` | `Emitter` trait, `Artifact`, `ArtifactKind`, `EmitTarget`, `CHeaderEmitter` |
| `mumei-emit-llvm/src/lib.rs` | `LlvmEmitter` — wraps `codegen::compile()` |
| `mumei-emit-json/src/lib.rs` | `VerifiedJsonEmitter` — produces `.verified.json` metadata |
| `src/main.rs` | CLI orchestrator — `build`/`verify`/`check`/`init` with incremental cache, `dispatch_emit()` |

---


## Type System Notes

Type annotations include primitive scalar types (`i64`, `f64`, `bool`, `Str`), refined types registered in `ModuleEnv`, generic type references such as `Stack<i64>`, higher-order `atom_ref(...) -> ...` types, and polymorphic array types written as `[T]`. Array annotations preserve their element type through parsing and MIR inference: `[i64]` accesses produce `i64`, `[f64]` accesses produce `f64`, and `[bool]` accesses produce `bool`. Untyped legacy array accesses such as `arr[i]` still default to `i64` for backward compatibility with existing `std/list.mm` contracts and `forall(i, 0, n, arr[i] >= 0)` patterns.

During Z3 verification, array indices use `Int` sort and the array element sort is selected from the declared element type: `Int` for `[i64]`, `Real` for `[f64]` (or IEEE 754 `Float(11,53)` under the opt-in `--ieee754-f64` mode, see below), `Bool` for `[bool]`, and the `Seq`/`String` sort for `[Str]` (so `a[i] == "s"` and `a[i] = "s"` use the string theory). Nested arrays `[[T]]` are unsupported and fail closed: `verify_inner` rejects `[[T]]` in param/return types up front, the parser flags expression-level indexing leftovers (`a[i][j]`, `f()[0]`) as a syntax error, and `coerce_to_array_elem_sort` rejects stores into array-valued elements — the previous phantom-`Int` element encoding could wrong-verify, so no `[[T]]` is silently lowered.

#### Untyped array access diagnostics (`--warn-untyped-arrays` / `--strict-array-types`)

Because the `i64` fallback is silent, an array intended to hold `f64` or `bool`
values is still lowered to the `Int` element sort when its access is
unannotated, which can mask element-type mismatches. Two opt-in flags surface
this without changing the default behavior:

- `--warn-untyped-arrays` emits an `untyped_array_access` **warning** for every
  atom that accesses an array as `arr[i]` where `arr` lacks an explicit `[T]`
  element-type annotation (either it is not a parameter, or its annotation is
  not an array type). The `i64` fallback is still applied — this is diagnostic
  only.
- `--strict-array-types` escalates the same finding to an **error**, failing the
  atom. This is the opt-in strict mode intended to eventually require explicit
  element-type annotations; it is off by default so the `i64` fallback and the
  `std/list.mm` / `forall(i, 0, n, arr[i] >= 0)` idioms keep verifying unchanged.

Detection lives in `verification::untyped_array_access_diagnostic` /
`detect_untyped_array_accesses` (`mumei-core/src/verification/fragment.rs`),
wired through `src/commands/verify.rs` and rendered by
`collect_untyped_array_access_diagnostic` in `src/feedback.rs`, mirroring the
`--warn-fragment` diagnostic path. Explicitly annotated `[i64]`/`[f64]`/`[bool]`
arrays never trigger the diagnostic. See `tests/test_untyped_array_access.mm`
and `tests/test_untyped_array_access.rs`.

### `f64` Verification Sort: Real by default, IEEE 754 Float opt-in

By default, `f64` parameters and `f64` literals are encoded as Z3 `Real` sort (exact mathematical reals over ℚ), not Z3 `Float` sort (IEEE 754 binary64). This is a deliberate trade-off:

- **Pro**: `Real` is decidable in linear arithmetic, fast to solve, and supports the full set of arithmetic operators (`+`, `-`, `*`, `/`, comparisons) needed by current `f64` verification fixtures (e.g., `tests/test_verified_ffi.mm`).
- **Con**: Properties that depend on IEEE 754 semantics — rounding, subnormals, `NaN`/`Infinity`, the fact that `0.1 + 0.2 != 0.3` — are **not** modeled. Atoms that rely on IEEE 754 corner cases for correctness (e.g., bit-level reinterpretation, deterministic rounding) would verify successfully under `Real` but may misbehave at runtime.

By default, `f64` literals are converted to `Real` via `real_from_f64` (`mumei-core/src/verification/translator/z3_types.rs`), which interprets the Rust `to_string()` output as an exact decimal fraction (e.g., `0.1` → `1/10`). This intentionally diverges from IEEE 754: the literal `0.1` is treated as the rational ⅒, not as the IEEE 754 binary approximation `0x3FB999999999999A`.

#### Opt-in IEEE 754 mode (`--ieee754-f64`)

Passing `--ieee754-f64` to `mumei verify` switches `f64` to faithful IEEE 754 binary64 semantics (implemented in `mumei-core/src/verification/translator/`):

- `f64` parameters/`result` become Z3 `Float(11, 53)` (`Float::new_const`) instead of `Real::new_const`; `f64` literals become `Float::from_f64(ctx, value)`, preserving the exact binary64 bit pattern (`0.1` → `0x3FB999999999999A`).
- `f64` arithmetic (`+`, `-`, `*`, `/`) is lowered to the Z3 FP theory with the round-nearest-ties-to-even rounding mode (matching hardware `f64`); equality uses `fp.eq`. These are real FP operations, **not** approximated by fresh unconstrained constants.
- `[f64]` arrays use `Float(11, 53)` element sort (`ArrayElementSort::Float`).
- The `--ieee754-f64` flag participates in the incremental-verification cache key, so switching modes never reuses a stale result. The default (flag absent) keeps the `Real` encoding byte-for-byte, preserving decidability/speed for existing fixtures.

The differential fixture `tests/test_ieee754_f64.mm` (and integration test `tests/test_ieee754_f64.rs`) pins the behavior: `0.1 + 0.2 != 0.3` verifies **only** under `--ieee754-f64` and fails in the default `Real` mode, while ordinary `f64` contracts (`tests/test_verified_ffi.mm`, the `f64` cases in `tests/test_polymorphic_array.mm`) continue to verify in both modes.

The flag is threaded through atom contract verification (`requires`/`ensures`/`body`), inductive atom-invariant checking (`support/call_graph.rs::verify_atom_invariant`), trait law verification (`support/law_verification.rs::verify_impl_with_options`), refinement-type constraints (`translator/constraints.rs::apply_refinement_constraint`), and call-site symbolic results. Call-site return sorts are selected from the callee's declared `-> T` return type (falling back to the legacy "any `f64` parameter implies an `f64` return" heuristic only when the annotation is absent), so an `f64`-returning callee binds a `Real` result by default and a `Float(11,53)` result under `--ieee754-f64` — never an `Int` placeholder that silently drops `ensures` equalities.

**Known limitation**: the opt-in vacuity check (`verification/vacuity.rs`) and property-based concrete validation (`verification/property_based.rs`) still construct their `VCtx` with `ieee754_f64: false` and evaluate under the `Real` encoding regardless of the flag.

### `Str` Verification Sort: Z3 `String`/`Seq` theory

`Str` parameters and literals are represented with Z3's native `String`/`Seq`
sort during verification. The translator uses interpreted operations for
`len`, prefix/suffix checks, `contains`, `index_of`, `substr`, and `char_at`.

- **Pro**: Z3 decides native `str.len`, `prefixof`, `suffixof`, `contains`,
  `indexof`, `extract`, and `at` constraints directly. Content is not opaque:
  facts such as `len(a + b) == len(a) + len(b)` and prefix relationships need
  no user axioms.
- **Con**: Z3's string theory is not decidable in general. Unbounded length,
  concatenation, `indexof`, and `extract` can return `unknown`; such atoms
  become Lean escalation candidates rather than false passes. Keep contracts
  within length, prefix/suffix, contains, and bounded extract properties.
  Under `--bitvec-i64`, integer-valued string results (`len`, `index_of`) stay
  `Int`-sorted and are bridged to `BV(64)` at comparison time; mixed goals such
  as `len(substr(..)) == n` can return `unknown` and fail closed (see
  `tests/negative/test_str_builtins_bitvec_unknown.mm`). Neither `int2bv` on
  the length nor a fresh `BV(64)` tied by signed `bv2int` makes this decidable
  in Z3 4.14.

We deliberately do not encode strings as uninterpreted functions with
hand-written axioms or bounded-length bit-vectors. The former adds an axiom
soundness burden, while Z3's native string theory already covers the
standard-library needs.

---

## ModuleEnv

Zero global state. All definitions in one struct:

```rust
pub struct ModuleEnv {
    pub types: HashMap<String, RefinedType>,
    pub structs: HashMap<String, StructDef>,
    pub atoms: HashMap<String, Atom>,
    pub enums: HashMap<String, EnumDef>,
    pub traits: HashMap<String, TraitDef>,
    pub impls: Vec<ImplDef>,
    pub verified_cache: HashSet<String>,
    pub resources: HashMap<String, ResourceDef>,
    pub effects: HashMap<String, EffectDef>,
    pub effect_defs: HashMap<String, EffectDef>,       // Full registry with hierarchy
    pub path_id_map: HashMap<String, i64>,              // Symbolic String ID (hybrid approach)
    pub next_path_id: i64,
    pub prefix_ranges: HashMap<String, (i64, i64)>,     // Path prefix → ID range
    pub dependency_graph: HashMap<String, HashSet<String>>, // atom → callees
    pub reverse_deps: HashMap<String, HashSet<String>>,     // atom → callers
    pub security_policy: Option<SecurityPolicy>,            // Effect parameter constraints
}
```

---

## LinearityCtx (Ownership + Borrowing)

```rust
pub struct LinearityCtx {
    alive: HashMap<String, bool>,           // true=alive, false=consumed
    borrow_count: HashMap<String, usize>,   // 0=free, 1+=borrowed
    borrowers: HashMap<String, Vec<String>>,
    violations: Vec<String>,
}
```

**Errors detected:**
- `Double-free detected: 'x' has already been consumed`
- `Use-after-free detected: 'x' has been consumed`
- `Cannot consume 'x': currently borrowed by [y]`
- `Cannot consume ref parameter 'x'`
- `Cannot borrow 'x': it has already been consumed`

---

## Verification Steps (per atom)

0. Trust level check (trusted → skip, unverified → warn)
1a. Resource hierarchy verification (deadlock prevention)
1b. BMC resource safety (loop-internal acquire patterns)
1c. Async recursion depth check
1d. Atom invariant induction (base + preservation)
1e. Call graph cycle detection (indirect recursion)
1f. Effect containment verification
1g. Effect parameter constraint verification (constant folding)
1h. MIR-based move analysis (UseAfterMove, DoubleMove, ConflictingMerge → warnings)
1i. Temporal effect verification (stateful effects — forward dataflow state tracking + Z3 Int Sort conflict probes)
2. Quantifier constraints (`forall`/`exists`)
2b. Refinement type injection (params → Z3 symbolic variables)
2c. Struct field constraints (recursive for nested structs)
2d. Array length symbols (`len_<name> >= 0`)
2e. Linearity setup (`__alive_`/`__borrowed_` Z3 Bools)
2f. Effect allowed set injection (`__effect_allowed_*` Z3 Bools)
3. `requires` assertion + aliasing prevention
4. Body evaluation (`stmt_to_z3` / `expr_to_z3` — incl. Z3 String Sort for effect params)
5. `ensures` verification (negate + check Sat)
5b. Linearity finalization (consume marking + violation check)
6. Contradiction check (unsat core analysis)

---

## Law Verification (verify_impl)

1. Build method body map from `impl`
2. Build parameter name map from `trait` methods
3. For each law: `substitute_method_calls()` expands `add(a,b)` → `(a + b)`
4. Parse expanded expression and verify with Z3
5. If Sat (law violated): show counter-example with expanded form

---

## Incremental Build (Enhanced Verification Cache)

- **Cache file**: `.mumei/cache/verification_cache.json`
- **Entry format**: `VerificationCacheEntry { proof_hash, z3_version, result, dependencies, type_deps, timestamp }`
- **Proof hash**: `SHA256(name | requires | ensures | body_expr | consume | ref | effects | trust | callee signatures | type predicates)`
  - Includes transitive callee signatures (requires/ensures) — if a callee's contract changes, all callers are automatically re-verified
  - Includes type predicate content for refined type parameters
- **Cache hit** → skip Z3 verification, mark as verified
- **Cache miss** → re-verify, update cache on success
- **Failure** → remove from cache (force re-verify next time)
- **Migration**: Old `.mumei_build_cache` files are automatically migrated to the new format

## Proof Certificate Chain (P5-A)

Proof certificates (`.proof-cert.json`) provide a portable, cryptographically verifiable record of verification results:

- **Generation**: `generate_certificate()` in `proof_cert.rs` accepts `ModuleEnv` to populate extended fields
- **AtomCertificate** fields: `proof_hash` (from `compute_proof_hash()`), `dependencies` (from `dependency_graph`), `effects`, `requires`, `ensures`, `content_hash`, `status`
- **ProofCertificate** fields: `package_name`, `package_version`, `certificate_hash` (SHA-256 of serialized cert), `all_verified` (summary flag)
- **Verification**: `verify_certificate()` re-hashes source and compares against stored `content_hash` — reports "proven", "changed", or "unproven" per atom
- **CLI**: `mumei verify-cert <path>` loads and verifies a certificate; `--emit proof-cert` generates one during build
- **Import verification** (P5-C): `resolve_imports_recursive()` and `resolve_manifest_dependencies()` check `.proof-cert.json` for imported modules — proven atoms get `mark_verified()`, others get warnings (or hard errors with `--strict-imports`)
- See [`docs/PROOF_CERTIFICATE.md`](PROOF_CERTIFICATE.md) for full format specification

---

## FQN Resolution

- `math.add(x, y)` → `math::add` (automatic `.` → `::` conversion)
- Applied in both `expr_to_z3`/`stmt_to_z3` (verification) and `compile_hir_expr`/`compile_hir_stmt` (codegen)
- Resolver registers both `add` and `math::add` in ModuleEnv

---

## Nested Struct Resolution

`v.point.x` is resolved by:

1. `build_field_path()` → `["v", "point", "x"]`
2. Try env lookup: `__struct_v_point_x`, `v_point_x`
3. If not found: recursively evaluate inner expression
4. LLVM codegen: chain `extract_value` calls

---

## Ownership & Borrowing (Aliasing Prevention)

### Borrow Modes

| Modifier | Z3 Tracking | Semantics |
|---|---|---|
| (none) | `__alive_` Bool | Owned value. Can be consumed via `consume x;` |
| `ref` | `__borrowed_` Bool | Shared read-only reference. Multiple `ref` allowed simultaneously |
| `ref mut` | `__exclusive_` Bool | Exclusive mutable reference. No other `ref` or `ref mut` to same data |
| `consume` | `__alive_` → false | Ownership transfer. Use-after-free detected by LinearityCtx |

### Aliasing Prevention (Z3)

When `ref mut` exists, the verifier checks all other `ref`/`ref mut` params of the same type:

```
∀ p1, p2 ∈ params:
  p1.is_ref_mut ∧ p1.type == p2.type ∧ p1 ≠ p2
  → Z3.assert(p1 ≠ p2)  // if SAT (may be equal), report aliasing error
```

Example:
```mumei
// ✅ OK: different types
atom safe(ref mut x: i64, ref y: f64) ...

// ✅ OK: requires proves they are distinct
atom safe2(ref mut x: i64, ref y: i64)
requires: x != y;
...

// ❌ ERROR: ref mut x and ref y may alias (same type, no distinctness proof)
atom unsafe(ref mut x: i64, ref y: i64)
requires: true;
...
```

---

## Async/Await + Resource Hierarchy (Concurrency Safety)

### Design

Mumei treats concurrency safety as a **compile-time verification problem**.
Instead of relying on runtime deadlock detection, the compiler uses Z3 to
mathematically prove that resource acquisition order is safe.

### Resource Definition

```mumei
resource db_conn priority: 1 mode: exclusive;
resource cache   priority: 2 mode: shared;
```

Each resource has:
- **Priority**: Defines the acquisition order. Higher priority = acquired later.
- **Mode**: `exclusive` (write, no concurrent access) or `shared` (read-only, concurrent OK).

### Deadlock Prevention (Resource Hierarchy)

**Invariant**: If thread T holds resource L₁ and requests L₂, then `Priority(L₂) > Priority(L₁)`.

The verifier (`verify_resource_hierarchy`) encodes this as Z3 constraints:
1. For each pair of resources (rᵢ, rⱼ) where i < j in the declaration order
2. Assert `Priority(rⱼ) > Priority(rᵢ)`
3. If Z3 finds a counterexample (SAT), report a deadlock risk

### Data Race Prevention (Ownership Model)

Resources in `exclusive` mode enforce single-writer semantics:
- `HasAccess(Thread, Resource, Write)` → no other thread may access
- `HasAccess(Thread, Resource, Read)` → other threads may also read (shared mode)

### Syntax

```mumei
// Atom with resource declaration
atom transfer(amount: i64)
resources: [db_conn, cache];
requires: amount >= 0;
ensures: result >= 0;
body: {
    acquire db_conn {
        acquire cache {
            amount + 1
        }
    }
};

// Async atom
async atom fetch_data(id: i64)
requires: id >= 0;
ensures: result >= 0;
body: {
    let result = await get_remote(id);
    result
};
```

### Await Safety Verification

The `Expr::Await` handler performs two critical checks at each suspension point:

**1. Resource Held Across Await (Deadlock Prevention)**

If `await` is called inside an `acquire` block, the resource lock is held during
suspension — a classic deadlock pattern. The verifier scans `env` for any
`__resource_held_*` keys that are `true` and reports an error:

```
❌ Unsafe await: resource 'db_conn' is held across an await point.
   Hint: acquire db_conn { ... }; let val = await expr; // OK
   Bad:  acquire db_conn { let val = await expr; ... }  // deadlock risk
```

**2. Ownership Consistency Across Await**

Variables consumed (`__alive_` = false) before an `await` point are marked with
`__await_consumed_*` flags. This enables detection of use-after-free patterns
where a consumed variable is accessed after the coroutine resumes.

### Bounded Model Checking (BMC)

For loops containing `acquire` expressions, BMC unrolls the loop up to
`BMC_UNROLL_DEPTH` (default: 3) iterations and verifies resource ordering
at each step. This catches bugs like:

```mumei
// BMC detects: acquire order reversal across iterations
while cond invariant: true {
    acquire cache { acquire db { ... } }  // iteration N: cache → db
    // iteration N+1: cache → db (OK, same order each time)
}
```

BMC is a **complement** to loop invariants, not a replacement:
- Loop invariants provide **complete** proofs (∀ iterations)
- BMC provides **bounded** proofs (first N iterations only)
- If no invariant is provided, BMC acts as a safety net

### Trust Boundary (trusted / unverified)

External code that hasn't been verified by Mumei can be explicitly marked:

```mumei
// FFI wrapper: contract is trusted, body is not verified
trusted atom ffi_read(fd: i64)
requires: fd >= 0;
ensures: result >= 0;
body: fd;

// Legacy code: warning emitted, partial verification attempted
unverified atom legacy_process(x: i64)
requires: x >= 0;
ensures: result >= 0;
body: x + 1;

// Combination: async + trusted
async trusted atom fetch_external(url: i64)
requires: url >= 0;
ensures: result >= 0;
body: url;
```

Trust levels:
- **Verified** (default): Full Z3 verification of body, requires, ensures
- **Trusted**: Body verification skipped; contract (requires/ensures) assumed correct
- **Unverified**: Warning emitted; verification attempted only if contract is non-trivial

### Inductive Invariant Verification

For recursive async atoms, `invariant:` provides **complete** proofs (vs BMC's bounded proofs):

```mumei
async atom process(state: i64)
invariant: state >= 0;
requires: state >= 0;
ensures: result >= 0;
body: state + 1;
```

Z3 proof structure:
1. **Induction Base**: `requires(params) → invariant(params)`
2. **Preservation**: `invariant(params) ∧ requires(params) → invariant(body(params))`

This upgrades BMC's "no bugs in first N iterations" to "no bugs in **all** iterations".

### Call Graph Cycle Detection

Indirect recursion (A → B → A) is detected by DFS traversal of the call graph.
When a cycle is found, the verifier checks:
1. If `invariant:` is specified → inductive verification handles it (complete proof)
2. If `max_unroll:` is specified → BMC handles it (bounded proof)
3. Otherwise → warning emitted suggesting one of the above

### Taint Analysis

Values returned from `unverified` functions are marked with `__tainted_{call_id}`
in the Z3 environment. After body verification, `check_taint_propagation` scans
for tainted sources and warns if verification results depend on unverified code.

### Verification Steps (per atom)

0. `TrustLevel` check: skip/warn for trusted/unverified atoms
1. `verify_resource_hierarchy()`: Z3 checks priority ordering
1b. `verify_bmc_resource_safety()`: BMC for loop-internal acquire patterns (respects `max_unroll:`)
1c. `verify_async_recursion_depth()`: Recursive async call depth limit
1d. `verify_atom_invariant()`: Inductive invariant proof (base + preservation)
1e. `verify_call_graph_cycles()`: Indirect recursion detection via DFS
1f. `verify_effect_containment()`: Z3 proof of effect set inclusion
1f. `verify_effect_consistency()`: Effect inference + declared effects comparison (warning level)
1g. `verify_effect_params()`: Constant folding for literal paths + Z3 Int for variable paths
2. `expr_to_z3(Acquire)`: Tracks `__resource_held_{name}` as Z3 Bool
2b. `expr_to_z3(Perform)`: `EffectCtx` tracks usage + `SecurityPolicy` enforcement + Z3 containment check
3. `expr_to_z3(Await)`: Resource-held-across-await + ownership consistency checks
4. Body verification + **taint analysis** (`check_taint_propagation`)
5. Standard `verify()` pipeline continues (requires/ensures/linearity)

### Pipeline Extension

```
source.mm → parse → resolve → monomorphize → verify (Z3) → codegen (LLVM IR)
                                                 ↑
                                    Resource Hierarchy Check
                                    Effect Inference & Verification
                                    Effect Hierarchy Resolution
                                    Deadlock-Free Proof
                                    Data Race Prevention
```

### LLVM IR Codegen

| Construct | LLVM IR Output |
|---|---|
| `acquire r { body }` | `call i32 @pthread_mutex_lock(@__mumei_resource_r)` → body → `call i32 @pthread_mutex_unlock(@__mumei_resource_r)` |
| `task { body }` | Captures (i64 free vars) marshalled into a stack-allocated args struct; body emitted as a separate `__mumei_task_<atom>_<N>(i8*)→i8*` wrapper; parent emits `call i32 @pthread_create(&t, NULL, wrapper, &args)` then `call i32 @pthread_join(t, NULL)`; result read back from the args struct's tail slot. See [`compile_task_spawn`](../mumei-emit-llvm/src/codegen.rs). |
| `task_group:all { task { … }; … }` | All children are `pthread_create`'d first, then `pthread_join`'d in declaration order — children execute concurrently and `recv`/`send` rendezvous patterns inside the group don't deadlock. `task_group:any` is parsed but currently uses the same `:all`-style spawn-all-then-join-all — atomic completion-flag (cancel-the-rest) semantics are a follow-up. |
| `send(ch, v)` | `call void @__mumei_chan_send(i64 chan_id, i64 v)` into the runtime ([`runtime/mumei_runtime.c`](../runtime/mumei_runtime.c)) which performs the `pthread_mutex_lock` / `pthread_cond_broadcast` / unlock sequence. |
| `recv(ch)` | `call i64 @__mumei_chan_recv(i64 chan_id)` — the runtime performs a `pthread_cond_wait` loop until a value is ready. |
| `async { body }` | Synchronous compilation (future: `@llvm.coro.*` intrinsics) |
| `await expr` | Pass-through compilation (future: `@llvm.coro.suspend`) |

The `@__mumei_resource_{name}` global symbols are resolved at link time by the
Mumei runtime library or user-provided mutex instances. Since Z3 has proven the
acquisition order is deadlock-free, the runtime mutex only provides mutual
exclusion — not deadlock prevention.

---

## Effect System (Side-Effect Verification)

### Design

Mumei's Effect System allows developers to declare what side effects a function may
perform and uses Z3 to mathematically prove that no undeclared effects occur at
compile time. Atoms without an `effects:` annotation are treated as **Pure** (no
side effects allowed).

### Effect Definition

```mumei
// Basic effects
effect FileRead;
effect FileWrite;
effect Network;
effect Log;
effect Console;

// Composite effects (transitive inclusion)
effect IO includes: [FileRead, FileWrite, Console];
effect FullAccess includes: [IO, Network, Log];
```

Built-in effects are registered by `register_builtin_effects()` in `verification.rs`
and also defined in `std/effects.mm`.

### Atom Effect Annotation

```mumei
atom write_log(msg: i64)
effects: [Log, FileWrite];
requires: msg >= 0;
ensures: result >= 0;
body: {
    perform FileWrite.write(msg);
    perform Log.info(msg);
    msg
};

// Pure atom: no effects allowed
atom pure_add(a: i64, b: i64)
requires: true;
ensures: result == a + b;
body: a + b;
```

### Z3 Verification Model

The Effect System uses Z3 to prove the **effect containment** property:

```
ForAll e in UsedEffects(Body): e in AllowedEffects(Signature)
```

Z3 encoding:
1. For each known effect E, create a boolean `__effect_allowed_E`
2. Assert `__effect_allowed_E = true` for each E in the atom's declared effects (transitively expanded)
3. For each `perform E.op(...)` in the body, create `__effect_used_E = true`
4. Check that `(__effect_used_E AND NOT __effect_allowed_E)` is UNSAT for all E
5. If SAT, report the specific effect violation

### Effect Propagation

When atom A calls atom B, the verifier checks:

```
B.effects is subset of A.effects
```

If B requires effects not in A's allowed set, a propagation error is reported:

```
Effect propagation violation: atom 'log_only_caller' calls 'network_logger'
which requires [Network] effect, but 'log_only_caller' only declares [Log].
```

### EffectCtx

```rust
struct EffectCtx {
    allowed_effects: HashSet<String>,  // From atom's effects annotation (expanded)
    used_effects: HashSet<String>,     // From perform expressions in body
    violations: Vec<String>,           // Detected violations
}
```

### Verification Pipeline Integration

```
0. TrustLevel check
1. verify_resource_hierarchy()
1b-1e. (existing checks)
1f. verify_effect_containment() -- Z3 proof of effect set inclusion
2. expr_to_z3(Acquire): resource tracking
2b. expr_to_z3(Perform): effect usage tracking and verification
3-5. (existing pipeline continues)
```

### Code Generation

| Construct | LLVM IR Output |
|---|---|
| `perform Effect.op(args)` | `call i64 @__effect_Effect_op(args)` |

The `@__effect_{Effect}_{operation}` symbols are resolved at link time by the
runtime implementation of each effect.

### Error Reporting

Effect violations produce structured JSON in `report.json` (see [REPORT_SCHEMA.md](REPORT_SCHEMA.md)):

```json
{
    "status": "failed",
    "atom": "log_only",
    "violation_type": "effect_propagation_violation",
    "declared_effects": ["Log"],
    "required_effect": "Network",
    "suggested_fixes": ["Add [Network] to the effects declaration"],
    "reason": "Effect violation: atom 'log_only' declares [Log] but requires 'Network'"
}
```

### Effect Polymorphism

Mumei supports effect polymorphism through `<E: Effect>` type parameter bounds,
resolved via monomorphization (same mechanism as type polymorphism).

#### Syntax

```mumei
atom pipe<E: Effect>(f: atom_ref(i64) -> i64 with E)
    effects: [E];
    requires: true;
    ensures: true;
    body: call(f, 42);
```

#### Resolution Flow

```
1. Parser: atom pipe<E: Effect>(...) → type_params=["E"], where_bounds=[{E: Effect}]
2. Monomorphizer: pipe<FileWrite>(...) → type_map={E: FileWrite}
   - effects: [E] → effects: [FileWrite]
   - with E → with [FileWrite]
   - perform E.op → perform FileWrite.op
3. Verifier: verify pipe<FileWrite> as a concrete atom
   - verify_effect_containment: FileWrite ⊆ caller's effects
   - Z3: standard effect containment proof
```

#### Key Design Decision

Effect polymorphism is resolved at compile time through monomorphization, not through
Z3 quantifiers. This ensures:
- No runtime overhead (zero-cost abstraction)
- Predictable verification performance (no universal quantification)
- Consistent with mumei's existing generics system

### Z3 String Sort for Effect Parameters

Effect parameters (e.g., `FileRead(path: Str)`) support two verification strategies:

**Constant Folding** (Rust-side):
When the argument is a literal (e.g., `perform FileRead.read("/tmp/data.txt")`),
`check_constant_constraint()` evaluates the constraint directly in Rust with zero Z3 overhead.

**Z3 String Sort** (Symbolic):
When the argument is a variable (e.g., `perform FileRead.read(path)`),
the verifier creates a `z3::ast::String` variable and asserts the effect's constraint
as a Z3 String operation:

| Constraint | Z3 Operation |
|---|---|
| `starts_with(path, "/tmp/")` | `Z3String::prefix_of(prefix, path_z3)` |
| `ends_with(path, ".txt")` | `Z3String::suffix_of(suffix, path_z3)` |
| `contains(path, "data")` | `Z3String::contains(path_z3, substr)` |
| `not_contains(path, "..")` | `NOT Z3String::contains(path_z3, substr)` |

The `parse_constraint_to_z3_string()` function in `verification.rs` handles this mapping.

**Sort-aware Timeout**: When String Sort constraints are detected (via pre-scan of
effect definitions), the Z3 solver timeout is automatically doubled because String
Sort solving is significantly slower than Int Sort.

**Constraint Budget**: Each Z3 String constraint creation is tracked against the
per-atom constraint budget (default: 1000) to prevent solver explosion.

### Non-deterministic Effects and Replayability

`Random`, `Clock` and `ExternalInput` (`std/effects.mm`) mark atoms whose behaviour
depends on a source outside the program. `verification/support/replay.rs` isolates
those sources so that agent / distributed logic is replayable:

1. **Phase 1f-1 (replayability, after effect containment)** — for each declared
   non-deterministic leaf effect (composites and `parent:` children are resolved
   through `ModuleEnv::is_subeffect`), the atom must have a *witness* parameter
   (`seed` / `timestamp` / `input`, or `<witness>_suffix`) and every
   `perform <Effect>.<op>(args)` must receive the witness or a local
   transitively derived from it (`let s2 = seed + 1`, or the result of an earlier
   witnessed `perform`) in `args` (`support/replay.rs::verify_replayability`).
   Derivation is a *must* analysis: through operators, calls and aggregates any
   witness-carrying operand taints the result, but a value chosen by `if`/`match`
   is derived only from witnesses common to every branch (the condition /
   scrutinee contributes nothing), state after a branch or loop is the meet of
   all paths (loops iterate to a fixpoint), and a body that may run zero times,
   later or concurrently (lambda, async, task) is joined with the state before
   it: assignments inside it can drop a witness but never establish one
   (lambda parameters shadow the witness). An element store `a[i] = v` keeps
   only the witnesses common to the array and `v`. The
   walk covers nested expression forms (array/struct literals, indexing, field
   access, lambdas, match, async).
   The resolved roots and witness names are part of the proof-cache hash, so
   cached proofs from before this rule are invalidated for affected atoms. Violations produce a `Replayability violation`
   diagnostic and a `report.json` with `violation_type: "replayability"` and
   `failure_type: effect_not_allowed`.
2. **Z3 modelling** — `translator/expr.rs::nondeterministic_perform_result` encodes
   the perform result as an uninterpreted function `__nd___perform_<Effect>_<op>`
   of *all* its arguments (any Z3 sort; range `Int` or `BV(64)` under
   `bitvec_i64`), instead of a fresh constant; a zero-argument perform is a
   zero-arity function. The witness parameter is therefore universally quantified in
   `ensures` verification while equal arguments denote equal results, so the
   generation path is statically deterministic.
3. **Property-based testing** — `property_based.rs::bind_nondeterministic_sources`
   walks the translated body for every `__nd___perform_<Effect>_<op>(args)`
   application and pins each one to `replay_source_value(effect, op, args)`, a
   `DeterministicRng` value derived only from the effect/operation name and the
   model's concrete argument tuple (so two performs with different arguments are
   pinned independently). With a fixed `PropertyBasedTestConfig::seed`, generated inputs,
   source values and shrunk counterexamples are bit-for-bit reproducible.

Pure atoms never reach phase 1f-1: performing a non-deterministic source without
declaring it is rejected by effect containment (`__effect_allowed_*`).

### Stateful Effects (Temporal Effect Verification)

Mumei supports **stateful effects** — effects with defined states and transitions that
are verified at compile time. This enables temporal ordering verification (e.g., a file
must be opened before writing, and closed after use).

#### Syntax

```mumei
effect File
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Open;
    transition write: Open -> Open;
    transition read: Open -> Open;
    transition close: Open -> Closed;
```

#### Verification (Phase 1i)

The temporal effect verifier uses **forward dataflow analysis** on the MIR CFG:

1. **EffectStateMachine**: Built from `EffectDef` with states, transitions, and initial state
2. **Forward Dataflow**: Worklist algorithm tracks effect state at each basic block entry/exit
3. **Violation Detection**:
   - `InvalidPreState`: Operation performed in wrong state (e.g., write when Closed)
   - `ConflictingState`: Merge point has conflicting states from different branches (Z3 Int Sort probe: UNSAT → hard error, SAT → info, Unknown → warning)
   - `UnexpectedFinalState`: Function exits with effect in unexpected state

**Explosion Prevention**:
- State machine size limited to 8 states (`MAX_EFFECT_STATES`)
- Iteration limit: `block_count * max(state_machines_count, 10)`
- Abstract interpretation (Rust-side) before Z3 — Z3 reserved for ConflictingState cases
- Per-atom constraint budget applies to temporal Z3 constraints

#### Modular Verification (Implemented)

Atom-level `effect_pre` / `effect_post` contracts enable verifying atoms independently:
- Each atom declares required pre-state and guaranteed post-state for each stateful effect
- Callers verify against the callee's contract without analyzing the callee's body
- `effect_pre` overrides the initial state of corresponding state machines during verification
- `effect_post` is checked against the exit states of the atom's body; mismatch emits `UnexpectedFinalState`
- Syntax: `effect_pre: { File: Closed }; effect_post: { File: Open };`
- Default: empty `HashMap` (backward compatible with all existing atoms)
- **Validation**: Invalid state names produce hard errors; missing state machines emit warnings
- **Monomorphization**: Effect type variables in keys are substituted (e.g., `{ E: Closed }` → `{ FileWrite: Closed }`)
- **Cross-atom contract composition**: When an atom calls another atom with `effect_pre`/`effect_post`, the callee's pre-state is verified against the caller's current temporal state and the post-state is applied as the new current state
- **Trait method constraints**: `param_constraints` on trait methods (e.g., `div` requires divisor != 0) are injected into Z3 at call sites (guarded by `find_impl` to prevent false matches on user-defined atoms with the same name) and during law verification (scoped per-law inside `push`/`pop` with method-name filtering to prevent constraint leakage across laws)

### Standard Library

`std/effects.mm` defines the built-in effect hierarchy:
- **FileRead**, **FileWrite**, **Network**, **Log**, **Console** (basic effects)
- **IO** includes: FileRead, FileWrite, Console
- **FullAccess** includes: IO, Network, Log
