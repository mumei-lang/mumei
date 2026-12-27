## Unreleased

## [0.7.8]

### Verification and evidence

- **Scoped results and repair triage** (#3241, #3243–#3249): verification
  reports separate outcomes from their evidence limits. Structured
  `failure_triage` and bounded scalar repair suggestions are additive to
  the existing JSON; candidates that weaken the contract are marked for review.
  Opt-in `mumei verify --emit repro` exports replay artifacts for supported
  scalar counterexamples. A finite replay is not a proof.
- **Source semantics and correspondence** (#2511, #3053, #3069, #3121,
  #3134–#3139, #3216): versioned source profiles support canonical-contract
  binding and drift detection. The read-only refinement claim graph records
  scoped correspondence, external-checker outcomes, and object-bound runtime
  observations, with a per-edge trusted-base inventory. These records do not
  establish end-to-end correctness.
- **Fail-closed contract checks** (#3015, #3131, #3152, #3164, #3177):
  fail closed on malformed higher-order contracts, invalid temporal effect
  state machines, and unconditional no-return FFI calls. Detect signed
  division overflow with `--check-i64-overflow`.
- **Wider exact steps and hardware observation replay** (#2116): the
  independent-semantics exact slice (`x86_64_finite_simple_v2`) now also covers
  moves, extensions, `lea`, flag consumers, conditional branches and frame
  steps whose modeled successor was compared. `recheck-machine-tv
  --hardware-observation` replays register observations bound to the object
  against the reference, and `scripts/observe_hardware_steps.py` records them
  on an x86_64 Linux CPU. Verdicts only move from accepted to inconclusive.
- **Derived profile conformance** (#2114): the Machine-TV independent-semantics
  report now carries `profile_conformance` per function. Nondeterminism width
  and premise evidence are derived from the reference relation each instruction
  was checked against, and inclusion and narrow closure are judged per
  instruction family (finite ALU, memory access, branch, call boundary) over
  the instructions of that function. Verdicts and acceptance are unchanged.
- **Lean cross-check of the line-read classifier** (#2117): mumei-lean models
  the effect trace classifier and its world parameters in Lean, and
  `tests/effect_trace_cli.rs` replays the shared conformance corpus against the
  Rust checker. No checker behavior or verdict changes.
- **Link closure for independently built objects** (#2124):
  `mumei native-bundle build-unit` and `link-units` produce per-module objects
  with pinned interface records, and `accept-link` checks their type and
  contract coherence and a static loader model under
  `mumei.native-independent-units/v1`. Merged multifile reports and verifier
  verdicts are unchanged.
- **Wake debt accounting** (#2110): compiled programs can record channel and
  `task_group:any` wait events with `MUMEI_WAIT_TRACE`, and
  `wake_debt::reconcile_trace` accounts for each invocation. The model adds
  resource-lock and extern-call waits, and `classify_extern` lists the `std`
  HTTP backends that block without a cancellation wakeup. No verifier verdict
  changes. The embedded runtime source changed, so artifact rechecks of native
  bundles recorded with the earlier runtime report inconclusive.
- **Higher-order contract fail-closed handling**: callback contract parsing now
  rejects trailing or malformed expressions as inconclusive instead of
  accepting a truncated formula. Inspection rows use
  `mumei.higher-order-contract/v2` with `query_status`; malformed clauses are
  reported as unresolved, and baseline readers continue accepting v1 rows.
  Verifier policy version 98 invalidates verdicts affected by the stricter
  contract handling.

### Getting started

- **CLI and editor** (#3250, #3253): top-level CLI help groups existing
  commands by workflow. The language server exposes scoped status, a Failure
  Explainer CodeLens, and code actions for repair candidates.
- **Examples and CI** (#3251, #3252, #3255, #3257, #3258, #3260, #3261):
  the L0–L4 learning path leads to an adopter decision pack, shareable scalar
  examples, CI-checked tutorials and starter templates, and model
  interoperability guidance. The browser Playground shows recorded results;
  its optional local runner verifies edits.

## Earlier releases

### v0.7.7 release

- **Contract-checking soundness**: solver-backed checks now cover while-condition
  obligations, call contracts in match guards, indirect-call preconditions on
  the active path, effect constraints at perform sites, unconstrained effect
  perform signatures and domains, and misuse of custom effect perform results.
  Match coverage imports solver-backed call facts while confining those facts
  to the branch that made the call and suppressing duplicate perform state.
  Effect-constraint checks handle quoted string literals correctly, match
  guards use source-level binding and short-circuiting, and mixed-width
  arithmetic overflow uses the narrowest signed or unsigned machine-integer
  range that covers both operands. (#2131, #2279, #2280, #2283, #2307, #2309,
  #2334–#2339)
- **Parser and literal fidelity**: manifest dependency entries are parsed with
  the checked parser, floating-literal token spans use the source lexeme
  length, CR and NUL string escapes are decoded, and literal string
  containment is canonicalized. (#2282, #2303, #2305, #2333)
- **Higher-order contracts and effect traces**: higher-order contract transfer
  compares signature, clause-origin, effect, ownership, termination, and
  cancellation components before callee facts are imported. Effect trace
  checking now carries explicit world parameters. These checks do not infer
  transitive termination, cancellation, or resource behavior. (#2078, #2079,
  #2108, #2109, #2120)
- **Verification resource limits**: `mumei verify --verifier-resource-limit`
  opts into a per-query Z3 resource limit for normal verification, including
  specification checks and Unknown retries. Verification reports distinguish
  exhaustion and retry execution, with deterministic ladder and CLI edge-case
  coverage. (#2087, #2088, #2132, #2150)
- **Canonical contract inspection**: `mumei inspect-contract` exposes the
  elaborated contract consumed by the toolchain without running Z3 or writing
  proof evidence, including verification views, semantic mode, logic-fragment
  classification, warnings, and a canonical-contract representation hash. A
  read-only obligation-ID trial separates path identity from query identity
  for a small predicate subset. (#2019, #2059, #2091)
- **Source→HIR and transformation-edge evidence**: `mumei inspect-source-hir`
  checks the bounded `mumei.source-hir-pure-scalar/v1` representation
  correspondence profile without claiming semantic equivalence. The versioned
  transformation-edge vocabulary gives producer-disclosed edges a common
  projection with explicit failure mappings and consumer-recheck boundaries.
  (#2020, #2028, #2033, #2069, #2097)
- **Three-layer evidence outcome projection**: the v1.3 projection contract
  separates row/claim facts, artifact/lane execution facts, and consumer
  evaluation instead of flattening them into a single verdict. Mappings cover
  representative `verify`, `verify-cert`, audit, migration, Lean bridge, and
  evidence-matrix states; malformed, missing, unsupported, stale, trusted, and
  operationally failed evidence remains distinct and is not promoted to
  implementation correctness or a defect verdict. (#1826, #2036, #2038, #2041,
  #2043)
- **Assurance classification and structural termination**: proof certificates
  can carry `mumei.assurance-classification/v2` metadata for partial
  correctness, termination, progress, vacuity, cover reachability, and
  resource/panic boundaries. Claim Book's additive upper summary projects
  source-contract assurance and scoped transformation cells without changing
  grades, gates, verdicts, or exit codes. Positive structural termination
  evidence is limited to the schema-versioned loop-free static call-DAG subset;
  trusted and assumed boundaries remain explicit. (#2021, #2022, #2027, #2029,
  #2035)
- **Runtime option provenance**: the option taxonomy, static surface mapping,
  and runtime effective-configuration schema record provenance, resolution,
  applicability, and secret-handling state.
  `mumei verify-cert --runtime-policy` can require additive runtime provenance
  facts to match a closed exact-match policy. (#2046, #2048–#2050)
- **Evidence-generation pins**: new certificates can record
  `mumei.evidence-generation/v1` metadata for the integer model, floating-point
  model, fixed-width overflow checking, and vacuity checking used to generate
  each atom's evidence. `mumei verify-cert --evidence-pin` compares that
  recorded metadata against exact or minimum-strength expectations. Missing or
  unsupported generation metadata remains unknown-generation evidence and fails
  closed when a pin is supplied; the comparison never re-runs the solver or
  overrides proof, integrity, freshness, toolchain, or verdict failures.
  (#2042)
- **Certificate and claim trust surfaces**: certificate validation now has
  typed verdict authority, explicit acceptance paths, and a dependency
  allowlist gate. External check claims can be compared by freshness inputs
  without rerunning the check, extern axioms are inventoried separately from
  trusted atoms, and `mumei claims --require-dual-checker` adds an opt-in
  dual-checker release gate. These surfaces record or compare evidence; they
  do not authenticate producers or broaden default admission. (#2053, #2073,
  #2075, #2093, #2115, #2121, #2128)
- **Native artifact evidence**: Machine-TV consumer rechecks cover static ABI
  and runtime assumptions for pinned bundles, the exact-step profile separates
  replay, reachability, and hardware observation, and
  `mumei native-bundle accept-link` reports bounded semantic closure for a
  pinned multifile native link. Profile-conformance fixtures make scope
  inclusion, step preservation, nondeterminism width, premise evidence, and
  narrow closure explicit before any subset-sufficiency claim. The link check
  compares archived inputs, effect/capability providers, undefined-symbol
  surfaces, and object-to-executable correspondence; default object acceptance
  is unchanged.
  (#2014, #2051, #2077, #2080, #2081, #2105, #2113, #2122)
- **Environment and extern boundaries**: added a minimal environment premise
  ledger, an extern memory-footprint schema and validator, and deterministic
  checking of finite effect-event traces through
  `mumei evidence check-effect-trace`. Missing runtime observation never
  promotes an effect trace to checked. (#2031, #2065, #2084, #2099)
- **Concurrency and runtime checking**: wake debt and release liveness are
  accounted per wait, any-group task children can carry per-exit
  postconditions, unchecked channel receives in cancellable tasks are warned,
  and deterministic scheduler/runtime mutation tests cover the runtime model.
  (#2054, #2066, #2071, #2076, #2090, #2098, #2103, #2111)
- **Evidence integrity and cache validation**: loaded evidence is compared
  against regenerated artifacts while excluding generation timestamps only
  where documented. Proof-store operation sequences are model-tested, cache
  reuse and invalidation across edits and undo are covered, query-cache use is
  compared against non-cache verification, non-vacuity controls were added,
  and an isolated verifier fault campaign runs in scheduled CI. (#2056, #2064,
  #2068, #2070, #2072, #2074, #2086, #2096, #2100, #2101, #2104, #2112)
- **Documentation, diagnostics, and CI operations**: added the cross-repo
  adoption guide and option matrix, inventories of verifier acceptance paths
  and string-reinterpretation routes, a three-stage standard-handle audit, a
  deterministic cost report in phase artifacts, and documentation for artifact
  identity and link-time closure.
  Native-bundle proof certificates no longer carry solver end timestamps.
  Core CI separates slow Machine-TV tests into a parallel lane, shares FFI
  build work, caches dependencies, and bounds the aggregate job with a
  timeout. (#1821, #2055, #2060, #2061, #2083, #2085, #2089, #2092, #2094,
  #2095, #2129, #2224, #2278)
- **Certificate integrity rechecks**: `mumei verify-cert` no longer reports
  `All verified: true` when artifact integrity cannot be established because
  `certificate_hash` is absent or cannot be compared across mumei versions.
  `--strict` exits non-zero for either integrity-unestablished case. Without
  `--strict` those cases remain warnings, while a same-version hash mismatch
  is still treated as tampering and exits non-zero.
- **Verifier policy**: verifier policy 95 invalidates cached results produced
  under earlier policies.
- **Version and installation examples**: aligned the released crates and
  version-pinned install examples with `v0.7.7`.

### v0.7.6 release

- **Parser fail-closed behavior**: the checked parser now reports a parse
  error when a `//` line comment swallows a clause's terminating `;`, instead
  of absorbing the next clause. (#1777)
- **Verification honesty**: unsupported contract clauses that are skipped
  during proof now make their atom `unverifiable` rather than successful, in
  both default and strict profiles. In default mode, atoms that would pass
  only by relying on an import or implicit prelude contract without accepted
  certificate evidence are also `unverifiable`; strict import checking rejects
  them as input errors instead. `mumei publish` aborts when a proof relies on
  such a dependency. Shared import dependency resolution was corrected so
  these checks follow the actual dependency closure. (#1781, #1794, #1809,
  #1811)
- **No silent success on unchecked obligations**: project-cache reuse now
  preserves `trusted` and `unverified` verdicts and unchecked-cover warnings.
  Cross-file session protocols beyond their analysis bounds, executed `cover`
  queries that return solver Unknown, and temporal effect merge probes skipped
  at their complexity budget now make the run `inconclusive` (exit `3`) unless
  a stronger outcome applies. Top-level JSON status now describes the whole
  run consistently with `exit_code`. Verifier policy 78 invalidates cached
  results produced under earlier policies. (#1800, #1801, #1804, #1806, #1812)
- **Import certificate trust completeness**: uncertified import dependencies
  hidden in refined-type constraints, struct field constraints, struct
  invariants, and enum payload types now make the dependent atom
  `unverifiable` instead of successful. The import resolver also accepts the default
  `<source>.proof.json` written by `mumei verify --proof-cert` after the
  established directory-level certificate paths. Malformed certificate parse
  diagnostics report the error position without echoing artifact content.
  Verifier policy 79 invalidates cached results produced under earlier
  policies. (#1815)
- **Structured diagnostics**: name-resolution and encoding failures are now
  classified as `encoding_error` instead of postcondition violations.
  Structured feedback adds a normalized `outcome_class` field and a
  `raw_reason` field across the CLI, MCP, and related producers, without
  replacing the existing status fields. The new [diagnostic fix
  catalog](DIAGNOSTIC_FIX_CATALOG.md) provides verified broken/fixed examples
  by outcome class. (#1786, #1791, #1805)
- **Contract erosion as a review surface**: `mumei erosion` now checks
  candidate specification health (`requires_unsat`, `ensures_unsat`, and
  opt-in mutation-based vacuity), classifies removed termination measures and
  measure changes that cannot be shown to be non-weakening, reports independent
  findings for an atom instead of stopping at the first mismatch, and attaches
  stable `reason_code`/`next_check` fields to inconclusive findings.
  `--format markdown` emits a self-contained PR review report, and the GitHub
  Actions template compares exact base/head revisions. Reports bind the
  SHA-256 digests of the exact baseline and candidate input bytes. (#1790,
  #1792, #1795, #1796, #1802)
- **Trust-boundary inventory and approval gate**: the `--trust-inventory`
  option on `mumei claims` summarizes trusted atoms, assumed clauses,
  extern/FFI functions, verification skips, and Lean kernel axioms by module,
  including transitively dependent atoms. `--trust-baseline` and
  `--trust-approvals` reject additions that lack an exact reviewed approval
  record; the standard library gate uses the same mechanism. Approvals do not
  change proof status or claim grades. (#1789, #1793)
- **Evidence toolchain binding**: source proof certificates can record the
  Core build identity and the SHA-256 digest of the observed standard-library
  tree. `mumei verify-cert --toolchain-pin` compares the fields specified in
  an expected pin file exactly against the recorded values. This is
  recorded-vs-expected consistency checking, not publisher authentication.
  (#1797, #1803)
- **Source-to-machine evidence visibility**: the `chain-coverage` subcommand
  of `mumei native-bundle` produces a per-atom matrix over pinned source
  certificates, compiler-local HIR/MIR fingerprints, LLVM-TV, Machine-TV,
  independent-semantics, and native-acceptance evidence. It summarizes
  existing pinned reports without running additional checks; a verified cell
  means only that cell's scoped claim. Claim Books can reference the matrix by
  digest. The one-shot bounded-sum IR-to-machine composition experiment was
  recorded as no-go, so that composition is not enabled. (#1807, #1808)
- **Contract patterns and verifier documentation**: the
  [Spec Guide](SPEC_GUIDE.md#contract-patterns) now covers bounds, arrays,
  aggregation, and effects, with verified `.mm` examples and synchronization
  tests. The verifier specification documents skip, trust, and proof-reuse
  behavior. (#1778, #1787)
- **Version and installation examples**: aligned the released crates and
  version-pinned install examples with `v0.7.6`.

### v0.7.5 release

- **Machine-TV independent double-check**: connected LLVM 17 instruction
  decoding to the independent semantics checker. Opt in with
  `recheck-machine-tv --independent-semantics advisory` or
  `recheck-machine-tv --independent-semantics required`. The checked subset
  now includes selected flag-producing arithmetic and branches, SIB
  addressing, entry wrappers,
  frame/call/return boundaries, division and carry chains, and SysV INTEGER
  incoming stack-argument reads. The independent double-check remains disabled
  by default. (#1715, #1716, #1719, #1725–#1728)
- **Machine-TV array reads and cache compatibility**: the independent checker
  now matches the lifter's copy-transparent array binding. Machine-TV also
  recognizes aligned array element addresses composed through `leaq` when
  their symbolic term has the supported shape. Regression witnesses cover
  byte-address fallback and frame-store/input-memory separation. Verifier
  policy 68 invalidates cached results under policy 67. General byte-granular
  aliasing and caller-memory writes remain outside the admitted subset.
  (#1738–#1740)
- **Bounded return-buffer stores**: added independent checking for exact-cover
  qword stores in the bounded F0 callee-side `sret` result lane and admitted a
  narrow F0-A0 exact-right-zero add/sub canonicalization in that lane. Added
  runtime-evidence validation, controlled-adapter measurements, and a
  digest-pinned cohort scan for admission provenance. This does not enable
  arbitrary caller-memory stores or admit `PY02-D05`.
  (#1729, #1730, #1732, #1734–#1737)
- **Native object acceptance compatibility**: corrected the descriptor's
  register-convention wording for modeled memory-class returns. The schema
  version and evidence fingerprint inputs did not change, but affected saved
  descriptors fail exact replay; regenerate them and any detached signatures
  over their bytes. (#1733)
- **Opt-in native verification**: added an experimental profile for a
  single writable caller-memory loan, with independent checks of the
  compiled write footprint. Added a separate opt-in for CompositeV30
  bounded sum aggregates, including the pinned PY02-D05 case. Neither
  profile broadens the default path. (#1755–#1756, #1758–#1760, #1762–#1763)
- **Release artifact authenticity**: the release workflow is configured to
  publish `SHA256SUMS.txt` and attest build provenance for the archives and
  the checksum manifest. Before publishing from a tag, it requires an
  annotated SSH-signed tag verified against the maintainer allowlist on
  `main`, a matching Cargo version, and a tagged commit on `main`. The
  [consumer verification guide](RELEASE_VERIFICATION.md) explains how to
  verify all three checks. (#1717, #1718, #1731)
- **Specification Refinement design**: documented the closed loop from
  counterexamples and other verification feedback to proposed spec changes
  and re-verification. The design keeps provisional automation separate from
  human approval and requires guards against weakening. (#1714)
- **Version and installation examples**: aligned the released crates and
  version-pinned install examples with `v0.7.5`.

### v0.7.4 release

- **Machine translation validation**: added scaled-index (SIB) input-memory
  addressing support and fixed decoding of scale-1 operands that omit the
  explicit scale. Expanded independent replay checks for admitted scalar forms
  and added test-only oracles for bounded loops and memory effects. These
  checks do not enable general caller-memory lifting.
- **Verification evidence**: added optional edge classification and external
  witness bindings to evidence descriptors, optional composition edge
  declarations to native bundle records, and SMT encoding disclosure to
  escalation bundles. Automatic emission of composition declarations remains
  disabled.
- **Certificate and execution-log checks**: record verifier policy versions in
  new proof certificates and warn on generation mismatches. Execution-log
  chain verification now checks that declared times are nondecreasing.
  Verifier policy 67 invalidates cached results for the verification changes
  since v0.7.3, including the updated Lean lemma hash used to check whether
  certificates are current.
- **Build and distribution**: committed `Cargo.lock` for locked CI and release
  builds, added a CI check for unregistered Python test files, and made missing
  or inaccessible Homebrew credentials a warning rather than a release
  failure. When the tap update is skipped, use the GitHub Release artifacts.
- **Version and installation examples**: aligned the released crates and
  version-pinned install examples with `v0.7.4`.

### 2026-11-27: v0.7.1 hotfix release

- **Workspace and member crate versions**: bumped versions from `0.7.0` to
  `0.7.1` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Cross-platform release packaging**: fixed the Windows bundled-Z3 linker
  helper visibility and use target-dependent `c_char` in LLVM translation
  validation so the Windows and aarch64 release asset builds compile.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.7.1`, along with the Homebrew formula template and
  `install.sh` help examples.

### 2026-11-27: v0.7.0 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.23` to
  `0.7.0` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.7.0`, along with the Homebrew formula template and
  `install.sh` help examples.
- Release ships the verifier, evidence, CLI, documentation, and proof-store
  changes listed below.

### v0.7.0: preserve explicit comparison grouping

- Expression parsing now retains explicit parenthesis boundaries while
  normalizing comparison chains. `(a == b) == c` keeps its boolean-operand
  meaning, while independent flat chains elsewhere in the same expression are
  still normalized locally. Nested comparisons in duplicated middle chain
  operands are rejected before expansion by fail-closed parsing, and ordinary
  contract lowering treats that rejection as an unverified clause rather than
  proving a different left-associative proposition. Quantifier bounds and
  conditions use the same checked parsing instead of accepting nested
  middle-chain shapes rejected elsewhere; one trailing argument separator
  comma remains valid, and reconstructed call-site preconditions use the
  same closed parser. `VERIFIER_POLICY_VERSION`
  is bumped 43 → 44 so cached verdicts are re-derived.

### v0.7.0: reject calls with later-argument array mutations

- Calls are rejected when evaluation of a later argument may mutate an array
  root already passed by an earlier argument. This keeps verifier behavior
  consistent with shared runtime array buffers. `VERIFIER_POLICY_VERSION` is
  bumped 32 → 33 so cached verdicts are re-derived.

### v0.7.0: reject within-struct flattened projection path collisions

- Atom verification rejects structs whose distinct field chains flatten to the
  same projection name, including collisions inside nested structs and enum
  payloads. `VERIFIER_POLICY_VERSION` is bumped 26 → 27 so cached verdicts are
  re-derived.

### v0.7.0: root-keyed struct-field array lengths

- Array lengths now follow their tracked Z3 array roots, so distinct struct
  fields cannot share a length while aliases preserve the source length.
  Unresolvable branch lengths use fresh nonnegative symbols.
  `VERIFIER_POLICY_VERSION` is bumped 25 → 26 so cached verdicts are
  re-derived.

### v0.7.0: keep array types out of struct projection slots

- Array types and aliases resolving to arrays are no longer treated as struct
  bindings when checking projected field slots. `VERIFIER_POLICY_VERSION` is
  bumped 24 → 25 so cached verdicts are re-derived.

### v0.7.0: struct parameter projection-slot collisions

- Reject atom parameters whose names or projected struct fields collide with
  another struct parameter's field slots. `VERIFIER_POLICY_VERSION` is bumped
  23 → 24 so cached verdicts are re-derived.

### v0.7.0: struct-valued direct enum payload reads

- Named struct payloads and nested struct fields can be read as values, aliased
  with `let`, and passed to calls when every owning enum tag is proven. The
  materialized handles preserve declared struct types and reuse payload
  selectors; they do not re-assume or re-check struct invariants. Solverless
  contracts, unproven tags, arrays and recursive shapes remain conservative.

### v0.7.0: nested struct aliases after loop havoc

- Loop havoc now registers nested field projections under fresh struct handles,
  preserving invariant-backed reads through aliases such as
  `let inner = q.inner; inner.x`. `VERIFIER_POLICY_VERSION` is bumped 22 → 23
  so cached verdicts are re-derived.

### v0.7.0: direct enum payload reads

- Finite enums now model direct reads from uniquely owned named payloads when
  the owning variant is proven by the current path, including reads through
  enum-valued struct fields and scalar leaves of struct payloads. Unproven tags,
  positional payloads, ambiguous owners and unknown fields retain the existing
  conservative behavior.

### v0.7.0: deep writes through enum-valued slots

- Added deep writes through enum payloads and struct fields that contain
  enums, such as `o.c.port = value` and `b.e.port = value`. Every owning tag
  must be proven; nested struct obligations and invariants are reused, and
  LLVM lowering rejects union-widened payload slots. Recursive/array paths
  remain fail-closed, and composite translation validation does not admit the
  new writes.

### v0.7.0: deep writes through named enum struct payloads

- Added leaf-wise updates such as `e.p.inner.x = value` for a uniquely owned,
  named enum payload whose declared type is a struct. The verifier requires
  the owning variant tag and reuses struct field refinement, `where` and
  invariant checks; the LLVM emitter rebuilds the nested aggregates while
  preserving siblings. Positional, scalar and ambiguous payload paths remain
  fail-closed, and composite translation validation does not admit this form.

### v0.7.0: Core evidence-check acceptance representation check

- Added `mumei evidence check-attempt-acceptance <input> | --stdin [--json]`
  to validate the closed representation and producer consistency of
  `mumei.evidence-check-acceptance/v1`. The recorded `accepted` field is not
  Core Evidence acceptance; candidate matching is not rechecked and no Core
  check or grade promotion is performed.

### v0.7.0: Core adapter-manifest representation check

- Added `mumei evidence check-adapter <input> | --stdin [--json]` to validate
  the full static representation of `mumei.verifier-adapter/v1`, including
  manifest-declared attempt argv, stdin, verdict markers and memory bounds.
  This performs no adapter execution, command-safety assessment, host-policy
  evaluation, resource enforcement or grade promotion.

### v0.7.0: Core attempt-schedule representation check

- `mumei evidence check-schedule <input> | --stdin [--json]` validates the
  static shape and consistency of `mumei.attempt-schedule/v1`. Its optional
  per-attempt `enforcement` object is checked for exactly the keys
  `environment`, `network`, `filesystem_write`, `filesystem_read`,
  `process_spawn` and `memory_bound_mb`; shape only, not attestation. It is
  the agent's self-reported effective dispatch boundary, not Evidence or a
  resource-enforcement attestation. Legacy schedules may omit it. Core does
  not execute adapters, establish that an adapter's
  self-reported outcome is true, attest manifest-declared resource bounds,
  re-judge embedded evidence acceptance or promote a grade.

### v0.7.0: integer `/` truncates toward zero

- The verifier's int model now divides like the emitted `sdiv` (and
  like Go/Rust/LLVM): `-7 / 2 == -3`, where it previously proved the
  Euclidean answer `-4`. `%` was already truncating, so `/` and `%`
  again pair on one quotient and `(a / b) * b + a % b == a` holds for
  every nonzero divisor. Clauses proved against Euclidean division on
  negative dividends are now refuted; the proof-cache policy version
  invalidates earlier verdicts.
- Generated Python and Rust contract wrappers emit truncating
  division (a `divmod` correction in Python, plain `/` in Rust) so a
  clause verified by `mumei verify` checks the same value at runtime
  on inputs where the runtime division is defined — Rust's `/` still
  rejects `i64::MIN / -1`, which the unbounded int model admits.

### v0.7.0: `--check-i64-overflow`

- New opt-in `mumei verify --check-i64-overflow`. It keeps the default `Int`
  encoding but rejects a body `+`, `-` or `*` whose `i64` operands can give a
  result outside the `i64` range, where compiled Go, Rust or LLVM code would
  wrap or panic. Contracts keep unbounded arithmetic. The flag is part of the
  proof cache key; default verification and certificates are unchanged.
- An operation on a `u64`, `u32`, `u16`, `u8`, `i32`, `i16` or `i8` parameter
  (or a `let` computed from one) is checked against that type's range
  instead of `i64`.

### v0.7.0: ordering binds tighter than equality

- `<`, `<=`, `>` and `>=` now bind tighter than `==` and `!=`, as in C, Go,
  Java and TypeScript. `ensures: result == a >= b;` is `result == (a >= b)`;
  before, the comparison-chain normalizer read it as
  `result == a && a >= b` and rejected it with `Expected bool for ==`.
  Chains within one level are unchanged (`0 <= i < n`, `a == b == c`).

### v0.7.0: zero divisors in contracts

- Integer and `f64` divisions (`/`, `%`) inside `requires`, `ensures` and
  invariants are now checked for a possibly-zero divisor, as body divisions
  already were. Before, `requires: a / b > 0` left `b == 0` unconstrained, so
  any `ensures` could verify. Guards from `=>`, `&&`, `||` and `if` still
  apply, so `b != 0 => a / b > 0` is accepted. `--bitvec-i64` already did this.

### v0.7.0: f64 division by zero

- `f64` division now reports a possibly-zero divisor, like integer division.
  Over Z3 reals `x / 0.0` is unconstrained, so before this an unchecked zero
  divisor could make any `ensures` hold. The check uses the enclosing branch
  guards. The opt-in `--ieee754-f64` mode is unchanged: there `x / 0.0` is
  modelled as infinity or NaN, as on hardware.

### v0.7.0: prefix `!` and `-` bind field access

- `!r.ok` now parses as `!(r.ok)` and `-p.x` as `-(p.x)`. Before, the prefix
  applied to `r` alone and the field was read from the result, so
  `ensures: !result.ok => ...` was skipped as an unsupported clause and
  `-p.x` read a field of `0 - p`. Infix operators still bind looser than the
  prefix (`!a.ok && b` is `(!a.ok) && b`).

### v0.7.0: remainder operator

- Added the `%` operator for integers. It truncates toward zero like Rust, Go,
  C, TypeScript and Solidity (the result takes the dividend's sign), not like
  Python's floored `%`. A possibly-zero divisor is reported like division, and
  `--bitvec-i64` also rejects `i64::MIN % -1`. Native code uses LLVM `srem`.
  Host contract checks and runtime monitors leave clauses with `%` unchecked.

### v0.7.0: guarded array bounds checks

- Array reads and stores now check their bounds under the enclosing `if`/`else`
  and `&&`/`||` guards, so `if n >= 4 { a[3] }` with `len(a) == n` verifies
  instead of reporting a potential out-of-bounds access. Guards still apply
  only inside their branch.

### v0.7.0: naming convention

- Documented CLI flag and environment-variable naming rules and added tests
  that grandfather existing names without renaming them.
- Clarify in NAMING.md that deprecated names are removed only at 1.0 (or a later major release); adding an alias can happen any time.

### v0.7.0: effective configuration report

- Added `mumei config` to report the manifest verify profile and registered
  environment variables, with text and JSON output.
- Values of variables classified as sensitive in the registry are never
  printed, only whether they are set. URLs are shown without credentials,
  query, or fragment; `--all` includes unset variables.

### v0.7.0: grouped verify help options

- Grouped `mumei verify --help` options into headings and rendered those groups
  in the generated CLI reference.

### v0.7.0: verify profiles

- Added opt-in `strict` and `audit` profiles for `mumei verify`, configurable
  through `--profile` or `[verify].profile` in `mumei.toml`.
- CLI profiles take precedence over manifest profiles and only add checks;
  explicit flags are never disabled.

### v0.7.0: generated CLI and environment references

- Added generated references for visible CLI options and environment variables.
- Regenerate with `MUMEI_UPDATE_REFERENCE_DOCS=1 cargo test --bin mumei reference_docs`; `core-tests` fails when the references drift.

### v0.7.0: Lean evidence in the reusable gate

- The reusable Claim Book and Charter gate can accept current Lean evidence
  and per-source certificates upgraded by mumei-lean for G5 checks. Fresh
  verification still runs, and a stale supplied certificate keeps only the G0
  grade (G2 with supporting observations).

### v0.7.0: Lean dual check and G5

- Added separate Lean dual-check certificate metadata and opted-in G5
  (`dual-sealed`) Claim Book evidence for Z3-unsat obligations with a current
  Lean proof and an explicitly passed axiom audit.

### v0.7.0: reusable Claim Book and Charter CI gate

- Added a reusable GitHub Actions workflow for Claim Book grade and Charter
  gates, with per-source reports, job summaries, and uploaded artifacts.
- Added a self-test workflow and fixture for the Charter-enabled gate.

### v0.7.0: preserve the installer on GitHub Pages

- Jekyll deployments now include `scripts/install.sh`, and releases trigger a
  Jekyll redeployment instead of replacing the documentation site.
- Releases now wait for the dispatched Jekyll deployment and fail if it fails
  or `install.sh` is not reachable afterwards.

### v0.7.0: observation-backed Claim Book G2

- Added `mumei claims --observations` to attach current test-harvest verdicts
  to claims and lift eligible G0 claims to G2 (`observed`).
- G3 remains reserved until a bounded-proof evidence source exists; controls
  remain orthogonal to Claim Book grades.

### v0.7.0: effect-definition dependency freshness

- Dependency hashes now include referenced effect definitions as
  `effect:<name>`, including their `parent` and `includes` closure; older
  certificates without those keys are reported as `dependency_unchecked`.
- `verify-cert` exits successfully for dependency drift in non-strict mode;
  `--strict` rejects changed or unchecked dependencies.

### v0.7.0: proof-store owner check

- On Unix, proof-store directories and entry files must be owned by the current effective user; foreign-owned paths are ignored with a warning.
- Foreign-owned entries are not reused, and opening or recording in a foreign-owned store fails with permission denied.

### 2026-10-29: v0.6.23 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.22` to
  `0.6.23` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.23`, along with the Homebrew formula template and
  `install.sh` help examples.
- Release ships certificate format 1.1 (`dependency_hashes`) and the opt-in
  local proof store.

### v0.6.23: Claim Book and Seal Grade (#734–#736)

- Added `mumei claims` with deterministic JSON and Markdown reports for atom evidence, freshness, dependency grades, assumed clauses, and the trusted base.
- Added `--require-grade`; G4, G1, and G0 describe machine-verified, trusted, and unsupported evidence respectively. G5, G3, and G2 remain reserved.

### v0.6.23: charter contract gate (#737, #739)

- Added `mumei charter lock` to pin reviewed Charter files and `mumei charter check` to check implementation signatures, contract refinement, and optional certificate grade.
- Charter checks fail closed for unsupported or inconclusive comparisons; they do not verify placeholder Charter bodies.

### v0.6.23: contract erosion report (#740)

- Added `mumei erosion` to compare candidate contracts with a baseline and report weakened, missing, mismatched, or inconclusive contracts.
- Added structured JSON output and a distinct status for added candidate atoms, which are informational.

### v0.6.23: negative controls and vacuity gates (#741–#743)

- Added `mumei controls` for per-atom deterministic mutation reports and `mumei claims --controls --require-discriminating` for a Claim Book discrimination gate.
- Added `verify --enable-vacuity-check`; surviving mutants fail the check, while unknown or unanalyzable mutations do not count as kills.
- Equivalent mutations may still survive and require human review.

### v0.6.23: test observation checks (#744–#745)

- Added `mumei observe` to check harvested examples, relations, expected rejections, and property observations against atom contracts.
- Added trusted-atom support to observation checks; an observation is evidence from tests, not a proof of the contract.

### v0.6.23: certificate dependency freshness (#746)

- New version-1.1 certificates record deterministic per-atom dependency
  hashes for resolved transitive callees and signature-referenced refined
  types and structs. The existing `proof_hash` algorithm and verifier policy
  version are unchanged.
- Certificate verification reports `dependency_changed` or
  `dependency_unchecked` separately from source-content changes. Strict
  imports reject both; non-strict imports may accept unchecked dependency
  freshness with a per-module warning, but do not trust atoms with changed
  dependency contracts.
- `verify-cert` displays dependency keys and includes both statuses in its
  result and exit-code policy. Claim Books mark changed dependencies as
  drifted and cap their own grade at G0.

### v0.6.23: proof-hash callee coverage (#747, #748, #750)

- **Qualified calls**: calls such as `lib::f` and `Point::get` are hashed and
  keyed by their qualified name, while legacy `atom:f` keys still validate.
- **Package-name aliases**: manifest dependencies are also registered under
  their package name unless the consumer manifest uses that name.
- Follow-up coverage fixes close additional gaps in proof-hash inputs so
  cached proofs are recomputed when the covered callee context changes.

Proof-cache entries for atoms with qualified callees are recomputed once after
upgrading.

### v0.6.23: opt-in local proof store (#749)

- Added an opt-in per-user proof store for reusing verified Z3 obligations across projects, enabled by `--proof-store` or `[proof] store = true`.
- Added `mumei proof-store stats` and `prune`; certificates and Claim Book evidence identify proofs reused from the local store.
- Trusted, failed, Lean-verified, escalation-candidate, and inconclusive results are not stored or reused.
- On Unix, store directories and entries are created with restrictive permissions; group- or other-writable existing paths are refused. Owner checks are not implemented yet.

### 2026-10-24: v0.6.22 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.21` to
  `0.6.22` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.22`, along with the Homebrew formula template and
  `install.sh` help examples.

### 2026-10-11: signature `consume` and the `consume:` clause are unified

- **The two `consume` spellings now mean the same thing** (follow-up to
  #717): the signature marker `atom f(consume x: T)` and the
  `consume x;` clause both declare that the atom takes ownership of the
  parameter. `Atom::consumed_names()`/`consumes_param()` is the canonical
  union and all consumers — the executor's linearity machinery
  (`is_alive` tracking, double-consume/use-after-free detection), the
  call-site argument `consume()` in the translator, MIR `MirParamMode`
  tables, the `atom_ref` borrow guard, and recursion-shape guards — read
  it instead of the clause list alone.
- **Verifier behavior change**: calling a signature-`consume` callee now
  consumes the argument at the call site — reusing the variable
  afterwards fails verification (`use of moved value` / linearity
  violation), matching what the clause spelling already enforced.
  Previously signature-`consume` silently skipped that path.
- **Double declaration rejected**: writing `consume x` in the signature
  and `consume x;` in the contract of the same atom is a type error
  ("parameter 'x' is declared consume twice").
- `VERIFIER_POLICY_VERSION` bumped 16 → 17: cached verifications are
  re-derived.

### 2026-10-08: lambda type references are HIR-owned (emitter ABI 5)

- `HirLambdaParam::type_ref` now stores `HirTypeRef` — a 1:1 mirror of
  `ast::TypeRef` (`name`, `type_args`, `effect_set`, `capability` via
  `HirCapabilityType`) with identical `Display`/`display_name` rendering —
  instead of the AST type. No `ast::TypeRef` remains reachable through
  `EmitAtom`; emitted output is unchanged.
- Emitter plugins must use ABI 5; ABI-1/2/3/4 plugins fail loading with an
  ABI version mismatch and must be rebuilt.

### 2026-10-10: `Param.name` no longer carries `consume`/`ref` prefixes

- **`Param.name` is now the bare identifier** (issue #717): signature
  markers `consume`/`ref`/`ref mut` are stored on `Param::consume`,
  `is_ref`, and `is_ref_mut` instead of being kept inside `name`.
  Spec-side lookups comparing `p.name` against the written identifier —
  e.g. `len(xs)` on `atom takes(consume xs: [i64])` — now resolve instead
  of failing type-checking with "`xs` is neither an array nor a string".
- **Ownership info preserved**: `HirParam.consume` now reads the flag
  directly, MIR `MirParamMode::Consume` covers signature-`consume`
  params, and `consume` joins `ref`/`ref_mut` in the atom cache hash and
  the v2 content hash (`param` section). `ParamReport` (inspect JSON)
  gains a `consume` field; printed param names are now bare.
- `VERIFIER_POLICY_VERSION` bumped 13 → 14: prior verifications recorded
  against prefixed names are re-derived.

### 2026-10-08: emitters consume a HIR-only view (emitter ABI 4)

- `Emitter::emit` now takes `&EmitAtom<'_>` — a borrowed HIR-only view
  (`body`, `signature`, `contract`, `meta`, `effect_set`) — instead of
  `&HirAtom`. The AST fields (`atom`, `body_stmt`) stay on `HirAtom` for
  verification and the CLI but are no longer reachable from emitters.
- `Op`/`JoinSemantics`/`Pattern` moved to HIR-owned types (`HirBinOp`,
  `HirJoin`, `HirPattern`) with 1:1 conversions both ways; the `.ll`
  effects comment now reads declared-effect argument values from
  `signature.effects` (`HirDeclaredEffect::param_values`) — emitted output
  is unchanged.
- Emitter plugins must use ABI 4; ABI-1/2/3 plugins fail loading with an
  ABI version mismatch and must be rebuilt.

### 2026-10-08: wrapper emitters and runtime monitor fix output bugs

- **`consume` no longer leaks into generated code**: Python signatures/call
  sites, Rust signatures/call sites, and runtime-monitor extern decls,
  monitored signatures, and calls now use the bare parameter name instead of
  `consume n`.
- **`=>` is translated**: `a => b` becomes `not (a) or (b)` in Python and
  `!(a) || (b)` in Rust, honoring `=>`'s precedence (looser than `||`,
  tighter than `|>`) and left associativity, so nested and chained
  implications and `=>` inside larger expressions print unambiguously.
- **Contracts emit Euclidean integer division**: the verifier lowers
  `/` to Z3 `Int` division, which keeps the remainder ≥ 0 (Euclidean —
  `div(7,-2) = -3`, `div(-7,2) = -4`). Integer clauses now emit
  `divmod`-based Euclidean division in Python and `a.div_euclid(b)` in
  Rust/monitor so a clause proven by `verify` cannot mischeck in the host
  on negative divisors (plain `//` floors, `/` truncates — both diverge).
  Clauses
  over `f32`/`f64` keep `/`. The BV (`-z`) proof mode lowers `/` to
  `bvsdiv` (truncation), which still diverges from Euclidean on negative
  dividends — see the behavior-change PR notes.
- **Quantified requires are asserted**: top-level `forall`/`exists`
  conjuncts (hoisted into `contract.quantifiers`) now emit their own
  runtime checks — `all(... for i in range(start, end))`/`any(...)` in
  Python, `(start..end).all(|i| ...)`/`.any(...)` in Rust, and the same
  `check` records in the runtime monitor. The range is end-exclusive,
  matching verifier semantics. Quantifiers that cannot be translated
  degrade to a comment instead of emitting broken host code. Quantifiers
  nested inside larger expressions (under `||`, `!`, `=>`, `if`, `match`)
  stay in the clause text and are translated there when possible;
  otherwise the whole clause degrades safely.
- **Runtime monitor checkability is decided on HIR**: the character
  whitelist in `monitor_condition` is replaced by a node-kind check over
  each `HirClause.expr` — `Number`, `Variable`, `BinaryOp` over
  arithmetic/comparison/boolean ops, `IfThenElse` encoding `!e`, and
  `Call` with checkable arguments are accepted; `Implies`, `StringLit`,
  `Match`, `Lambda`, `Float`, `FieldAccess`, `ArrayAccess`, `VariantInit`,
  `StructInit`, `AtomRef`, `CallRef`, `Async`, `Await`, `Perform`,
  `ChanSend`, `ChanRecv`, and any clause with `expr: None` route to the
  existing `unchecked` violation record. Every requires/ensures clause is
  still checked regardless of `mode`; `Cover` clauses are never asserted.
  The check payload is printed by the shared `mumei_core::contract_host`
  AST printer instead of interpolating source text, so `!e`, `=>`, `-x`,
  and comparison chains no longer produce invalid or wrong Rust.
- **Untranslatable clauses degrade to comments**: `contract_text_to_*`
  returning `None` now emits `# mumei: ...` / `// mumei: ...` comments
  rather than interpolating raw contract text into host code.
- **Printer hardening** (from review): negative literals always print
  parenthesized (`(-2) ** 2`, not `-2 ** 2` which Python mis-evaluates);
  `arr[i]`/`v.field` degrade because they would dereference unvalidated
  FFI pointers inside a safe wrapper; `::`-qualified names print with the
  FFI `::`→`_` symbol mangling (`Vec2::dot` → `Vec2_dot`) so contract
  text like `std::process::exit(0)` can never become a real host call.
- **Integer `/` is Euclidean, not floored** (from review): Z3 `Int`
  division keeps `mod` ≥ 0 (`div(7,-2) = -3`, `div(-7,2) = -4`), so plain
  `//`/`/` can mischeck a verified clause on negative divisors. Python
  emits `(_mumei_d := divmod(a, b))[0] + (_mumei_d[1] < 0)` — `divmod`
  evaluates each operand once, keeping chained divisions linear;
  Rust/monitor emit `((a) as i64).div_euclid(b)` — verified against Z3
  4.14.1 for all sign combinations. `u64`/`u32` operands instead emit
  `as u64` (a signed cast would flip large dividends); mixed-sign
  divisions degrade because the host cannot represent them faithfully.
- **Partial-clause checks**: when a conjunction cannot fully print (one
  conjunct uses an unsupported form like `arr[i]`), each translatable
  top-level conjunct is still emitted instead of dropping the whole
  clause — `n > 0 && arr[i] > 0` enforces `n > 0`.

---

### 2026-10-08: v0.6.21 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.20` to
  `0.6.21` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.21`, along with the Homebrew formula template and
  `install.sh` help examples.
- Python and Rust wrappers now read their signatures and exact contract text
  from HIR while retaining their string translators; emitted output is
  unchanged, and there is no emitter ABI change.
- The runtime monitor now reads signature, exact contract text,
  `effect_pre`, and trust boundaries from HIR metadata computed with
  `ModuleEnv::extern_blocks`; its output is unchanged and the emitter ABI
  remains 3.

---

### 2026-10-04: verify clears stale report.json on early exit

- `mumei verify` now removes an existing `report.json` from the output
  directory when it exits before verifying any atom (missing/unreadable
  input, cross-spec load failure, unavailable Z3, or a directory with no
  `.mm` files), so a stale report can no longer be read back as the
  current run's result.

---

### 2026-10-04: leaf emitters read HIR metadata (emitter ABI 3)

- JSON, C header, and proof book now read signature, contract, and metadata
  directly from HIR; emitted output is unchanged.
- HIR now preserves the declared `consume` marker, exact `requires_text` and
  `ensures_text`, and ordered declared effects.
- Emitter plugins must use ABI 3; ABI-1 and ABI-2 plugins must be rebuilt.

---

### 2026-10-04: HIR carries signature, contract and metadata (emitter ABI 2)

- `HirAtom` now carries signature, ordered contract clauses, quantified
  preconditions, and atom metadata alongside the existing AST-backed fields.
- Emitter plugins must use ABI 2; ABI-1 plugins fail loading with an ABI
  mismatch and must be rebuilt.

---

### 2026-10-04: SARIF reports spurious candidates as review findings

- `--emit sarif` now reports atoms whose only failure is an unconfirmed
  (spurious) counterexample candidate as warnings for review, as it already
  did for `unknown` results, instead of as failures.

---

### 2026-10-04: atom-level decreases and recursive contracts

- **`decreases:` atom clause**: an atom can declare a termination measure
  (`decreases: n;`) over its parameters. Recursive calls — in the body or in
  the atom's `requires`/`ensures` contract — must prove `0 <= M` and
  `M_callee(args) < M` under the path conditions and the caller's requires;
  violations fail with `termination_measure_violation` (exit 1).
- **Congruent recursive contracts**: on an eligible recursive SCC (all members
  declare `decreases`, call-free measure over params, no effects/`ref
  mut`/`consume`/`async`/type params, `Verified`, scalar `Int`/`Bool`
  signatures), recursive contract calls share an uninterpreted `rec_fn#` and
  assume the callee ensures under `R ⇒ CallerEnsures` where `R` is
  `caller_requires_obligation` (caller-view requires plus quantified requires
  conjuncts), with path conditions conjoined to the antecedent for
  SCC-internal calls, so contracts like `result == n + tri(n - 1)` (including
  mutual recursion) are provable.
- **Advisory hints**: atoms on ineligible recursive cycles get a
  `recursive_contract_needs_decreases` / `recursive_contract_unsupported`
  hint diagnostic; the call semantics and verdict are unchanged.
- **Verifier policy version**: bumped to 7 so cached proofs are re-derived.
### v0.6.23: call-arity checking at call sites

- Calls whose argument count differs from the callee's parameter count are
  rejected with `expected N argument(s), got M` at every call path — direct
  calls and `call(atom_ref(..))` — instead of silently dropping extra
  arguments or surfacing as an unrelated `precondition (requires) not
  satisfied` failure.
- `VERIFIER_POLICY_VERSION` bumped to 9 so cached proofs are re-derived.

### v0.6.23: quantified `requires` checked at call sites

- Quantified `requires` conjuncts (`forall`/`exists` at the top level of
  the clause) are now part of the callee obligation checked at every call
  site — direct calls, `call(atom_ref(..))`, contract subsumption, cover
  obligations, and dataflow requires-inference. Previously they were only
  assumed inside the callee body, so callers could invoke atoms like
  `needs_pos` without ever establishing the quantified precondition.
- Quantifiers nested under `||`, `!`, `if`/`then`/`else`/`match`, `|`
  (lambda/bit-or/`|>`), `=>`, or non-conjunctive positions are no longer
  hoisted into top-level facts: they stay in the requires text and are
  lowered in place. This removes an unsound free hypothesis
  (`n == 5 || forall(...)` used to assert the forall unconditionally) and
  a spurious "requires clause is unsatisfiable" on `!forall(...)`.
- Quantifier binders are fresh constants now: a `forall(i, …)` / `exists(i, …)`
  no longer captures an outer variable or parameter that happens to share
  the bound name (previously callers could satisfy quantified preconditions
  for free, and a requires-side binder over a same-named param bound the
  parameter instead of the quantified variable).
- `VERIFIER_POLICY_VERSION` bumped to 6 so cached proofs are re-derived.

---

### 2026-10-04: fail closed on calls under quantifiers

- A call inside `forall` / `exists` whose arguments depend on the bound
  variable used to lower to one result constant shared by every instance of
  the binder, so `requires: forall(i, 0, n, ident(arr[i]) == arr[i])` proved
  that all elements are equal. Such calls (atom calls, `call(atom_ref(..))`,
  dynamic `call(f, ..)`, let-bound lambdas, `sqrt`, `cast_to_int`, `perform`)
  are now rejected and the atom is reported `unverifiable` (exit 3); a
  `cover` clause reports `unknown`. Calls that don't mention the bound
  variable are unchanged.
- `VERIFIER_POLICY_VERSION` is bumped to 4 so cached results are re-derived.

---


- **Workspace and member crate versions**: bumped versions from `0.6.19` to
  `0.6.20` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.20`, along with the Homebrew formula template and
  `install.sh` help examples.

---

### 2026-09-21: Lean bridge contract catalog sync

- Added the generated `schema/bridge_lemma_catalog.json` mirror and wired
  `scripts/check_contract_vocabulary.py` to check or regenerate contract
  constants from it, matching mumei-lean's single-source catalog workflow.

### 2026-09-20 (review fixes): selector rebinding + match CE replay

- `let m = match …; let m = match u { …, _ => m }` rebinding no longer
  corrupts dispatch: `__sel#<var>` and the cap list were keyed by the
  bare variable name, so the second binding clobbered the first
  selector's frozen index and shifted dispatcher args (verify proved
  pick(1,0)==105 while the binary returned 205 — real divergence). Sel
  binding names are now minted per binding (`__sel#<var>#<fn>`), and the
  union-cap list dedupes against the sel slot. Regression test added.
- Spurious-counterexample diagnosis: `let h = if … {f} else {g}` and
  `let m = match …` bindings are now registered as lambda names in
  `collect_lambda_binding_names` (mirror of `resolve_lambda_expr`'s
  flatness gate), and the CE replay evaluator handles `Expr::Match`
  (Literal/Wildcard/Variable patterns, arm-local binding restore).
  A genuine postcondition violation through a match-bound selector now
  reports "Postcondition (ensures) is not satisfied" instead of the
  misleading "Spurious counterexample" hint to escalate to Lean.

### 2026-09-20: match-result lambda propagation (v2)

- `let m = match t { 1 => f, 2 => g, _ => h }; m(args)` now works on
  both sides, completing the conditional-lambda family started with
  `if`-bindings. The verifier resolves the match into a nested
  `LocalLambda::Ite` chain — `ite(t==1, f, ite(t==2, g, h))` in
  first-match order — and codegen folds the arm conditions into the
  same `__lamsel_*` dispatcher via a new `SelCond::MatchEq(target, lit)`
  condition kind evaluated once at the binding site.
- Scoped to `Literal`/`Wildcard`/`Variable` arm patterns without guards
  and flat `Variable`/`Lambda` arm tails — `Variant` patterns, guards,
  nested `if` tails, and non-i64 scrutinees all fall back to the
  generic path where `m(args)` stays uncallable (fail-closed, identical
  on both sides). Non-i64 scrutinees bail before IR emission rather
  than panicking on `into_int_value`.

### 2026-09-20: lambda bindings are Copy in MIR move analysis

- `let f = |params| …` locals now carry the internal type `__lambda`
  (added to `movability_from_type`'s Copy set): a lambda binding is an
  immutable closure reference, not an owned resource, so reading it
  copies rather than moves. Previously `let h = if c {f} else {g}` —
  or `let h = f` — consumed `f`/`g` at the branch merge, so reusing
  them (a second selector, `h = g`, calling `f` afterwards) failed
  with "consumed on another path" / "moved twice". Reuse now works on
  both sides, matching the verifier's name-based lambda resolution
  (`local_lambdas` lookup never consumes).
- `infer_hir_ty` propagates `__lambda` through `Variable`,
  `IfThenElse`, and `Match` tails, so `let h = if c {f} else {g}`
  itself binds a Copy local.

### 2026-09-20: conditional lambda propagation (`let h = if c {f} else {g}`)

- The verifier now resolves an if/match-free conditional whose leaf tails
  are all lambdas into `LocalLambda::Ite{cond, then_lam, else_lam}`:
  `h(args)` inlines `ite(c, f(args), g(args))`, so `h(5)` proves the
  branch the let-site condition picked. Arity-mismatched leaves stay
  fail-closed (`Unknown function h`), as do `match` arms for v1.
- Codegen lifts a `__lamsel_*` dispatcher function whose leading `i64`
  selector param picks the branch: the binding site folds the branch
  conditions into a frozen `select` chain (`__sel#<h>` — a `#`-suffixed internal name users cannot write, so it can never collide with a program variable), and `h`'s
  `@lam:` marker records `__sel#<h>` + the union of branch captures, so
  `h(args)` / `call(h, args)` / `let h2 = h` all route through the
  dispatcher. Captures and the selector index are evaluated once at the
  binding site — a later rebind of a condition variable can't re-pick
  the branch, matching the verifier's frozen `ite` condition.
- Non-lambda leaves and diverging arities/arg types/return types fall
  back to the generic path and stay uncallable (fail-closed on both
  sides); nesting depth matches the verifier's uncapped recursion so a
  deep `if`-chain never diverges between verify and codegen.

### 2026-09-20: indirect lambda calls compile to native code (`f(args)` / `call(f, args)`)

- `let f = |a: i64| …` now lifts the lambda to a module-level private
  function (`__lam_<caller>_<var>`) instead of storing a `const 0`
  placeholder: the pointer is bound to `f` and an `@lam:<fn>:<caps>`
  marker rides `var_types` so `f(3)` / `call(f, 3)` emit a real call.
  `#615`'s verifier-side semantics already inlined the body; codegen now
  matches it, so `mumei run`/`--emit binary` produce working binaries.
- Captures ride as leading extra params: `let k = 10; f = |a| a + k`
  calls `__lam(k, a)`. Lambda *call targets* (`g = |y| f(y)`) aren't
  syntactic free vars, so `emit_lambda_function` transitively collects
  the value captures of every `@lam:` marker in scope and passes them
  too — call-site values flow in, matching the verifier's env-at-apply.
- Scope rules mirror the verifier: `let g = f` aliases copy the marker,
  `f = …` rebinds lift a fresh function, `if`/`match` merges drop
  divergent/single-side bindings, params shadow outer lambda names, and
  undeclared-`f64`-returning lambdas compile via a two-attempt
  signature probe.
- Tests: `tests/test_lambda_codegen.rs` — 8 `mumei run` fixtures
  (basic/captures/call()/inline literal/alias/transitive capture/array
  capture/branch+rebind/param shadow/loop survival) asserting exit codes.

### 2026-09-20: dynamic `call(f, …)` and lambda callees havoc array args (stale-read soundness fix)

- **Soundness fix**: `call(f, a)` whose callee is not statically
  resolvable — a `let`-bound `atom_ref` variable (`let f = atom_ref(w)`,
  which binds `__atom_ref_w`, never `__atom_ref_f`), an unbound variable,
  or a non-atom callee expression — always took the dynamic/contract
  path, which mints a fresh result but never havoced array args. The
  concrete `atom_ref` target may still store through its params, so
  straight-line and post-loop reads claimed pre-call elements and
  wrong-verified (`a[0] == 7` after `w` wrote `a[0] = 0`). The dynamic
  path now havoc's every array-bound variable arg via
  `havoc_array_name` (a no-op for non-array bindings).
- **Same class, lambda callees**: `apply_local_lambda` ran the body on a
  cloned `call_env`, so `|x| { x[0] = 0; 0 }`'s store never reached the
  caller — post-call `a[0]` kept the pre-call element. After a
  successful body translation the caller's slot is now havoced for each
  param the body may store through (`stmt_stores_to_var`, the
  `atom_stores_to_array` walk lifted to bare `Stmt`s), so a storing
  lambda's arg is fresh while a pure lambda's arg keeps its entry fact.
- `collect_assigned_vars`/`collect_expr_assigned_vars` now take `&VCtx`
  and mirror the runtime callee-resolution precedence: a `local_lambdas`
  hit marks per-param (`mark_lambda_store_args`), `AtomRef`/`Variable`
  resolved atoms mark per-param (`mark_array_store_args`), and
  unresolvable `CallRef` callees mark every array-bound variable arg —
  matching the eval-time havoc exactly.
- Fixtures: `tests/test_loop_call_array_havoc.mm` gained
  `call_let_bound_ref_bounded`, `call_lambda_pure_keeps_value`,
  `call_lambda_store_bounded`, `call_lambda_pure_loop_keeps_value`;
  `tests/test_loop_call_array_havoc_negative.mm` gained
  `stale_dyn_call_let_bound_ref`, `stale_dyn_call_straightline`,
  `stale_call_lambda_straightline`, `stale_call_lambda_in_loop`,
  `stale_call_let_bound_lambda` (all must fail).

### 2026-09-20: scalar loop-havoc soundness; callee `len(result)` reaches callers

- **Soundness fix**: `havoc_vars`'s catch-all used to rebind a
  loop-modified `Str`/enum/f64 variable by *cloning the old Z3 const*,
  so the post-loop environment kept the pre-loop value — `s = "y"`
  inside a `while` still proved `s == "x"` afterwards. The `_` arm now
  mints a fresh constant at the same raw sort via `Z3_mk_fresh_const`,
  so only what the invariant re-establishes survives.
- `let t = f(..)` now inherits the callee's `ensures: len(result) == k`:
  the Call arm mints a `len_call_<name>_<id>` symbol, registers it in
  `VCtx::call_result_lens` keyed by the result array's root ast, and
  evaluates the callee ensures against it. `wire_array_slots` and
  `tail_len_expr` recover that symbol for any binding/expression holding
  the same result (including `if`/`match` merges and `len(f(..))`
  directly), instead of minting an unconstrained `len_t`. A wrong claim
  (`len(t) == 4` for a `len == 3` callee) is now rejected for the right
  reason.
- Tests: `tests/test_scalar_havoc.mm` +
  `tests/negative/scalar_havoc_stale.mm` (Str/enum/f64 stale values must
  not verify) and `tests/test_call_result_len.mm` +
  `tests/negative/call_result_len.mm`.

### 2026-09-20: `while` loops havoc array args of mutating calls (stale-read soundness fix)

- **Soundness fix**: a `while` body that *calls* an atom storing through
  an array param (`let t = w(a)` where `w` does `a[i] = v`) mutated the
  caller's array at eval (`havoc_array_args` on the step env) but the
  loop-carried `modified` set never marked `__z3_arr_<v>` — the post-loop
  env kept the entry const, so `a[i]` read pre-loop values and stale
  `ensures` wrong-verified (e.g. `result == 7` after `w` wrote `a[0]=0`
  under `requires: a[0] == 7`). `collect_assigned_vars` now resolves each
  statement-context call's callee with the *same* predicate eval applies
  (`atom_stores_to_array` per param, `Expr::Variable` args only) and marks
  the matching `__z3_arr_<arg>` slots. Resolution mirrors the runtime:
  `Call` names try the FQN form (`mod.f` → `mod::f`) so explicit
  type-arg calls (`g<i64>(a)` → `g<i64>`) hit the instantiated atom;
  `call(f, a)`/`CallRef` resolves `AtomRef{name}` callees directly and
  `Variable` callees bound as `__atom_ref_<var>` under the variable's own
  name — `get_atom(var)` failing means eval takes the dynamic-call path
  (fresh result, no arg havoc), so unresolvable callees stay unmarked as
  a precise mirror. `Expr::ArrayLit` elements are walked too — a call
  nested in a literal (`let m = [w(a), 1]`) executes at eval and must
  mark the same way. Calls inside
  `cond`/`invariant`/`decreases` are not marked — they havoc live on the
  havoced envs at eval, and marking them would havoc `a` even on envs
  whose eval never reaches the call (over-havoc → weaker proofs).
- Precision verified: a loop calling a *pure* callee keeps `a[0] == 7`
  provable post-loop, and only the param the callee stores through is
  havoced (a sibling array arg keeps its entry value).
- Tests: `tests/test_loop_call_array_havoc.mm` (provable claims under
  havoc, `len` preservation, pure-call precision, per-arg precision) +
  `tests/test_loop_call_array_havoc_negative.mm` (stale `[i64]`/`[Str]`
  reads via `Call`, `call(f, …)`, `g<i64>(…)`, an `ArrayLit`-nested call,
  and moved-alias args) via
  `tests/test_loop_call_array_havoc.rs`.

### 2026-09-20: `while` loops havoc param arrays' post-state (stale-read soundness fix)

- **Soundness fix**: a `while` body that only *writes* a param array
  (`a[i] = v` with no prior read) left the array's post-loop state at its
  *entry* binding. `collect_assigned_vars` marks `__z3_arr_<v>` modified,
  but a param's slot materializes lazily on first access, so it was absent
  from `env` when `modified` was filtered — the havoc never ran, and
  post-loop `a[i]` reads resolved the entry const, still constrained by
  `requires`. `a[0] = 9` in a loop followed by `ensures: result == 7`
  (with `requires: a[0] == 7`) wrong-verified. The while translator now
  materializes `__z3_arr_<v>` (aliased to the entry const) before
  filtering `modified`, so param arrays are havoced exactly like local
  literals. `len_<v>` is still not havoced — stores cannot resize.
- Verified on `[i64]` and `[Str]` params: stale claims (`a[0] == 7` after
  `a[0] = 9`) and last-write claims (`a[0] == 9`) both fail now; claims
  that survive a fresh-unconstrained element still prove.
- `havoc_vars` also rebinds every `env` array sharing the havoced array's
  backing root (`array_root_ast`), matching postcall alias handling —
  otherwise `let b = a` + a loop write through `a` left `b[i]` reads on
  the stale entry const (same wrong-verify through the alias).
- Tests: `tests/test_loop_array_havoc.mm` (post-loop provable claims,
  `len` preservation, read-then-write mix, alias read) +
  `tests/test_loop_array_havoc_negative.mm` (stale `[i64]`/`[Str]` reads,
  last-write claim, stale reads through aliases) via
  `tests/test_loop_array_havoc.rs`.


### 2026-09-20: `[Str]` element sort; `[[T]]` nested arrays fail closed

- `[Str]` now encodes on a real `Int -> Seq` (Z3 `String`) range sort
  instead of falling through to `Int`: `array_element_sort_from_type`
  maps `LoweredType::Str` to a new `ArrayElementSort::Str`, literals probe
  `SortKind::Seq` elements (`["x", "y"]` builds an `Int -> Seq` store
  chain; `["x", 1]` is a "mixes string and non-string elements" type
  error), `coerce_to_array_elem_sort` gained a `Str` arm so
  `a[i] = "s"` stores work, `wire_array_slots`/`havoc_array_name` carry
  `Seq` ranges through, and `dynamic_ite` can merge `Seq` values.
- `z3_dynamic_array` consults `env[name]`'s array value before
  synthesizing a const from the declared type — this keeps `result[0]`
  on `atom -> [Str]` (spec-validation `result` binding) on the `Seq`
  sort, and `param_z3_value`/`z3_array_for_name` now build element sorts
  through a recursive `z3_sort_for_lowered` instead of the flat tag.
- `[[T]]` is now fail-closed instead of silently wrong: `a: [[i64]]`
  previously gave `a[i]` a phantom `Int` element — enough to
  wrong-verify `requires: a[0] == 7; ensures: result == 7; body: { a[0] }`.
  `verify_inner` rejects nested array types in params/return types up
  front, the parser records a syntax failure on `expr [ … ]` leftovers
  (`a[i][j]`, `f()[0]` — the trailing bracket used to re-lex as an
  orphan literal statement), `coerce_to_array_elem_sort(Nested)`
  rejects array stores, and `param_z3_value` builds a genuine
  `Array(Int, Array(Int, …))` sort for any auxiliary path that still
  binds one, so an element select yields `Array` and fails scalar use.
- Loop induction havoc (`havoc_vars` in `stmt.rs`) keeps the `Seq`/
  nested `Array` range too — a local `[Str]` literal stored inside a
  `while` previously came back `Int`-elemented and the next `a[i] = "s"`
  store crashed Z3 (`!ast.is_null()` panic); post-loop `a[i]` now stays
  a string.
- Tests: `tests/test_array_str.mm` (15 atoms: param/literal reads,
  `==`/`!=`, param+local stores, post-state ensures, `len`, `forall`,
  aliasing, call args, `if`-merge, `-> [Str]` tail, loop-havoc range,
  `len` on a `Str` element),
  `tests/test_array_str_negative.mm` (wrong claim, non-string store,
  mixed literal, wrong return element) and `tests/test_array_nested.mm`
  + `tests/test_array_nested_index.mm` (signature rejection, nested
  literal, `a[i][j]` syntax error).

### 2026-09-20: Explicit-type-argument calls `name<T, …>(args)`

- `f<i64>(x)` / `apply<i64, Network>(42, atom_ref(net_fn))` previously
  misparsed as comparisons — `apply < i64` then `>` — silently
  producing nonsense expressions or vacuous passes.
  `tests/effect_polymorphism_mixed.mm` carried such a misparse before
  its call was worked around; it is restored to the real
  explicit-type form.
- The parser now speculatively matches `ident` `<` type-ref-list `>`
  `(` and, only on that exact shape, produces a `Call` whose callee
  name carries the instantiation (`apply<i64, Network>`) — matching
  the monomorphizer's `parse_type_ref(call_name)` collection and the
  atom registry's `display_name()` keys, so lookup, HIR lowering, and
  MIR unbound-name checks work unchanged. Every other shape (`a < b`,
  `a < b > c`, `a < f<c >> d`, `f < i64 > x` with no `(` after `>`)
  rewinds and stays a comparison; `>>` splits are rolled back via a
  token-stream snapshot.
- The monomorphizer also scans `requires`/`ensures`/`invariant`/`forall`
  clause expressions for instantiated call names, so
  `ensures: result == id<i64>(3)` resolves instead of skipping the
  clause as unsupported.
- Unknown callees or unsatisfied `where` bounds stay fail-closed:
  `mystery<i64>(x)` reports `Unknown function: mystery<i64>`; a call
  site violating the monomorphized callee's `requires` fails as a real
  precondition error.
- Tests: parser coverage in `parser/mod.rs` (`test_parse_explicit_type_arg_call`,
  spacing/nesting, comparison regressions, while-cond), CLI harness
  `tests/test_generic_call.rs` over `tests/test_generic_call.mm` /
  `tests/test_generic_call_negative.mm` and the effect-polymorphism
  fixtures.

### 2026-09-20: clause `match` on struct fields resolves the field's type — and must be exhaustive

- `requires:`/`ensures:` clauses lower with `solver_opt = None` so arm-body
  side effects never leak onto the ambient solver — but that also skipped
  the exhaustiveness check and the scrutinee's enum-domain assert. A
  non-exhaustive clause match then fell through the `ite` fold to the
  **last arm's body on every uncovered input**: `requires: match h.r {
  Shape::Point => true }` silently lowered to `true`, a vacuous-verify
  soundness hole.
- `Expr::Match` now runs domain injection and the exhaustiveness check on
  a scratch solver (seeded with `vc.clause_context`, the already-lowered
  clauses of the same spec) whenever no ambient solver is present. A
  non-exhaustive clause match is a `spec_lowering_failed` error;
  exhaustive matches lower exactly as before.
- The `decl_hint` that disambiguates colliding variant names now covers
  `FieldAccess` chains, calls, and `result`, not just bare variables: a
  new `declared_type_of_expr` walks `h.r` / `h.a.b` / `f(x).r` /
  `result.r` through `StructDef.fields` to the field's declared type
  name (`param h: H → H → field r → Shape`). This complements the
  const-name walk in `target_param_enum_name`, which dead-ends on
  scrutinees with no flattened `h_r` const (e.g. `result.r`).
- `infer_expr_enum_name` uses the same walk, so `let s = h.r` records
  `s: Shape` and a later `match s` resolves like `match h.r`.
- Non-enum fields (`match h.n` on `n: i64`) behave exactly like a
  body-level i64 match: literal patterns + wildcard work, and a
  non-exhaustive literal-only match fails closed.
- Tests: `tests/test_clause_match_struct_field.mm` (5 atoms),
  `tests/test_clause_match_struct_field_negative.mm` (4 atoms).

### 2026-09-20: `len` resolves strings and structural array values; scalar args are type errors

- Previously every non-`Variable` `len(e)` argument collapsed onto one
  shared uninterpreted `len_arr` symbol, and `len(x)` on an `i64`
  silently bound a fresh unconstrained constant — so `len("abc") == 3`
  could fail while `len(5)` was vacuously admissible.
- `Str` arguments now map to Z3 `str.len` (`Z3_mk_seq_length`), so
  `len("abc") == 3`, `len(s)` on `Str` params, and `len("ab" + "cde")
  == 5` all reason about real string length.
- Non-variable array arguments (literals, `if`/`match` values, call
  results) resolve through `tail_len_expr`: literals get their concrete
  length, branch values get the mirrored `ite` length merge. Only an
  argument that actually produces a tracked array may fall back to a
  fresh symbol — scalars and untracked variables are a clean type error
  (`len() expects an array or string argument; \`x\` is neither`).
- LLVM codegen keeps pace: `len` on `Str` values emits `strlen` (locals
  and `s + t` results alike), `len` on string/array literals
  constant-folds, and `len` on `if`/`match`/call array values extracts
  the fat pointer's `len` field. The old fallthrough that emitted
  `const 0` for anything it didn't understand is gone — the verify-only
  `len` would otherwise have compiled to wrong code.

 9a349ff (verify: len() resolves Str via str.len and array values structurally; scalars are type errors)
### 2026-09-20: `let`-bound lambdas resolve at indirect call sites

- `let f = |a| a + 1` already bound the lambda, but `f(3)` /
  `call(f, 3)` fell through `Expr::Call`/`Expr::CallRef` to
  `Unknown function: f` — so an `ensures` on the call result was
  unprovable, and a *wrong* `ensures` surfaced as "Counterexample
  unvalidated" (spurious) instead of a genuine counterexample.
- `VCtx` gains `local_lambdas` (`RefCell<HashMap<String, Rc<LocalLambda>>>`,
  next to `local_enum_types`/`local_array_elem_types`), populated by
  `let`/`assign` and cleared by `havoc_vars`/non-lambda rebinds.
  `LocalLambda::Closure` stores the `Expr::Lambda` plus the lambda
  scope captured at binding time, so free lambda names inside the body
  resolve lexically — `let g = …; let f = |a| g(a); let g = …; f(x)`
  keeps the `g` live when `f` was defined.
- `apply_local_lambda` evaluates args in the caller env (call-by-value)
  and runs the body with `param <- arg` bindings plus the usual
  struct-field/array-slot wiring — `f(3)` is the let-in
  `let a = 3 in a + 1`. Higher-order calls work too: `twice(inc, 4)`
  re-binds param `f` to `inc`'s closure, and `call(|a| a * 5, 2)`
  applies an inline literal. A lambda param called while its own body
  is checked at bind time resolves through `LocalLambda::Opaque` to a
  fresh symbolic int (the check's value is discarded; the real callee
  is supplied at each call site).
- Scoping mirrors `local_enum_types`: if/else merges keep a name when
  both branches leave the *same* binding (`Rc::ptr_eq` — aliases
  share the allocation, so `f = g` on both sides survives, while
  textually identical but distinct lambdas drop); one-sided branch
  bindings leak like `merge_branch_envs`; while/match arms snapshot and
  restore the map. Divergent branch bindings, `f = 0` rebinds, arity
  mismatches, and recursive `|a| f(a)` all fail closed.
- `spurious_detection` replays `EvalValue::Lambda` closures
  (params bound in the captured `EvalEnv`), and
  `collect_expr_symbols`/`collect_stmt_symbols` stop flagging
  lambda-bound names as `uninterpreted_function` — `f(3)` where the
  postcondition is wrong now reports a *validated* counterexample.
- Tests: `tests/test_lambda_indirect_call.mm` (12 atoms: direct,
  multi-arg, capture, shadowed params, `call(f, x)`, alias, inline
  literal, higher-order, if/while/match scoping) and
  `tests/test_lambda_indirect_call_negative.mm` (wrong postcondition →
  validated counterexample; arity, rebinding, recursion, divergent
  branches → fail closed), run by `tests/test_lambda_indirect_call.rs`;
  `tests/test_lambda_basic.mm` also verifies now. MIR/codegen for
  indirect calls is unchanged — a `f(3)` local is still lowered as a
  direct `Rvalue::Call`, so `mumei build`/`run` on lambda calls is out
  of scope.


### 2026-09-20: `match`-arm array literals merge their lengths

- `let a = match e { A => [1, 2], B => [3, 4, 5] }` already merged the
  array contents (`ite(c_A, arr_A, ite(c_B, arr_B, …))`), but `len_a`
  stayed an unconstrained symbol — `a[1]` failed the bounds check even
  though it is in bounds on every arm.
- `wire_array_slots` now walks the result's `ite` spine and mirrors the
  same conditions on lengths: `len_a = ite(c_A, len_A, ite(c_B, len_B,
  …))`. Arm tails contribute a concrete length for literals, the tracked
  `len_<src>` for variables, and — since arm-local `let`s never reach
  the merged env — the rhs of `A => { let t = […]; t }` is resolved via
  `stmt_let_rhs`. Anything unresolvable gets a fresh `#m<idx>` symbol.
- The merge is recursive: a nested `if`/`match` in an arm (or `if`
  branch) tail mirrors the value node's own `ite` children, so
  `match e { A => if c { [1,2] } else { [9,9,9] }, B => [3,4] }` yields
  `len_a = ite(c_A, ite(c, 2, 3), 2)` — closing the conservative
  nested-`if` gap left by the previous entry too. Depth is bounded
  (`TAIL_LEN_DEPTH`) so `let x = x`-style cycles bail out fresh.
- Bounds stay per-arm precise: `a[2]` fails closed on any path whose
  arm/branch has 2 elements.
- Tests: `match_arm_lit_len` / `match_arm_local_let` /
  `match_arm_var_len` / `match_arm_three_way` /
  `match_arm_nested_if` / `match_arm_nested_match` /
  `if_branch_nested_if` in `tests/test_array_literal.mm`,
  `match_arm_lit_oob` / `match_arm_nested_if_oob` in
  `tests/test_array_literal_negative.mm`.

### 2026-09-20: `if`-branch array literals merge their lengths

- `let a = if c { [1, 2] } else { [3, 4, 5] }` already merged the array
  contents (`ite(c, arr1, arr2)`), but `len_a` stayed an unconstrained
  symbol — `a[1]` failed the bounds check even though it is in bounds on
  both branches, and `len(a)` proved nothing.
- `wire_array_slots` now reuses the ite condition (child 0 of the merged
  array) to set `len_a = ite(c, len_t, len_e)`: literal tails contribute
  their concrete length, a `var` tail contributes the tracked `len_<src>`
  (including `let`-bound block tails like `if c { let t = [1,2]; t }
  else { … }`), and anything else falls back to a fresh per-side symbol
  (`len_<name>#then` / `#else`).
- Bounds are per-branch precise: `a[2]` still fails closed on the short
  branch. Nested `if` inside a branch tail keeps the conservative fresh
  length (outer ite merges what it can).
- Tests: `if_branch_lit_len_read` / `if_branch_lit_len_pred` /
  `if_branch_block_tail` in `tests/test_array_literal.mm`,
  `if_branch_lit_oob` in `tests/test_array_literal_negative.mm`.

### 2026-09-20: rebinding an array var to a scalar clears its tracked array state

- `let a = [1, 2]; a = 5; a[0]` **verified** (`a[0] == 1`) even though
  `a` is the integer `5` — `wire_array_slots` returned early on the
  non-array value without removing `__z3_arr_a`/`len_a`, so array
  indexing kept reading the pre-rebind `[1, 2]` chain.
- Simply removing the slots is not enough: `z3_dynamic_array` falls back
  to `Array::new_const(ctx, name)` when `__z3_arr_<name>` is absent, and
  Z3 interns consts by name — for a `[T]` **parameter** that re-derives
  the original param const, resurrecting requires-side assertions
  (`arr = 5; arr[0]` still proved `arr[0] == 4`). The non-array arm now
  installs a `#`-suffixed fresh array + length (`{name}#rebound`,
  `len_{name}#rebound` — `#` can never appear in a source identifier, so
  no interning collision): post-rebind `a[i]`/`a[i] = v`/`len(a)` read an
  unrelated array and fail closed (`Potential Out-of-Bounds`).
- Rebinding to a scalar keeps the value usable (`a` → `5`), rebinding
  back to an array re-wires the slots, scalar → array rebinding works,
  and `let b = a` aliases stay isolated (`a = 5` does not poison `b`).
- Tests: `tests/test_array_literal_negative.mm` gained
  `scalar_rebind_stale_read` / `scalar_rebind_stale_store`;
  `tests/test_array_literal.mm` gained `rebind_scalar_tail` /
  `rebind_back_to_array` / `scalar_to_array`.

### 2026-09-20: string literals re-escape on body re-lex (`\"`, `\\`, `\n`, `\t`)

- The lexer stores DECODED string content (`\n` → real newline, `\"` →
  real quote), but three re-serialization sites wrote it back raw:
  `append_token` (`collect_brace_body` — the atom-body round-trip),
  `Token::StringLit`'s `Display`, and `legacy_tokenize`'s source
  reconstruction. Any escaped char corrupted the body: `"a\"b"` closed
  the literal early and left `b"…` to parse as bare identifiers
  (`unresolved variable(s) in body`), and `"a\\nb"` (backslash-n, two
  chars) silently re-lexed as `"a<newline>b"` — a different value, so
  e.g. comparing the two literals produced a wrong equality result with
  no error.
- New `escape_string_content` re-encodes `\`, `"`, newline and tab;
  all three sites use it. Backslash-n and newline literals stay
  distinct; embedded quotes round-trip.
- The same raw-write pattern existed at the `Expr::StringLit` level in
  `expr_to_source_string` (call_graph.rs — feeds requires-substitution
  text that is re-lexed), `trace_evaluated_expression`
  (dataflow_inference.rs) and `expr_to_source` (loop_detector.rs, which
  used Rust `{:?}` — mostly-correct but diverges on chars the Mumei
  lexer doesn't decode); all three now use the same helper.
- Tests: `tests/test_string_literal_escape.mm` (quote / tab /
  distinct-escape verified) + `tests/negative/string_literal_escape_collapse.mm`
  (`"a\\nb" == "a\nb"` correctly fails) + `tests/test_string_literal_escape.rs`.

### 2026-09-20: quantifier binders in body `let` are scoped (unbound-check false positive)

- `let ok = forall(i, 0, n, i <= n)` inside an atom body was rejected by
  the Phase 1h unbound check (`unresolved variable(s) in body: i`):
  `forall`/`exists`/`sum`/`all`/`any`/`prod`/`count` lex as ordinary
  `Expr::Call`s and MIR lowering visited every argument, so the binder
  name was looked up as a free variable (pre-existing since the unbound
  check landed; clause-side clauses already exempted the binder via
  `is_binder_call`).
- `lower_expr`'s `Call` arm now allocates a dedicated i64 local for the
  binder and registers it in `var_map` **only while lowering the trailing
  body argument** — `alloc_local` auto-registers named locals, so the
  prior binding is restored immediately after allocation and again after
  the body argument lowers. The binder shadows an outer binding of the
  same name inside the quantifier body, stays OUT of scope in the bound
  arguments (`forall(i, i, 5, …)` → `unresolved variable(s) in body: i`)
  and does not leak past the call (`…; i` after the `let` → same error).
  Any OTHER name inside the body argument still fails closed
  (`forall(i, 0, 5, j > 0)` → `unresolved variable(s) in body: j`).
- `forall`/`exists` in a body remain verification-only constructs:
  codegen rejects them with a clean `Unknown function forall` error
  (fail-closed, no silent miscompile).
- Tests: `tests/test_forall_body_binder.mm` (forall/exists in `let`, true
  and false predicates) + `tests/negative/forall_body_binder_unbound.mm`
  + `tests/test_forall_body_binder.rs`.

### 2026-09-20: parser body-panics become clean syntax errors; `if`-guard propagated to call-site `requires`

- `verify`/`build` on `tests/test_libc.mm` and `tests/test_libc_contracts.mm`
  panicked (`internal error (panic)`) at `parse_prefix` — the files used
  `if cond then … else …`, and the parser's missing-`else` path was a hard
  `panic!`. `then` is not part of the grammar; the tests now use canonical
  `if c { … } else { … }`.
- All three body-level `panic!`s in `mumei-core/src/parser/expr.rs` are now
  recorded `syntax_failure`s with a poisoned recovery: a missing `else`
  yields an `__mumei_missing_else_branch` unbound marker (MIR lowering
  still rejects it if a caller ignores the diagnostics), a `while` without
  `invariant` binds `__mumei_missing_invariant`, and an unknown
  `task_group:` join qualifier records the failure and defaults to `all`.
- New `parse_body_expr_checked` surfaces those diagnostics:
  `Monomorphizer::collect` accumulates them in `body_parse_failures` and
  the shared load pipeline returns a clean
  `Syntax error(s) in atom bodies of '<file>': atom '<name>': <detail>`
  for verify/check/build — non-zero exit, no panic.
- Call-site `requires` (and trait `param_constraints`) checks now assert the
  enclosing `if`/`else` branch guards from `path_cond_stack` before
  querying the solver — the same pattern the shift-range and
  div-by-zero checks already used. `libc::safe_free(ptr)` inside
  `if ptr >= 0` now verifies instead of failing with a spurious
  `ptr = -1` counterexample.
- Tests: `tests/test_if_else_required.rs` +
  `test_if_guard_requires.mm`, `test_if_missing_else_negative.mm`,
  `test_while_missing_invariant_negative.mm`,
  `test_task_group_bad_join_negative.mm`.
### 2026-09-20: array literals `let a = [e0, e1, …]` — parse, verify, codegen

- **`Expr::ArrayLit`** — a `[` at expression position (prefix) now parses an
  element list instead of falling through to the catch-all that silently
  produced `Expr::Number(0)`. `[]` alone cannot infer an element type, so it
  records a `syntax_failure` and emits a `__mumei_empty_array_literal`
  marker (the checked body-parse path turns it into a clean error, and the
  marker is unbound downstream if a caller ignores the diagnostics).
- **Verify** — the literal lowers to a fresh `Int -> Elem` store chain. A
  `let`/`assign` binding wires the name-keyed slots
  (`__z3_arr_<var>`, `len_<var>` = concrete `n`, `local_array_elem_types`)
  via the new shared `wire_array_slots` helper — the same helper now also
  wires **call arguments** (`head([7,8,9])` satisfies `requires: len(arr)>=1`)
  and the **`result` tail** (`atom … -> [i64] { [1,2,3] }` answers
  `ensures: forall(i,0,3, result[i]==i+1)`). Alias `let b = a` copies `len_a`.
  For `var` sources the wired array is the tracked `__z3_arr_<src>` chain —
  `env[src]` holds only the base const (stores never rewrite it), so
  `arr[0] = 9; let a = arr` now sees the post-store array in `a`/`result`/callee.
  Element sort is the *widest* across elements (Float > Real > Int; bool
  literals must be uniformly Bool) — a first-element probe mis-sorted
  `[1.0, 2.5, 4.0]` because Z3 numerals for whole floats report `Int`.
  Nested `[…[…]…]` and `["x","y"]` fail closed (element sorts Array/Seq
  unsupported — same frontier as `[Str]` array params).
- **Callee array stores now reach the caller model (unsoundness fix)** —
  a `[T]` argument hands the callee the `{len, ptr}` fat pointer, so
  `arr[i] = v` inside a callee lands in the caller-visible buffer; the
  verifier previously kept the caller's pre-call store chain and could
  "verify" stale claims like `a[0] == 1` after `mutate(a)`. Call sites now
  havoc the tracked chain (and every `let b = a` alias sharing its root) of
  args whose callee parameter may be stored through — detected by
  `atom_stores_to_array`, a depth-capped transitive scan over
  `Stmt::ArrayStore`/call-argument positions (unknown or deeply-nested
  callees assume mutation, fail closed). The same havoc is applied to the
  callee param's slot in `call_env` before `ensures` evaluation so
  `arr[i]` in a mutating callee's postcondition means post-call contents.
  Pure callees keep full precision — `head(a); a[0]` still knows `a`.
- **Codegen array call arguments emit the fat pointer** — a `[T]` argument
  previously emitted only the `len` i64 while the callee's signature took
  `{i64, ptr}`, producing invalid IR (`call i64 @bump(i64 %p_len)` against
  `declare i64 @bump({i64, ptr})`). Array args now build the `{i64, ptr}`
  aggregate via `insertvalue` from `array_ptrs` (or materialise a literal
  inline) — verified parseable by `llvm-as-17`.
- **While-loop havoc resets tracked array slots (unsoundness fix)** —
  `havoc_vars` rebound `env[name]` for loop-modified vars but left
  `__z3_arr_<name>`/`len_<name>` on the pre-loop store chain, so
  `let a = [1,2]; while …{ a = [3,4,5] }; a[0]` could "verify" the stale
  claim `result == 1`. Havoc now swaps in a fresh array const of the same
  element sort plus a fresh `len_` symbol; post-loop proofs need an
  `invariant:` pinning `len(a)` and/or elements.
- **Codegen** — `emit_array_literal` materialises the elements into an
  `alloca`'d `[n x elem]` with element-typed GEP stores (int→f64 widens via
  `sitofp`), returning the `(len, elem_ty, data_ptr)` fat pointer that
  `array_ptrs` already tracks. `let a = […]` registers `a` exactly like an
  `[T]` parameter; `let a = arr` now aliases the fat pointer too (was
  "Array 'a' not found as fat pointer parameter"). A `-> [T]` tail of
  `ArrayLit`/`Variable` rebuilds the `{i64, ptr}` return aggregate.
- **Pre-existing fix surfaced by this work** — `Token::FloatLit` Display
  printed `1.0` as `"1"`, and `collect_brace_body` re-lexes the atom body
  from token text, so every whole-valued float literal in a *body*
  (`let x = 1.0`) silently became `Expr::Number(1)`. Display now emits
  `{n:?}` so whole floats round-trip. (Clause text like `result == 1.0`
  was already collected losslessly.)
- Tests: `tests/test_array_literal.mm` (10 atoms: read/store/alias/f64/bool/
  reassign/tail-forall/call-arg/symbolic/…) + `tests/test_array_literal.rs`
  (+ `test_array_literal_negative.mm` — `a[3]` on a len-3 literal rejected).

- Backlog edges noted: rebinding an array name to a scalar (`a = 5`) leaves
  `__z3_arr_a`/`len_a` stale (same class as the `#603` alias edge — MIR has
  no reassign typecheck yet); `StringLit` re-quoting in `collect_brace_body`
  loses escapes (`"a\nb"`); struct-field scrutinees in `requires`/`ensures`
  clauses still lack declared-type resolution.

### 2026-09-20: counterexample report no longer flags translated builtins as uninterpreted

- `collect_expr_symbols` (spurious-CE detection) treated every `Expr::Call`
  to a name absent from `module_env.atoms` as an `uninterpreted_function`
  dependency — including translator-handled builtins (`len`, `forall`,
  `exists`, `matches`/`match_regex`/`re_match`, `sqrt`, `cast_to_int`, string
  predicates). A clause like `requires: len(arr) == 3` made genuine
  counterexamples get labeled "spurious — escalate to Lean" even though the
  solver had the real model.
- `is_translated_builtin` exempts those names, so genuine failures report as
  counterexamples again. Regression: `tests/negative/builtin_not_spurious.mm`
  + `tests/test_builtin_cex_label.rs`.

### 2026-09-20: `let a = arr` aliases share the tracked array (len + store history)

- `Stmt::Let`/`Stmt::Assign` with a bare `Variable` value now propagate the
  source's `__z3_arr_<name>` backing const and `len_<name>` symbol to the
  alias: `let a = arr` then `a[i]` reads/stores share `arr`'s constraint
  state. Previously the alias lowered to a fresh unconstrained array, so
  `a[0]` failed bounds checks even when `forall(i,0,n,arr[i]…)` pinned
  `len_arr >= n`.
- Chained aliases (`let b = a` where `a` aliases `arr`) propagate
  transitively. Arrays are Move types — `arr` is consumed by the alias, so
  post-move reads/writes go through the alias name.
- Tests: `tests/test_alias_probe.mm` (alias read/store/chain) +
  `tests/test_array_alias.rs`.

### 2026-09-20: clause-scope phantom names fail closed; unbound-check exemptions aligned

- `requires` / `ensures` / `invariant` / `forall_constraints` clauses that
  reference undeclared names now fail verification with
  `unresolved name(s) in <clause>: <names>` — the clause counterpart of the
  Phase-1h body check. A phantom name in `requires` made the precondition
  trivially satisfiable (vacuous verify); in `ensures` it produced spurious
  postcondition failures. Quantifier binders (`forall(i, ...)`), clause-local
  `let`s, match-arm bindings, `result` (ensures only), `true`/`false`, and
  module-level type/atom names are recognised as bound.
- Body-check follow-up (`unbound_names` exemptions): names of declared
  module items — enums (`Shape` in `Shape::Point`), structs, atoms
  (`atom_ref(name)`), type aliases, and effects (`FileWrite` in
  `perform FileWrite.write`) — no longer count as unbound variables.
  `consume x`/`ref x` params are bound under their bare identifier so `x`
  resolves in the body (the parser keeps the keyword in `Param.name`).
- Generic type-parameter items (`atom pipe<E>` etc.) are dropped from the
  post-monomorphization item list; their names are now registered in the
  module env anyway so references from other bodies stay resolvable.
- Surfaced phantom-name sites fixed honestly: `std/{compliance,settlement,
  container/verified_vector}.mm` and ten `tests/*.mm` files referenced `arr`
  (or `brr`) in requires/body without declaring it — they now declare
  `arr: [i64]` params (**signature changes**, e.g.
  `verify_all_transactions_compliant(arr, n, limit)`). `negative/*.mm`
  fixtures declare their arrays so they fail on the intended violation.
- `tests/test_untyped_array_access.mm::uses_untyped_array` declares
  `arr: i64` (annotated but non-`[T]`) — the `untyped_array_access`
  diagnostic still fires; fully-undeclared names are now a hard error.
- `tests/effect_polymorphism_basic.mm::main` called `pipe<FileWrite>(..)` —
  generic call-site syntax does not exist (parses as a comparison chain);
  it now calls `writer(42)` directly.
- Tests: `tests/negative/clause_unbound_name.mm` +
  `tests/test_clause_unbound_name.rs`.

### 2026-09-20: unbound-check follow-up — lambda params bound; bogus generic-call syntax surfaced

- `HirExpr::Lambda` lowering now registers the lambda's parameters as MIR
  locals (with their declared types) before lowering the body and restores
  outer bindings afterwards. Previously `|a| a` left `a` unbound, so the new
  unbound check reported the parameter itself. Lambda bodies that call the
  lambda indirectly (`call(f, x)` on a `let`-bound lambda) still fail closed
  with a spurious-counterexample report — indirect lambda calls are
  uninterpreted, a pre-existing verifier limit.
- `tests/effect_polymorphism_mixed.mm::main` called `apply<i64, Network>(..)`
  — explicit type-argument call syntax does not exist; it mis-parsed as the
  comparison `apply < i64` and verified vacuously through the phantom-local
  path. The atom now calls `net_fn(42)` so the effect-polymorphism path is
  exercised for real. Generic-atom call sites remain unsupported (both
  explicit `<T, E>` args and inference-only calls lower to uninterpreted
  calls).

### 2026-09-20: MIR unbound-variable check fails closed (phantom `Local(0)` fix)

- `LowerCtx::lookup_var` silently aliased every unbound name to `Local(0)`
  (the atom's first local): a mis-parsed or mistyped name — e.g. a bare
  `task` used outside a `task`/`task_group` tail — bound to the first
  parameter and move analysis then reported phantom `use of moved value`
  / `ConflictingMerge` violations on an innocent local.
- Unbound names now get a dedicated `__unbound:<name>` local recorded in
  `MirBody::unbound_names`; Phase 1h fails verification with
  `unresolved variable(s) in body: <names>` before move analysis runs.
  `result` (the implicit named return) and bare nullary enum variants
  (`Red`) are exempt — they are legal unbound idents.
- Surfaced pre-existing phantom bindings in `std/list.mm`: six fold/sort
  atoms referenced `arr[i]` without declaring `arr` (vacuous-verified
  against an unconstrained Z3 array). They now declare `arr: [i64]` —
  a **signature change**: `fold_sum(n)` is `fold_sum(arr, n)`, etc.
- Clause-scope references (e.g. `forall(i, 0, n, arr[i] >= 0)` in
  `requires` without a body/param `arr`) still verify against a fresh
  unconstrained array — the same pre-existing leniency, unchanged.
- Tests: `tests/test_mir_unbound_variable{,_negative}.{mm,rs}`.

### 2026-09-20: `[f64]`/`[bool]`/`[str]` arrays lower to fat pointers in codegen

- `resolve_param_type`/`resolve_return_type` only recognized
  `[i64]` as the `{ i64 len, T* data }` fat pointer; `[f64]`/`[bool]`/
  `[str]` params fell through to `i64`, so `arr[i]` failed codegen with
  `Array 'arr' not found as fat pointer parameter` even though the same
  code verified. Any `LoweredType::Array` now lowers to the fat pointer.
- `array_ptrs` is now `(len, elem_ty, data)` — the declared element type
  (`array_elem_llvm_type`: `f64`→double, `str`→ptr, bool/other→i64 —
  bool keeps the i64 convention) drives the GEP/load/store in
  `ArrayAccess` and `ArrayStore` instead of a hardcoded `i64`. Storing an
  integer into a `[f64]` emits `sitofp` (`arr[0] = 42` → `store double
  4.2e+01`); other mismatches go through `bitpreserve_cast` or a clean
  codegen error. Task bodies capture arrays with their element type, so
  the inner fat pointer is rebuilt correctly.
- Array returns now rebuild the fat pointer: a tail `arr` emits
  `insertvalue` len+data into `{ i64, ptr }` and `ret`s it. Previously an
  array-typed return emitted `ret i64 %arr_len` under a `{i64, ptr}`
  signature — invalid IR (and on `[i64]` even a silently-wrong len-only
  `i64` return). Non-array tails under an array return type now fail with
  a clean codegen error (e.g. `let a = arr; a` aliases and array
  literals are not yet supported in HIR).
- `test_polymorphic_array.mm`'s `test_i64_array` declared no `arr`
  parameter at all — the phantom name verified vacuously against an
  unconstrained Z3 array — now `arr: [i64]` like its siblings; the file
  builds end-to-end (`mumei build --emit llvm-ir`) for the first time.

### 2026-09-20: lowercase `qual::Variant` patterns parse as qualified paths

- `parse_pattern` folded `::`-separated path segments only for uppercase
  idents, so `mine::Cons(v)` bound `mine` as a variable pattern and
  orphaned `::Cons(v)` into the arm tail — the qualifier was silently
  dropped (and the arm could misbind or mis-verify). `::` folding is now
  case-independent: any `ident::seg` path parses as a qualified variant
  reference — lowercase qualifiers resolve by leaf name through the same
  module-path semantics as before.
- Tests: `test_pattern_lowercase_qual.mm` — lowercase qualifier binds the
  payload; unknown module qualifier resolves by leaf.

### 2026-09-20: match arm bindings stay arm-local (verify)

- `merge_arm_env_into` folded every differing key of the arm env into the
  post-match env, so names introduced by the arm — pattern bindings and
  `let`s — leaked outward. A pattern variable shadowing an outer `let`
  (`let x = 99; match p { P(x, b) => … }`) left `x` bound to the payload
  after the match, and an arm-body `let` shadowing an outer name folded
  back as if it were an assignment.
- The merge now skips the arm-local name set: names collected from the
  arm's pattern (`collect_pattern_bindings`, now `pub(crate)`) plus `let`
  names anywhere in the arm body whose envs reach the arm env (blocks,
  `if` branches, `acquire`/`task`/`task_group` bodies — loop bodies and
  inner match arms run on cloned envs and are excluded deliberately).
  Real `Assign`s to pre-existing variables still fold under the arm
  condition, so `match` bodies can update outer state as before.
- Known edge (pre-existing, unchanged by this fix): an arm that assigns an
  outer name and *then* declares a same-named `let` (`{ x = 7; let x = 9 }`)
  reports the pre-match value for `x` after the match — the outer write is
  dropped instead of surviving as `7`. Before this fix the same program
  leaked the shadow value `9`, so the pattern was already wrong; the fix
  changes which wrong answer it produces. Splitting outer writes from
  shadowed writes for one name needs ordered env tracking — backlog.
- Tests: `test_match_arm_scoping.mm` (pattern shadow, let shadow,
  outer-assign fold), `test_match_arm_scoping_negative.mm` (a write to a
  shadowed name must not reach the post-match env).

### 2026-09-20: fragment classifier resolves match owners via declared enum types

- `detect_logic_fragment_tags` now threads a declared-enum-type
  environment through `stmt_has_inductive_shape` /
  `expr_has_inductive_shape`: parameters seed it and `let`/`assign`
  bindings extend it (`expr_enum_name` resolves `E::V(..)`/`E::V`
  constructors, enum-typed variables, enum-returning atom calls, and
  `if`/`match` whose branches agree). The environment is scoped — blocks
  clone it, arm/branch/loop bodies do not leak their `let`s back out.
- A `match` arm's variant owner now resolves via
  `ModuleEnv::resolve_variant_owner_by_hint(variant_name, hint)` where
  `hint` is the scrutinee's inferred declared type. Previously a bare
  variant name colliding across enums with different tags (e.g. `Ok`
  declared by both `R1` and `R2`) was irresolvable and the atom kept the
  `inductive_data_type` tag even though the finite-ADT datatype path
  verifies it natively — `match r { Ok(v) => …, Err => … }` on `r: R1`
  (or on `let r = R1::Ok(..)`) now stays in the decidable fragment.
  Unresolvable owners still keep the tag (the verifier fails closed).
- `resolve_variant_owner_deterministic` removed — its only caller was the
  classifier, now on the hint-aware `resolve_variant_owner_by_hint`.
- Tests: `test_colliding_variant_uses_declared_param_type`,
  `test_colliding_variant_uses_let_binding_type`.

### 2026-09-20: MIR match pattern bindings + merge-aware move analysis

- **MIR lowering** (`mumei-core/src/mir.rs`): `match` arm patterns now emit
  real locals — `Variable` binds the scrutinee (`Rvalue::Use`), `Variant`
  field patterns bind positional `Rvalue::FieldAccess` projections (nested
  variants recurse through a temporary). Previously pattern-bound names had
  no `var_map` entry, so `lookup_var` fell back to `Local(0)` — the first
  local — making `let q = p; match q { Mk(a,s,f) => a+s+f }` a spurious
  "use of moved value `p`" UseAfterMove. Bindings are scoped per arm
  (`var_map` saved/restored) so a pattern variable shadowing an outer name
  does not leak past the arm or into sibling arms.
- **MIR binding types** (`mumei-core/src/mir.rs`): pattern-bound locals now
  carry the variant field's declared type (resolved through `enum_defs`,
  `Self` → the owning enum), and `infer_hir_ty` resolves a `match` arm's
  tail variable to that same field type. An `i64` payload binding is
  therefore Copy — `let r = match p { P(a,b) => a }; let m = r` no longer
  reports `r` as moved — while `Str` payloads stay Move and still trigger
  `UseAfterMove`/`ConflictingMerge`.
- **Move analysis** (`move_analysis.rs`): a `ConflictingMerge` is now only
  reported when the divergent local is live at the merge block
  (`liveness.live_in`). A local moved on one branch but never used again
  (`let r = …; if c { r } else { 0 }`) is dead on every continuation path —
  the divergent ownership is unobservable — so it is no longer a violation.
  Conflicts on locals used after the merge are unchanged, and the merged
  state still marks them dead so later uses fail as UseAfterMove.
  `analyze_moves` computes liveness internally (no signature change); the
  executor additionally runs `compute_liveness` + `insert_drops` before
  analysis so scope-end drops are explicit.
- **`infer_hir_ty`** gained a `HirExpr::Match` arm (infers the result type
  from arm tail expressions) so `let r = match …` bindings of scalar
  results are Copy rather than conservatively Move.
- Tests: `test_move_analysis_merge_unused_move` (unit),
  `test_mir_match_bindings{,_negative}.mm` + `test_mir_match_bindings.rs`.
  `test_move_analysis_conflicting_merge` updated — its merge block now
  returns the moved local so the conflict is observable.
- Known adjacent gap (separate layer, pre-existing): the *verifier* (Phase
  5, HIR executor) also leaks pattern bindings past the match — `let x = 99;
  match p { P(x,b) => … }; if x > 0 …` sees `x` as the arm payload after the
  match, not the outer `x`. MIR now scopes correctly; the spec-side
  environment needs the same treatment.

### 2026-09-20: prefix `!` (logical not) parses in expressions and spec clauses

- `!e` desugars to `if e { false } else { true }` at parse time — the lexer
  already produced `Token::Bang`, but `parse_prefix` had no arm for it, so
  `!x` silently fell through the catch-all to `Number(0)` and the operand
  token was left dangling. A relational desugar (`e == false`) is not used
  because the comparison-chain normalizer would flatten `!(a < b)` into
  `a < b && b == false`.
- Works in bodies (`if !(b == 0)`), `let` initializers, `requires` /
  `ensures` / `invariant` clauses, and match-arm guards. The operand must
  lower to Bool — `!n` on an `i64` fails closed with "If condition must be
  boolean" (same discipline as `&&`/`||`), and codegen emits the 0/1
  branch identical to `if e { 0 } else { 1 }`.
- Tests: `tests/test_bang_not{,_negative}.mm` + `test_bang_not.rs`.

### 2026-09-19: `match` on `let`-bound enum values resolves the declared type

- **Verify** (`mumei-core`): a `let`/`assign` binding now records the inferred
  declared enum type of its value in `VCtx.local_enum_types` —
  `infer_expr_enum_name` resolves `E::V(..)`/`E::V` constructors, enum-typed
  variables and params, `if`/block tails whose branches agree, `match`
  expressions whose arms agree, and calls to atoms declared to return an
  enum. `match e` after `let e = IntList::Nil` resolves `Cons`/`Nil` to
  `IntList` deterministically instead of failing "Ambiguous enum variant"
  against the prelude `List` (whose `Cons` has a different tag). Rebinding
  to a value with no inferable enum type clears the entry.
- **Codegen** (`mumei-emit-llvm`): `HirStmt::Let` accepts an inferred type
  that resolves to an enum (not only a struct), and `infer_struct_type_name`
  types `if`/`else` expressions whose branches agree — `let e = if c {
  Mine::Cons(1) } else { Mine::Nil }; match e` now emits the match instead
  of erroring ambiguously.
- **Branch scoping**: the inferred-type map is now scoped like the value
  env — `if`/`else` branches run on snapshots and keep only entries both
  branches agree on, and `while`-loop step/termination checks restore the
  map so a loop-body `let` cannot leak a type onto outer bindings.
- **Qualified arm patterns** (`parser` + resolvers): `match e {
  Mine::Yes(v) => .. }` folds `E::V` into the arm's variant name; the
  qualifier pins the owning enum and must agree with the target's declared
  type — `match e { Other::V => .. }` on `e: Mine` fails closed with a
  "belongs to enum" error instead of silently matching `Mine`'s `V`.
  Previously the qualifier was silently dropped (a `Mine::Yes` arm parsed
  as a dead `Mine` arm plus a bare `Yes` arm), and `variant_owners`
  lookups only matched the leaf segment.
- Tests: `test_datatype_enum.mm` gains `let_bound_ctor_match` (recursive
  `IntList` let-bound through `Nil`, matched against colliding prelude
  variants), plus `test_enum_qualified_pattern{,_negative}.mm` covering
  qualified arms on datatype, Int-tag, and let-bound targets.

---

### 2026-09-19: enum parameters bind whole values; `==`/`!=` on enums is deep equality

- **Enum parameters were masquerading as fat-pointer arrays** (`driver.rs`):
  an atom parameter declared with an enum type used to be split as `{ ptr, len }`,
  binding only field 0 (the tag) in `variables`. Three latent bugs followed:
  `match m { Cons(v) => v }` bound `v` to `0` instead of the payload (the
  verifier proved the payload-selector semantics — a silent verify/codegen
  divergence), `a == b` compared the tag alone, and forwarding the parameter
  to a callee passed `i64` where `{ i64, … }` was expected. Parameters now
  check the declared enum too and bind the whole tagged-union struct.
- **Deep equality for same-enum operands** (`expr_emit.rs` BinaryOp): `==`/`!=`
  between two values of the same enum type emit a tag compare AND-ed with a
  per-payload-slot compare (`icmp`/`fcmp oeq`/`mumei_str_eq` for int, float,
  and `Str` slots), `zext`ed to `i64` — matching the verifier's deep datatype
  equality (P10-C). `undef` slots of unit variants are skipped (`and` with
  `undef` would poison the conjunction). Different enum types or struct
  operands still fail with a clean codegen error.
- **`len()` on a non-array binding is now a clean codegen error** instead of a
  silently emitted `i64 0`: `len(m)` on an enum/struct/`Str` value, or
  `len(a)` on a `let`-bound array literal, previously compiled to
  `ret i64 0` — wrong code. Verified before fix that real array parameters
  (fat pointers) keep working.
- Tests: `test_codegen_enum_resolution` gains deep-equality,
  struct-still-errors, payload-binding, and `len`-error cases; SPEC_GUIDE's
  tagged-union section documents the semantics and the fixed parameter bugs.

---

### 2026-09-19: docs-sync — V1-A〜V1-D sections rewritten to implementation reality

- `CROSS_PROJECT_ROADMAP.md`: the "現状のギャップ / 追加すべき機能 / 実装ファイル"
  blocks for V1-A〜V1-D still described the planned surface (`verify-spec`,
  `code_verifier.py`, `verify_spec_soundness`, `check_spec_satisfiability`,
  `verify_spec_code_conformance`) as unimplemented. Rewritten to the actual
  implementation: `audit` / `validate-spec` / `validate-code` /
  `validate-spec-to-code` / `validate-code-to-spec` / `verify-conformance` /
  `verify-traceability` CLIs and the `check_spec_health` /
  `check_spec_contradiction` / `validate_nl_spec` / `validate_code` /
  `validate_spec_to_code` / `validate_code_to_spec` / `verify_conformance` /
  `verify_code_spec_traceability` / `verify_foreign_code` MCP tools. Remaining
  honest gaps: V1-A-2 domain-template completeness warnings and V1-B-3 fix-diff
  auto-generation.

---

# 📝 Changelog

---

### 2026-09-19: enum constructor expressions reach codegen (`E::V(..)` / `E::V`)

- **HIR lowering** (`hir.rs`): qualified constructor calls `E::V(args)` lower
  to `VariantInit` when the qualifier is a known enum declaring the variant —
  a known atom name still wins, and module paths (`mod::f(..)`) or method
  calls (`obj.f(..)`) stay `Call`. The `.`-spelled call form is deliberately
  not converted: verification rejects `E.V(..)` as an unknown function, so
  converting it would let codegen accept a program the verifier refused.
- **Codegen** (`mumei-emit-llvm`): the `VariantInit` emission is extracted to
  `emit_enum_variant_init` (tag `insertvalue` + per-slot `bitpreserve`
  payloads) and shared by two sites — the `VariantInit` arm and the
  `FieldAccess` arm, where an unbound `E::V` / `E.V` unit variant constructs
  the value (a *bound* variable named like the enum keeps field-access
  semantics, matching the verifier's `env.contains_key` shadow precedence;
  `let m = Mine::Nil` also records `m: Mine` in `var_types` so a later
  `match m` resolves the owner). Two fail-closed guards: constructing a
  recursive enum errors cleanly (`enum 'IntList' is recursive`) instead of
  recursing forever in the eager `enum_llvm_type`, and an arity/unknown-
  variant mismatch is an explicit codegen error rather than silent `undef`
  payload (verification rejects both before codegen is reached, so the guard
  is defense-in-depth). Binary operators on aggregate values (`m == Mine::Nil`)
  are a clean codegen error instead of an inkwell `into_int_value` panic;
  `a == b` between enum-typed parameters keeps the pre-existing tag-field
  comparison (payloads are not compared — a documented divergence from the
  verifier's deep datatype equality).
- **Tests**: `test_codegen_enum_resolution.rs` +5 — qualified payload/unit
  ctors emit the owning enum's tag under a prelude `Cons` collision, a
  `let`-bound unit ctor types the owner for `match`, ctor values flow into
  match targets and callee params, enum equality errors cleanly, and a
  recursive ctor fails cleanly.
- **Docs**: `SPEC_GUIDE.md` documents constructor support and its limits
  (recursive enums, positional union payload slots, mixed `Str`/`f64` slots).

---

### 2026-09-19: deterministic variant-owner resolution reaches HIR lowering and LLVM codegen

- **`ModuleEnv::resolve_variant_owner_by_hint`** (`module_env.rs`): the
  verify-side deterministic resolution rule is now available without a Z3
  context — declared-type hint wins, sole/agreeing owners resolve, truly
  ambiguous names error listing the owners.
- **HIR lowering** (`hir.rs`): a bare `Name(args)` call converts to
  `VariantInit` only when the owner is unambiguous (sole owner or agreeing
  signatures) — a colliding bare name stays a `Call` and fails closed
  downstream instead of silently binding to a per-process HashMap pick.
- **LLVM codegen** (`mumei-emit-llvm`): `compile_pattern_test`,
  `bind_pattern_variables`, and the payload extractors resolve the owning
  enum through the match target's declared type — a bare parameter via
  `var_types` (which now records enum-typed parameters, not just structs),
  a `th.t` field access via the struct field's declared type, and other
  scrutinees via `infer_expr_type_name`. Nested variant field patterns
  propagate the field's declared type (`Self` resolves to the owner).
  Before this, `mumei build` could emit tag comparisons for a different
  enum than the one the verifier used when variant names collided
  (e.g. a user `enum Mine { Cons(i64), Nil }` vs the prelude `List`),
  silently diverging compiled code from verified semantics.
- **Tests**: `tests/test_codegen_enum_resolution.rs` pins the emitted tag
  constants for a prelude-colliding `match` on a declared parameter and on
  a struct field; 5 `ModuleEnv` unit tests cover hint wins, hint-misses,
  conflicting-tag ambiguity, agreeing signatures, and sole/unknown owners.
- **Docs**: `SPEC_GUIDE.md` "Finite enums and tagged unions" notes that
  codegen applies the same declared-type rule when emitting tag checks.

---

### 2026-09-19: parser — unknown atom-clause keywords are a checked-parse error

- **`mumei-core/src/parser/item.rs`**: the atom clause loop's catch-all
  silently skipped unrecognized tokens, so a malformed atom written as
  `atom name\n  inputs: x: i64\n  requires: true; …` parsed with zero
  params and the `inputs:`/`x:` lines dropped — the atom then **verified
  vacuously** (even `ensures: result >= 999` passed). The loop now records
  a `syntax_failure` for any word-like token followed by `:` that isn't a
  known clause keyword, so `parse_module_from_source_checked`
  (`verify`/`check`/`build` via `pipeline.rs`) rejects the file with
  `unknown atom clause keyword 'inputs:'` while the tolerant `parse_module`
  path (LSP) still recovers.
- **`mumei-core/src/parser/mod.rs`**: `ParseContext::syntax_failure` —
  non-`expect` syntax errors join `expect_failures`; `Token::is_word_like`
  covers `Ident` and alphabetic keyword tokens.
- Tests: `unknown_atom_clause_keyword_is_a_checked_parse_error` +
  `known_atom_clauses_do_not_fail_checked_parse`.

---

### 2026-09-18: P10-C — finite enums verify on native Z3 datatype sorts

- **`mumei-core/src/verification/support/datatype.rs` (new)**: a finite,
  non-recursive, non-generic enum whose payload fields all resolve to
  `i64`/`f64`/`Str`/`bool` lowers to a real Z3 `DatatypeSort` — variants are
  constructors with `is-<Variant>` testers and per-field selectors of the
  payload's true sort. Sorts are cached per context (`VCtx::enum_sorts`) so
  every use shares one datatype declaration.
- **Param/result seeding** (`param_z3_value_for_vc`): enum-typed params,
  `result`, and callee return placeholders in spec_validation, vacuity,
  call_graph, executor, and call-result seeding become `Datatype` consts.
  Enums with recursive/generic/enum/struct/array payloads stay on the Int-tag
  path.
- **`match` on datatype targets** (`pattern.rs`, `expr.rs`): arm coverage is
  the tester disjunction — `¬∨is_<V>(target)` UNSAT by the datatype
  completeness axiom — and a missing arm reports the constructor by name
  (`value = Blue -- no matching arm`). Field patterns bind to real selector
  applications, so `s == Named("hi")` proves `n == "hi"` in the `Named(n)`
  arm. `==`/`!=` between same-sort datatype operands is supported; ctor
  expressions `E::V(args)`, `E::V`, and bare `V` construct datatype values.
- **Fragment boundary** (`fragment.rs`): finite-ADT enum params and `match`
  expressions on finite ADTs no longer tag `inductive_data_type` — they stay
  in the decidable fragment. Recursive enums, generic enums, non-scalar
  payloads, and scalar-only `match`es keep the tag (Lean 4 delegation).
- **Tests**: `tests/test_datatype_enum{,_negative}.mm` + CLI harness (7 atoms
  incl. Str/f64/bool payload selectors, requires-side ctor equality, and a
  recursive-enum Int-tag pin); 6 fragment-classification unit tests.
- **Review hardening (self-review rounds 1–6)**: empty enums keep the
  Int-tag path (`DatatypeBuilder` panics on zero variants);
  `variant_selector_apply` indexes accessors safely; ctor misuse (arity
  mismatch, non-finite ctor, unknown variant on a known enum) is a hard
  `spec_lowering_failed` instead of a silently-skipped clause; non-finite
  `E::V` resolves to the tag index; comparing two different enum sorts is a
  spec error. **Variant-owner resolution is now deterministic** —
  `module_env.enums` is a `HashMap`, so a bare `Cons` pattern previously
  picked its tag index from whichever of `IntList`/prelude `List` came first
  in the hash order (same file verifying or failing per process).
  `resolve_variant_owner` resolves via the match target's declared type,
  accepts the unambiguous case, and fails closed when owners disagree;
  `detect_enum_from_arms`, counterexample decoding, bare-variant ctor
  errors, and fragment classification follow the same rule. Declared-type
  hints reach `match result` (the executor rebinds `result` to the body
  value, so the const name is lost — the hint comes from the scrutinee
  expression), bound recursive tails (`__proj_{Enum}_{Variant}_{i}`
  projector names carry the enum), and struct-field targets (`match th.t`
  resolves `th_t` against `th: Thermo`'s field type, including nested
  struct paths).
- **Tests**: `tests/test_datatype_enum{,_negative}.mm` + CLI harness (7 atoms
  incl. Str/f64/bool payload selectors, requires-side ctor equality, and a
  recursive-enum Int-tag pin); `test_enum_variant_resolution{,_negative}.mm`
  pins declared-type disambiguation and the fail-closed ambiguity error;
  6 fragment-classification unit tests.
- **Docs**: `SPEC_GUIDE.md` gains "Finite enums and tagged unions";
  `ROADMAP.md` marks P10-C complete.

---

### 2026-09-19: P10-B — regex contracts compile to Z3 RegLan (`str.in_re`)

- **`mumei-core/src/verification/support/reglan.rs` (new)**: a mini-compiler
  lowers the Rust `regex` syntax used by `matches` / `match_regex` /
  `re_match` literal patterns to native Z3 `Regexp` expressions. Substring
  (`is_match`) semantics are reconstructed as `Σ*·re·Σ*` with the `Σ*` elided
  on `^`-/`$`-anchored ends. Supported fragment: literals, concat, `|`, `()`,
  `*`/`+`/`?` (lazy included), `{n}`/`{n,}`/`{n,m}` (bounds ≤ 64), `[…]` /
  `[^…]` classes, `\d \w \s` (and `\D \W \S` complements), `\n \r \t`,
  `\xHH`, escaped metacharacters, `.` (any ASCII char except `\n`), and
  outermost anchors. `re.range` bounds above U+007F collapse in Z3 — range
  bounds past the ASCII plane are rejected as unsupported instead.
- **`effects.rs` where-clauses**: `matches(param, "pat")` now compiles to
  `param.in_re re` first; the previous prefix/suffix/contains approximations
  remain as a fallback for patterns outside the fragment.
- **`translator/expr.rs`**: `matches`/`match_regex`/`re_match` calls in
  atom contracts lower to `str.regex_matches(...)`. Non-literal patterns and
  uncompilable constructs are hard verification errors — a silently dropped
  `ensures` clause could otherwise report `verified` unchecked (偽陰性).
- **Fragment tagging** (`fragment.rs`, `proof_cert/validation.rs`):
  compilable `matches(`/`match_regex(`/`re_match(` calls no longer produce
  the `regex_semantics` tag or the `regex_semantics_require_manual_lemma`
  reason — both are kept only for patterns outside the decidable fragment
  (lookarounds, backreferences, inline flags, interior anchors, `\b`, …).
  `detects_regex_semantics` fixture coverage retained via `regex_match`.
- **Docs**: `docs/SPEC_GUIDE.md` gained a "String and regular-expression
  constraints" section describing the decidable fragment and the Lean
  delegation boundary; `docs/ROADMAP.md` marks P10-B complete.

---

### 2026-09-06: v0.6.19 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.18` to
  `0.6.19` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.19`, along with the Homebrew formula template and
  `install.sh` help examples.

---

### 2026-08-31: v0.6.18 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.17` to
  `0.6.18` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.18`, along with the Homebrew formula template and
  `install.sh` help examples.

---

### 2026-08-30: v0.6.17 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.16` to
  `0.6.17` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag before tagging.
- **Install references**: synced the README and README_JA pinned install
  examples on `v0.6.17`, along with the Homebrew formula template and
  `install.sh` help examples.

---

### 2026-08-30: Z3 toolchain 4.13.4 → 5.1.0

- **Z3 5.1.0**: `mumei setup` and the Windows release job now install Z3 5.1.0,
  which brings the rewritten monadic regex solver plus soundness fixes in
  strings, quantified arrays, and bit-vectors — including cases that previously
  returned a spurious `unknown`.
- **Release-specific archive names**: upstream names each prebuilt archive after
  its build image and changes the suffix every release, so `src/setup.rs` no
  longer hard-codes `osx-13.7.1` / `glibc-2.35`; the OS, glibc suffixes, and
  minimum glibc are pinned per release in `Z3Build`. This also fixes the Linux
  aarch64 URL, which pointed at a `glibc-2.35` archive that upstream never
  published for 4.13.4 (`arm64` builds ship as `glibc-2.34`).
- **glibc fallback**: the 5.1.0 Linux archives import symbols up to
  `GLIBC_2.38`, so `mumei setup` detects the host glibc and installs Z3 4.14.1
  (`GLIBC_2.34`) on older distros instead of downloading an unusable binary.
  Hosts below even that floor, and hosts where the libc cannot be identified,
  no longer get a silently broken install.
- **`Z3_SYS_Z3_LIB_DIR` fix**: the generated `~/.mumei/env` pointed at
  `<toolchain>/lib`, which upstream archives do not contain — `libz3.so` and
  `libz3.a` sit in `bin/`. Linking against the `mumei setup` toolchain could
  not have worked. The env script now also exports a loader search path
  (`LD_LIBRARY_PATH` / `DYLD_FALLBACK_LIBRARY_PATH`), since `z3-sys` links
  libz3 dynamically, and omits every Z3 export when no bundled build is usable
  instead of shadowing the system install with dead paths.
- **Install verification**: `verify_installation` reported `✅` for any binary
  that merely spawned, so a prebuilt `z3`/`llc` that dies on a missing shared
  library printed a blank version as success; it now checks the exit status and
  surfaces the loader error. The "already installed" short-circuit checks for
  `bin/z3` rather than the directory, so a truncated toolchain re-installs.
- **Bindings unchanged**: `z3` 0.12 / `z3-sys` 0.8 build and pass the full
  `mumei-core` suite against libz3 5.1.0; the only C API removal in 5.x is
  unused by Mumei, so no crate upgrade (and no `Context` API migration) is
  needed.

---

### 2026-08-30: v0.6.16 release version bump

- **Workspace and member crate versions**: bumped versions from `0.6.12` to
  `0.6.16` so `mumei --version`, `mumei inspect`, and proof-certificate
  `mumei_version` match the release tag.
- **Release-tag consistency**: v0.6.13–v0.6.15 shipped while the manifests
  still said `0.6.12`, leaving `std-proof-bundle.json`'s tag-derived
  `mumei_version` inconsistent with the certificates inside it.
- **Install examples**: unified the README and README_JA pinned install
  examples on `v0.6.16`.
- **Release templates**: synced the Homebrew formula template and
  `install.sh` help examples.

---

### 2026-07-17: M2 trusted-atom reduction docs-sync + sorted-map regression certificates

- **Trusted-atom inventory sync**: `docs/TRUSTED_ATOMS.md` and
  `std/container/README.md` still described `std/container/sorted_map.mm::sorted_map_insert`
  as `trusted`, but its `trusted` body was already removed and the atom is now
  fully Z3-verified (append-at-end array-store obligation lowered to an explicit
  index range `0..map_len`, escalating to mumei-lean on `unknown`). Both docs now
  report **0 trusted atoms** in `std/` and mark Priority 2 complete.
- **Regression certificates**: added `tests/test_sorted_map_regression.mm`
  pinning the append (`keys[map_len] = key` preserves sortedness), remove-tail,
  and no-op removal proofs; wired into `build_and_run.sh` as a regression gate.
- **STDLIB_METRICS regeneration**: regenerated `docs/STDLIB_METRICS.md` with the
  mumei binary — 58 modules, 339 atoms (339 proven · 0 trusted), health 1.000.

---

### 2026-07-06: Trusted atom reduction, benchmark suite, and CROSS_PROJECT_ROADMAP sync

- **Trusted atom reduction**: removed `trusted` from `std/sorted_map.mm` atoms now that the Z3-decidable fragment covers their contracts; overall trusted-atom count reduced across the standard library.
- **Benchmark suite**: added `benchmarks/` directory with Dafny-style and SV-COMP-style verification benchmarks for comparing Z3 solver performance across contract styles; benchmark atom regex now supports `async` prefix atoms.
- **STDLIB_METRICS auto-update**: regenerated `docs/STDLIB_METRICS.md` with current atom/trusted counts using the mumei binary.
- **CROSS_PROJECT_ROADMAP sync**: updated `docs/CROSS_PROJECT_ROADMAP.md` to reflect translator v2 completion, `sorted_map` trusted atom removal, benchmark suite addition, and OTel Phase 1 status.

---

### 2026-07-05: P15 OpenTelemetry distributed tracing and OTel upgrade

- **P15 OpenTelemetry distributed tracing with TRACEPARENT propagation** (commit `1cd6117`): when built with `cargo build --features otel` and run with `OTEL_ENABLED=true`, `mumei verify` exports spans via OTLP. If `TRACEPARENT` is set in the environment (W3C Trace Context), the Rust spans become children of the caller's trace — enabling end-to-end distributed tracing from `mumei-agent` through the Z3 verification pipeline. Z3 span placement moved after early returns; `cli_timeout_ms` defaults to `-1` for unset.
- **OTel opentelemetry-rust 0.27→0.32 upgrade** (commit `2a4143a`): upgraded `opentelemetry-rust` from 0.27 to 0.32 so that W3C traceparent `flags=03` is accepted instead of silently rejected. This resolves W3C Trace Context interoperability when `mumei-agent` injects `TRACEPARENT` with both `sampled` and `random` flags.
- **CI pages deploy retry** (commit `0fc2097`): `deploy-pages` GitHub Actions step now retries on transient "Deployment failed" errors.
- **Roadmap docs sync**: updated `docs/ROADMAP.md` to note the opentelemetry 0.32 requirement and OTLP/HTTP endpoint for P15 trace penetration; added reference to mumei-agent's P15 OTLP stack and `OBSERVABILITY.md` for end-to-end trace verification.

---

### 2026-06-30: MCJIT→ORC docs-sync completion and sort ascending Lean escalation path

- **MCJIT→ORC docs-sync**: removed residual `(migrated from MCJIT)` parentheticals from `docs/ROADMAP.md` and `docs/CROSS_PROJECT_ROADMAP.md`; only the strikethrough+Resolved entry in Known Limitations remains as historical context.
- **Sort ascending Lean escalation fixture**: `tests/fixtures/sort_ascending.mm::verified_insertion_sort_ascending` provides an atom whose `forall(i, 0, n-1, arr[i] <= arr[i+1])` ensures triggers Z3 `unknown` (Array+forall quantifier timeout), making it a Lean escalation candidate. The mumei-lean bridge connects this to `MumeiLean.Sort.insertion_sort_ascending_bridge` backed by mathlib's `List.Sorted`.
- **Live generated theorem coverage**: updated from four to **five** paths across `README.md`, `docs/CROSS_PROJECT_ROADMAP.md`, and `docs/ROADMAP.md`.

---

### 2026-06-28: core-seeded deterministic forge and Lean bridge paths

- **vStd core predicates forge**: added `std/core_predicates.mm` from
  `forge_tasks/vstd_core_predicates.json` with explicit atom bodies and
  `deterministic_bodies: true`; `safe_index_or_zero`, `is_nonzero_flag`, and
  `preserve_safe_index` verify in the Z3-decidable fragment with no Lean
  escalation.
- **vStd core guards forge**: added `std/core_guards.mm` from
  `forge_tasks/vstd_core_guards.json` with explicit atom bodies and
  `deterministic_bodies: true`; `is_in_bounds`, `safe_abs_diff`,
  `clamp_to_positive`, and `both_positive` verify in the Z3-decidable
  fragment with no Lean escalation.
- **Crypto live Lean bridge fixture**: documented the third live generated
  theorem path, `std/crypto/primitives.mm::constant_time_eq_flag`, which lowers
  braced conditional body semantics to
  `Generated.Std.Crypto.Primitives.constant_time_eq_flag_correct` and exports
  `known_witness_used = false`.
- **Algebra finite-field live Lean bridge fixture**: documented the fourth live
  generated theorem path, `std/algebra/finite_field.mm::ff_zero_eq_zero`, which
  emits a mumei proof-certificate atom with `z3_result_class = "unknown"` for
  `ff_eq(result, 0, p)`, then lowers `ff_zero(p)` body semantics to
  `Generated.Std.Algebra.Finite_field.ff_zero_eq_zero_correct` and exports
  `known_witness_used = false`.

---

### 2026-06-28: vStd crypto primitives forge verification

- **vStd crypto primitives forge**: added `std/crypto/primitives.mm` from `forge_tasks/vstd_crypto_primitives.json` with `is_valid_key_len`, `is_valid_nonce_len`, `constant_time_eq_flag`, and `digest_len_ok`; `mumei verify --proof-cert std/crypto/primitives.mm` completes in the Z3-decidable fragment with no Lean escalation.

---

### 2026-06-28: Multi-language no-`.mm` audit contract sync

- **Multi-language no-`.mm` audit contract**: documented the canonical deterministic/no-LLM parser path for Python, Rust, TypeScript, and Go, including Rust `a + b` i64 overflow/bounds, TypeScript `name!.length` null/undefined, and Go `values[idx]` bounds findings normalized into `verification_violations` with Z3 counterexamples.
- **Contract vocabulary docs gate**: added the cross-project vocabulary check that keeps local docs aligned with `docs/CROSS_PROJECT_ROADMAP.md`, preserves the fixed no-`.mm` seven-key schema (`spec_health_issues`, `verification_violations`, `cross_validation_gaps`, `next_steps`, `migration_hints`, `healed_files`, `heal_errors`), and rejects legacy alias keys as public contract fields.
- **Lean bridge contract metadata**: kept the `translator_version` / `bridge_lemma_hash` synchronization requirement explicit so stale Lean translator output remains gated by `stale_translator` instead of being accepted as proof evidence.

---

### P9-D/E/F/G: NLAE integration completion

- **Loss Vector + structured feedback JSON**: `mumei verify --emit loss-vector <file.mm>` now emits P9-E structured feedback JSON, including reconstruction-loss details, violated property, counterexample values, source location, and an agent-facing repair instruction.
- **Self-Correction Protocol support**: verification failure reports can carry the Loss Vector into mumei-agent's P9-F self-correction loop, with `ENABLE_SELF_CORRECTION` enriching the feedback instruction for bounded retry workflows.
- **P9-G ecosystem fixture**: `examples/nlae_integration_demo.mm` provides the Module B (AR) side of the four-repository NLAE pipeline used by mumei-agent, mumei-lean, and mumei-demo.

---

### PR #221: Lean translator contract metadata

- **Typed translator metadata in proof certificates**: `AtomCertificate` now records `TranslatorIRMetadata` so Lean escalation bundles carry obligation sort, binders, theorem goal, provenance span, and lowering rules alongside the source contract.
- **Binder and bridge validation**: certificates include `binder_mapping` and `bridge_lemma_hash`, allowing mumei and mumei-lean to confirm that generated Lean binders and semantic bridge lemmas still match the compiler-side translator contract.
- **Manual lemma escalation reasons**: obligations that require hand-written Lean support carry `manual_lemma_reason`, keeping partial translations auditable instead of silently treating them as proof success.

---

### Plan 22: `mumei doc` enhancement + counter-example visualizer

#### `mumei doc` enhancement

- **Contract metadata in generated docs** (`src/main.rs`, `ItemDoc`): the
  doc generator now records `requires` / `ensures` / `body` / `effects`
  for every atom and renders them inline in the HTML and Markdown
  outputs. Trivial `requires: true` / `ensures: true` clauses are
  filtered out so the page stays focused on actual obligations.
- **Doc-comment extraction prefers `///`** (`extract_comment_before`):
  when a `///` doc-comment block immediately precedes an atom or type
  it is used verbatim; otherwise the existing `//` heuristic still
  applies, preserving backward compatibility with current `.mm`
  sources.
- **Syntax highlighting for contracts and bodies**
  (`highlight_mumei_code`): a small token-level highlighter wraps
  keywords, types, operators, numeric/string literals, and line
  comments in CSS classes (`kw`, `ty`, `op`, `num`, `str`, `cm`) so
  the generated HTML pages are readable without an external
  highlighter.
- **`--format json` mode** (`cmd_doc`): the doc subcommand now also
  accepts `json`, which streams the full structured documentation
  (atoms with all contract metadata, types, structs, enums, traits)
  to stdout and writes `<out>/docs.json` for static hosting and
  tooling integrations.
- **Client-side search** (`generate_html_docs`): the index page gains
  a search input that filters the module list incrementally.

#### Counter-example visualizer in editor

- **`MumeiError::VerificationError` carries a Z3 counter-example**
  (`mumei-core/src/verification.rs`): a new
  `counterexample: Option<serde_json::Value>` field is preserved
  through `with_source` / `with_help`, surfaced via `to_detail`,
  and populated by a `with_counterexample` builder. All five
  primary verification failure sites — postcondition violated,
  precondition violated at call site, trait law violated, match
  exhaustiveness, and division by zero — now thread their Z3 model
  values into the error.
- **LSP diagnostics expose the counter-example** (`src/lsp.rs`): the
  diagnostic message gains a `Counter-example: a = 1, b = 2` line
  and the structured value is also attached as `data.counterexample`
  on the LSP `Diagnostic`, so editors can render it without parsing
  the message string.
- **VS Code extension renders inline ghost-text decorations**
  (`editors/vscode/src/extension.ts`, `editors/vscode/CHANGELOG.md`,
  `editors/vscode/package.json` → `0.2.0`): a
  `TextEditorDecorationType` is registered for counter-example
  values and updated in response to `onDidChangeDiagnostics`,
  active-editor changes, and visible-editor changes, so the
  violating concrete inputs appear next to the failing line as
  italic ghost text.

---

### Plan 21: `trusted` reduction + real concurrency runtime

#### Verification

- **MIR move analysis** (`mumei-core/src/mir.rs`,
  `mumei-core/src/mir_analysis.rs`): nested `while` loops over `i64` (Copy)
  induction variables no longer trigger spurious `UseAfterMove` on
  `i = i + 1`. Numeric-literal type information is now propagated through
  HIR → MIR lowering so `lookup_movability` correctly classifies the local
  as `Copy` at the back-edge merge.
- **Z3 forall in `ensures`** (`mumei-core/src/verification.rs`): the
  `expr_to_z3` handler for `Expr::Call("forall", …)` now extracts
  `select(arr, idx)` patterns from the body and attaches them to the
  generated `forall_const`, mirroring the existing `requires`-side
  pattern extraction. Combined with `set_bool("mbqi", true)` on the
  solver `Params` for atoms that contain array-quantified constraints,
  this enables E-matching to fire on post-store array states so that
  `ensures: forall(i, 0, n, arr[i] >= 0)` is provable when the same
  forall is present in `requires` and the body's stores preserve it.
- `trusted` removed from `tests/test_array_store.mm::test_array_store_loop`,
  `tests/test_verified_sort.mm::verify_noop_sort` and
  `verify_insertion_sort_skeleton`, and from `std/list.mm::insertion_sort` /
  `verified_insertion_sort` / `verified_merge_sort` (the move-analysis
  reason; the full sortedness-preservation Z3 proof remains a separate
  task tracked in `docs/CROSS_PROJECT_ROADMAP.md`).
- New regression tests:
  - `tests/test_array_forall_ensures.mm` — covers pattern-based
    E-matching for `forall` in `ensures` over arrays modified by
    stores.
  - `tests/test_nested_while_no_trusted.mm` — covers the
    nested-while + Copy-typed induction-variable case.

#### LLVM IR codegen — concurrency runtime

- **`task` / `task_group:all`** (`mumei-emit-llvm/src/codegen.rs`):
  each `task { body }` now emits a separate
  `__mumei_task_<atom>_<N>(i8*) → i8*` wrapper function. The parent
  marshals the body's i64 free variables into a stack-allocated args
  struct, then emits `pthread_create(&thread, NULL, wrapper, &args)` and
  `pthread_join(thread, NULL)` calls. The wrapper loads captures from
  the args struct, runs the body, and stores the result back into the
  trailing slot of the struct, which the parent reads after join.
  `task_group:all` lowers as **spawn-all-then-join-all**:
  `emit_task_spawn_only` is called for every child first, then
  `emit_task_join_only` joins each `PendingTask` in declaration order.
  This is what makes the children actually concurrent — the
  alternative spawn-join-spawn-join layout would deadlock simple
  `recv` / `send` rendezvous patterns inside the group. A regression
  test `chan_rendezvous_in_group` exercises exactly this case.
  `task_group:any` now waits on the first completed child via a runtime
  completion flag, cancels the remaining children, and joins them for cleanup.
- **Diagnostic for dropped task captures**: when a `task` body
  references a parent-scope free variable that the IR closure
  conversion can't yet marshal (anything that isn't `i64` — `f64`,
  `Str`, struct, pointer, array fat-pointer), the codegen emits an
  `eprintln!` warning naming the dropped variable and the enclosing
  atom so users notice immediately rather than silently observing a
  zero in the wrapper. Threading this through `MumeiError` for a
  proper user-facing diagnostic is a follow-up.
- **`send` / `recv`**: lowered to direct calls to the runtime helpers
  `__mumei_chan_send(i64, i64)` and `__mumei_chan_recv(i64) → i64`.
- **Runtime library** (`runtime/mumei_runtime.c`): provides
  `__mumei_chan_send` / `__mumei_chan_recv` / `__mumei_chan_init`,
  backed by a fixed table of `pthread_mutex_t` + `pthread_cond_t`
  channel slots. The send/recv pair implements single-slot rendezvous
  semantics — `send` waits if a value is already pending; `recv` waits
  until one arrives.
- New integration test `tests/test_concurrency_runtime.mm` exercises
  `task`, `task_group:all`, and `send` / `recv` codegen end-to-end.
  `examples/concurrent_http.mm` is annotated to clarify that the
  concurrency structure now compiles to real `pthread_*` calls.

#### Documentation

- `docs/ARCHITECTURE.md` — LLVM IR Codegen table updated with `task`,
  `task_group:all`, `send`, `recv` rows.
- `docs/CONCURRENCY.md` — Implementation Status table updated:
  Runtime scheduler and Channel types are now implemented; LLVM
  codegen rows split into `task` / `chan`; `task_group:any` flagged
  as not yet implemented.

---

### `Stmt::ArrayStore`: first-class `arr[i] = v` across parser → verifier → codegen

#### Language / AST
- **`Stmt::ArrayStore { array, index, value, span }`**: new statement variant
  for array-element assignment. `parser::expr::parse_statement` detects the
  `<expr>[idx] = <expr>` pattern at statement level and promotes it from a
  value expression to `Stmt::ArrayStore`.
- `Stmt::span()` extended to cover the new variant.

#### HIR / MIR / codegen
- `HirStmt::ArrayStore` mirrors the AST variant; `lower_stmt_with_env` lowers
  `Stmt::ArrayStore` into it.
- `mumei-core/src/mir.rs` lowers `HirStmt::ArrayStore` into a fresh
  `Place::Index(Place::Local(arr), idx_temp)` assignment, materializing the
  index in a temporary local.
- `mumei-emit-llvm/src/codegen.rs` emits a GEP + `store i64` guarded by a
  signed-less-than / non-negative bounds check. OOB writes are skipped
  (branch-to-merge) rather than aborting the process, matching the
  `ArrayAccess` read-side fallback.
- `mumei-emit-llvm/src/binary.rs::rename_calls_in_hir_stmt` learned the new
  arm and recurses into `index` / `value`.

#### Verification (Z3)
- `stmt_to_z3` handles `Stmt::ArrayStore` by:
  1. Lowering `index` / `value` to `z3::ast::Int`.
  2. Running the same OOB check used by `ArrayAccess` against `len_<name>` —
     any satisfiable `!(0 <= idx < len_<name>)` aborts with a targeted
     "Potential Out-of-Bounds store" error.
  3. Updating the environment-stored Z3 array under the **per-array**
     `__z3_arr_<name>` key using `Array::store(current, idx, val)`.
     `expr_to_z3::ArrayAccess` reads the matching `__z3_arr_<name>` key
     (falling back to `vc.arr`) so subsequent `arr[j]` reads observe the
     store — `select(store(a, i, v), i) = v`. Keying by name is required for
     soundness when multiple arrays (e.g. `arr` and `aux`) appear in the same
     body: a single shared key would let a store to `brr` pollute reads from
     `arr`. Regression: `tests/test_array_store_multi.mm`.
- All AST-`match` traversals in `verification.rs`
  (`collect_acquire_resources_stmt`, `collect_callees_with_args_stmt`,
  `collect_array_accesses_in_stmt`, `collect_callees_stmt`,
  `collect_divisors_stmt`, `body_has_symbolic_perform_args`, async-depth
  self-call counter) grew `ArrayStore` arms that recurse into `index` and
  `value`.
- `ast::Monomorphizer::collect_from_stmt` and
  `hir::collect_free_variables_stmt` gained matching arms so generics and
  free-variable analysis still cover array-store bodies.

#### Standard library
- `std/list.mm`: `verified_insertion_sort` replaced with a real nested-while
  insertion-sort body using `arr[i] = val` (key variable + inner-loop shift
  + outer-loop increment). Marked `trusted` — the `arr[i] = val` store
  tracking itself is checked, but full `forall(i, 0, n-1, arr[i] <= arr[i+1])`
  functional correctness remains future work (Z3 Array + forall quantifiers
  still timeout on this pattern). `verified_merge_sort` updated to a
  divide-and-conquer skeleton with the same `trusted` boundary.

#### Tests
- `tests/test_array_store.mm`: 4 positive atoms (constant-index store,
  ループ内 ゼロ埋め[trusted], swap, variable-index store) — all verified.
- `tests/negative/array_store_oob.mm`: `arr[n] = 42` correctly rejected with
  the new OOB-store error.
- `tests/test_verified_sort.mm`: noop-sort and insertion-sort skeleton
  (both `trusted`) — regression for parser / HIR / MIR / LLVM pipelines on
  real nested-loop store bodies.
- `build_and_run.sh`: three new example-test entries for the above files.

---

### Plan 7 follow-up: Windows / musl release build stabilization

#### Windows (`x86_64-pc-windows-msvc`)
- `release.yml`: LLVM 17 source tarball download now retries up to 5 times
  with exponential backoff and a 10 MB minimum-size sanity check, addressing
  intermittent 504 Gateway Timeout responses from the GitHub release CDN.
- Z3 4.13.4 prebuilt download gained equivalent retry + size guard.

#### musl (`x86_64-unknown-linux-musl`)
- `release.yml`: Alpine Docker build now installs both stable and nightly
  Rust toolchains and invokes `cargo +nightly build -Zhost-config
  -Ztarget-applies-to-host` with a `.cargo/config.toml` that applies
  `target-feature=-crt-static` to `[host]` (build scripts) and
  `target-feature=+crt-static` to `[target.x86_64-unknown-linux-musl]`
  (final binary).
- This fixes the bindgen panic "Unable to find libclang: ... Dynamic loading
  not supported" that previously occurred when the build script was linked
  fully static and could not `dlopen` libclang inside Alpine musl.
- `z3/static-link-z3` keeps libz3 statically linked into the final binary.

#### CI
- `allow-failure: true` removed from the Windows matrix entry; the
  `continue-on-error: ${{ matrix.allow-failure || false }}` expression on
  the job is also removed.  Both targets must now pass for the release job
  to succeed.

---

### Emitter Artifact Abstraction + CHeaderEmitter Doxygen + Contextual Suggestions

#### Task A: Emitter trait Artifact abstraction (Roadmap #5 Phase 1)
- Added `Artifact` struct (`name: PathBuf`, `data: Vec<u8>`, `kind: ArtifactKind`) and `ArtifactKind` enum (`Binary`, `Source`, `Header`) to `mumei-core/src/emitter.rs`
- Changed `Emitter` trait return type from `MumeiResult<()>` to `MumeiResult<Vec<Artifact>>`
- `LlvmEmitter::emit()`: reads generated `.ll` file back as `Artifact` (Phase 1 — `codegen::compile()` internals unchanged)
- `CHeaderEmitter::emit()`: removed `std::fs::write()`, returns content as `Artifact`
- `cmd_build` in `src/main.rs`: receives `Vec<Artifact>` and writes each artifact to disk

#### Task B: CHeaderEmitter Doxygen format enhancement
- Changed comment format: `/* requires: ... */` → `/** @pre ... */`, `/* ensures: ... */` → `/** @post ... */`
- Added `@brief` auto-generated from atom name
- Expanded `mumei_type_to_c()`: added `i32` → `int32_t`, `u32` → `uint32_t`, `f32` → `float`

#### Task C: Dynamic suggestion generation (report.json accuracy)
- Added `build_contextual_suggestion()` in `mumei-core/src/verification.rs`: generates context-aware fix suggestions from `failure_type`, `counterexample`, and `structured_unsat_core`
- Integrated into `save_visualizer_report()` and `build_semantic_feedback()` with `suggestion_for_failure_type()` fallback

#### Tests
- `mumei-core/src/emitter.rs`: 8 unit tests (type mappings, Doxygen format, artifact kind/path, header guard, full output format)
- `mumei-core/src/verification.rs`: 7 unit tests for `build_contextual_suggestion()` (precondition/postcondition/division-by-zero/invariant with counterexamples, fallback behavior)

#### Documentation
- Updated `docs/CROSS_PROJECT_ROADMAP.md`: Phase 1 marked as ✅ Implemented with Artifact abstraction and Doxygen details
- Updated `docs/REPORT_SCHEMA.md`: `suggestion` field description updated to note dynamic suggestions
- Updated `docs/CHANGELOG.md`

---

### P2-A: Cross-atom Contract Composition (enhanced) — Chained Calls & E2E Tests

#### New unit tests
- `test_cross_atom_composition_chained_abc`: verifies chained A→B→C call propagation (open_file → read_file → write_and_close)
- `test_cross_atom_composition_effect_post_available_to_caller`: verifies callee's `effect_post` is available to caller's subsequent `perform` operations

#### New E2E test
- `tests/test_cross_atom_chain.mm`: chained cross-atom composition with 3-atom pipeline (open_file → read_file → write_and_close)

#### Documentation
- Updated `docs/CROSS_PROJECT_ROADMAP.md`: P2-A marked as ✅ Implemented with full feature list
- Updated `docs/ROADMAP.md` Plan 24: "not yet implemented" → "now implemented via `analyze_temporal_effects_with_contracts()`"

---

### P2-A: Cross-atom Contract Composition + P2-B: Trait Method Constraints Z3 Injection

#### Cross-atom Contract Composition (P2-A)
- Extended `analyze_temporal_effects()` in `mumei-core/src/mir_analysis.rs` to handle `Rvalue::Call` statements
- Added `AtomEffectContract` struct mapping effect names to (pre_state, post_state) pairs
- Added `TemporalOp` enum to distinguish between `Perform` and `Call` operations
- New `analyze_temporal_effects_with_contracts()` function: forward dataflow analysis now verifies callee `effect_pre` against caller's current temporal state and applies `effect_post` as state transition
- Updated `src/verification.rs` to build `callee_contracts` map from `ModuleEnv` and pass to the new analysis function
- Added 3 unit tests: `test_cross_atom_composition_valid`, `test_cross_atom_composition_invalid_order`, `test_cross_atom_composition_no_contracts`
- Updated `tests/test_modular_verification.mm`: updated comments for `full_pipeline`
- Added `tests/test_modular_verification_error.mm`: `bad_pipeline` atom (invalid order test case) in separate file

#### Trait Method Constraints Z3 Injection (P2-B)
- Added `div` method to `Numeric` trait with `param_constraints: vec![None, Some("v != 0")]`
- Added `get_trait_for_method()` helper to `ModuleEnv` for looking up trait method constraints by method name
- Implemented param_constraints injection in `expr_to_z3()` for inter-atom calls: detects trait impl methods, substitutes constraint variables, and verifies with Z3 solver (push/assert(not)/check/pop pattern)
- Implemented param_constraints injection in `verify_impl()`: asserts method parameter constraints as solver preconditions during law verification
- Added `tests/test_trait_constraints.mm` with `SafeDiv` trait, `safe_divide` (should pass), and `unsafe_divide` (should fail)

#### Review Fixes
- **Law verification soundness**: Moved `param_constraints` injection inside `solver.push()`/`solver.pop()` scope per law, and added `law_expr.contains(&method.name)` filter to prevent unrelated constraints (e.g., `div`'s `b != 0`) from weakening verification of laws like `commutative_add`
- **Trait method name collision guard**: Added `find_impl(trait_name, callee_type)` check at call sites to prevent user-defined atoms named `div`, `add`, etc. from having builtin trait constraints spuriously applied
- **E2E test separation**: Moved `bad_pipeline` (intentionally failing atom) to `tests/test_modular_verification_error.mm` to prevent `mumei check` from failing on the main test file
- **Naive string replace TODO**: Documented fragility of `constraint.replace("v", param_name)` at both injection sites with TODO for future word-boundary-aware replacement

#### Documentation
- Updated `docs/ARCHITECTURE.md`: Modular Verification section now documents cross-atom composition and trait method constraints
- Updated `docs/CHANGELOG.md`: this entry (with review fixes)

---

### Proposal A: `--report-dir` option for `mumei verify`

- Added `--report-dir <dir>` CLI option to `mumei verify` to specify report.json output directory
- Eliminates race condition when multiple concurrent verify calls write to the same cwd
- Creates the target directory automatically when `--report-dir` is specified
- Updated `mcp_server.py` to use `--report-dir` in all verify call sites (`validate_logic`, `execute_mm`)
- Backward compatible: defaults to current directory when `--report-dir` is omitted

### Proposal B: `--json` option for `mumei verify`

- Added `--json` flag to `mumei verify` for stdout JSON output
- When `--json` is active, all human-readable output (emoji, miette diagnostics) is suppressed
- Informational messages in `load_and_prepare` (monomorphization, FFI Bridge) use `eprintln!` to avoid stdout corruption
- Outputs report.json content to stdout, or minimal JSON status if no report file is produced
- Enables pipeline integration: `mumei verify --json file.mm | jq '.semantic_feedback'`
- Follows same pattern as existing `cmd_inspect_file --json` implementation

### Plan 22: PII Data Pipeline Example

- Added `examples/pii_pipeline.mm`: Valid PII anonymization pipeline demonstrating compile-time enforcement
- Added `examples/pii_pipeline_error.mm`: Intentionally invalid pipeline showing `InvalidPreState` detection
- Added `tests/test_pii_pipeline.mm`: E2E integration test for PII pipeline
- Added 3 unit tests in `src/mir_analysis.rs` for DataPipeline state machine verification

### Plan 23: Regex Path Policies + URL Validation

- Added `RegexSafeFileRead(path: Str) where matches(path, "^/tmp/[a-z]+/.*")` to `std/effects.mm`
- Added `SecureHttpGet`/`SecureHttpPost` with `starts_with(url, "https://")` constraint to `std/http.mm`
- Added `examples/regex_path_policy.mm`: Regex-based path constraint demo
- Added `examples/secure_http.mm`: HTTPS enforcement demo
- Added `tests/test_regex_policy.mm`: E2E test for regex path validation
- Added `tests/test_url_validation.mm`: E2E test for URL validation
- Improved Z3 regex approximation: exact match (`^literal$`) and prefix+suffix (`^prefix.*suffix$`) patterns

### Plan 24: Modular Verification (effect_pre / effect_post)

- Added `effect_pre`/`effect_post` fields to `Atom` struct in `src/parser/ast.rs`
- Added parser support for `effect_pre: { Key: Value };` / `effect_post: { Key: Value };` syntax
- Updated all Atom construction sites across codebase (main.rs, resolver.rs, ast.rs, mir.rs, mir_analysis.rs, verification.rs)
- `effect_pre` overrides initial state of state machines during temporal verification
- `effect_post` checked against exit states; mismatch emits `UnexpectedFinalState` error
- Invalid state names in `effect_pre`/`effect_post` now produce hard errors (not silently ignored)
- Missing state machines emit warnings; missing exit states (no perform ops) emit warnings
- Monomorphizer substitutes effect type variables in `effect_pre`/`effect_post` keys (e.g., `{ E: Closed }` → `{ FileWrite: Closed }`)
- Added 3 unit tests for modular verification in `src/mir_analysis.rs`
- Added 3 parser tests for effect_pre/effect_post in `src/parser/mod.rs`
- Added `tests/test_modular_verification.mm`: E2E test with File effect contracts (includes NOTE about cross-atom composition limitation)
- Updated `docs/ARCHITECTURE.md`: "Modular Verification (Future)" → "Modular Verification (Implemented)"

---

## PR #83: Plans 15–20 — Examples, FFI Memory, Str Migration, Codegen Types, MIR Migration, Z3 Integration

### Summary

Implements Plans 15–20 of the Mumei compiler roadmap: example files, FFI memory management, Str type migration, LLVM codegen return type improvements, MIR Phase 4c completion, and Z3 temporal effect integration.

### Plan 15 — Examples + E2E Tests

- 5 example files: `http_demo.mm`, `json_demo.mm`, `str_demo.mm`, `enum_payload.mm`, `concurrent_http.mm`
- 3 test files: `test_json_operations.mm`, `test_str_type.mm`, `test_enum_payload.mm`

### Plan 16 — FFI Memory Management

- `json_free()`, `string_free()`, `http_free()` FFI functions added to release handles from global stores
- `mumei_str_alloc()` / `mumei_str_free()` / `mumei_str_get()` for managed string lifetime
- Exposed as `free()` / `str_free()` atoms in `std/json.mm` and `std/http.mm`
- HTTP `alloc_string_result` deduplicated — delegates to `json.rs` implementation

### Plan 17 — Str Type Migration

- Examples updated to use `Str`-typed parameters for string arguments (URLs, keys, etc.)

### Plan 18 — LLVM Codegen Return Type Improvements

- `Atom.return_type: Option<String>` field added (parser + monomorphizer)
- `-> Type` syntax parsed after atom parameter list (e.g., `atom greet(name: Str) -> Str`)
- `resolve_return_type()` replaces hardcoded i64 with annotation-driven type resolution
- Callee call-site return type resolved from callee's `return_type` annotation
- Match phi nodes infer type from first arm's body value (not hardcoded i64)
- Unreachable block value matches inferred phi type (float/pointer/struct/int)

### Plan 19 — MIR Phase 4c Completion (Documentation)

- MIR `MoveAnalysis` is now the primary ownership/move engine
- `LinearityCtx` retained only for Z3-level borrow tracking
- Comment/documentation updates across `mir.rs`, `mir_analysis.rs`, `verification.rs`

### Plan 20 — Temporal Effect Z3 Integration

- `encode_effect_state()` maps state names to integers for Z3 Int Sort
- `ConflictingState` at merge points now uses scoped Z3 solver probe:
  - UNSAT → hard error (irreconcilable conflict)
  - SAT → info diagnostic (compatible states)
  - Unknown → warning (solver timeout)
- Constraint budget check before Z3 probe creation
- 3 unit tests for state encoding and Z3 satisfiability

### CI Fixes

- musl and Windows release builds marked `allow-failure` with `continue-on-error`
- Windows Z3 installation changed from slow vcpkg source build to pre-built release binary
- musl build sets `CC=musl-gcc` for correct C compiler

### Files Changed

| File | Summary |
|---|---|
| `src/parser/ast.rs` | `Atom.return_type: Option<String>` field |
| `src/parser/item.rs` | `-> Type` return type parsing |
| `src/codegen.rs` | `resolve_return_type()`, callee return type resolution, match phi type inference, unreachable block type fix |
| `src/ast.rs` | Monomorphizer propagates `return_type` |
| `src/main.rs` | ExternFn→Atom `return_type` propagation (3 sites) |
| `src/resolver.rs` | ExternFn→Atom `return_type` propagation |
| `src/mir.rs` | `return_type: None` in test helpers, Phase 4c documentation |
| `src/mir_analysis.rs` | `return_type: None` in test helpers, Phase 4c documentation |
| `src/verification.rs` | `encode_effect_state()`, Z3 ConflictingState probe, Phase 4c documentation, 3 tests |
| `src/ffi/json.rs` | `json_free`, `string_free`, `mumei_str_alloc/free/get`, handle counter fix |
| `src/ffi/http.rs` | `http_free`, deduplicated `alloc_string_result` |
| `std/json.mm` | `free()`, `str_free()` atoms + extern declarations |
| `std/http.mm` | `free()` atom + extern declaration |
| `examples/*.mm` | 5 new example files |
| `tests/*.mm` | 3 new test files |
| `.github/workflows/release.yml` | musl/Windows `allow-failure`, pre-built Z3 for Windows |

### Test Results

- All 201+ tests passing

---

## Task 3: Temporal Effect Verification (Stateful Effects)

### Summary

Implements compile-time verification of effect state transitions (temporal ordering).
Effects can now define states (e.g., Closed, Open) and transitions (e.g., open: Closed → Open),
and the compiler verifies that operations occur in valid states using forward dataflow analysis
on the MIR CFG.

### Stateful Effect Syntax (Parser Extensions)

- **`EffectDef`** gains `states: Vec<String>`, `transitions: Vec<EffectTransition>`, `initial_state: Option<String>`
- **`EffectTransition`** struct: `operation`, `from_state`, `to_state`
- Parser recognizes `states: [...]`, `initial: ...`, `transition op: From -> To;` inside effect definitions
- Backward compatible: empty states = stateless effect (existing behavior unchanged)

### EffectStateMachine (mir_analysis.rs)

- `EffectStateMachine`: Constructed from `EffectDef`, holds states, transition map, initial state
- `can_transition(operation, current_state)` / `next_state(operation, current_state)` methods
- `MAX_EFFECT_STATES = 8`: Effects with more states are skipped with a warning

### Forward Dataflow Analysis (mir_analysis.rs)

- `analyze_temporal_effects()`: Worklist algorithm tracking effect state through MIR CFG
- `EffectStateMap`: `HashMap<effect_name, current_state>` per basic block
- Violation types: `InvalidPreState`, `ConflictingState`, `UnexpectedFinalState`
- Iteration limit: `block_count * max(state_machines_count, 10)`

### Verification Pipeline (Phase 1i)

- Phase 1i added to `verify_inner()`: builds state machines from `effect_defs`, runs `analyze_temporal_effects()`
- `InvalidPreState` / `UnexpectedFinalState` → hard verification errors
- `ConflictingState` → warnings (Z3 delegation marked as TODO for future)
- Metrics recorded for Phase 1i timing

### Modular Verification Stubs

- TODO comments added to `Atom` struct for future `effect_pre` / `effect_post` fields
- Documents the modular verification approach for cross-atom state tracking

### Files Changed

| File | Summary |
|---|---|
| `src/parser/ast.rs` | `EffectDef` extended with states/transitions/initial_state, `EffectTransition` struct |
| `src/parser/item.rs` | Stateful effect syntax parsing (states, initial, transition keywords) |
| `src/parser/mod.rs` | 3 parser tests for stateful effect syntax |
| `src/mir_analysis.rs` | `EffectStateMachine`, `analyze_temporal_effects()`, 9 unit tests |
| `src/verification.rs` | Phase 1i temporal effect verification, `register_builtin_effects` defaults |
| `tests/test_temporal_effects.mm` | Integration test with stateful File effect |
| `std/effects.mm` | Stateful effect example (commented) |
| `docs/ROADMAP.md` | Phase 7 (Temporal Effect Verification) added |
| `docs/ARCHITECTURE.md` | Phase 1i + Stateful Effects section added |
| `docs/CHANGELOG.md` | This entry |

### Test Results

- All tests passing (existing + 12 new: 9 unit tests + 3 parser tests)

---

## PR #77: Task 4 — Effect Parameter Z3 String Sort Integration

### Summary

Integrates Z3's native String Sort (`z3::ast::String`) for symbolic verification of effect parameter constraints. Previously, only constant (literal) effect arguments were verified; variable/symbolic arguments were silently skipped. This PR adds a hybrid verification strategy and includes cumulative fixes from Tasks 0 (explosion prevention), 1 (move analysis), and 2 (liveness + drop).

### Z3 String Sort for Effect Parameters

- **`parse_constraint_to_z3_string()`**: Maps constraint strings to Z3 String operations:
  - `starts_with(path, "/tmp/")` → `Z3String::prefix_of`
  - `ends_with(path, ".txt")` → `Z3String::suffix_of`
  - `contains(path, "data")` → `Z3String::contains`
  - `not_contains(path, "..")` → `NOT Z3String::contains`
- **Perform handler extended**: Symbolic (variable) args create Z3 String variables with unique IDs per call site (`EFFECT_STR_COUNTER`) and assert effect constraints
- **Sort-aware timeout**: Two-pass pre-scan (`body_has_symbolic_perform_args`) doubles Z3 timeout when String constraints are detected
- **Constraint budget**: String constraint creation tracked against per-atom budget (default: 1000)
- **`not_contains` support**: Added to `evaluate_string_constraint` and `check_constant_constraint` for parity

### MIR Infrastructure (Tasks 0, 1, 2)

- **`src/mir_analysis.rs`** (new): Liveness analysis (backward dataflow), drop insertion, and forward dataflow move analysis
  - `compute_gen_kill()` / `compute_liveness()` / `insert_drops()`: Backward dataflow for automatic resource cleanup
  - `analyze_moves()`: Forward dataflow detecting UseAfterMove, DoubleMove, ConflictingMerge
  - `MirLinearityState`: Per-local alive/consumed tracking with merge conflict detection
- **While-loop MIR off-by-one fix**: `header_id = ctx.next_block + 1` (was self-loop)
- **Iteration bounds**: Liveness and move analysis use `block_count * max(local_count, 10)` for correct convergence
- **MIR analysis budget**: `MIR_ANALYSIS_COMPLEXITY_LIMIT = 10,000` prevents explosion on pathological inputs
- **ConflictingMerge**: Reported as warnings (not hard errors) pending Copy vs Move type distinction (Phase 4c)

### Verification Pipeline Improvements

- **Constraint budget exceeded**: Correctly classified as `"constraint_budget_exceeded"` failure type (was misclassified as precondition violation)
- **Metrics**: `VerificationMetrics` tracks per-phase timing and constraint counts
- **`evaluate_string_constraint`**: Now handles `not_contains` (was conservatively allowing unknown constraints)

### Files Changed

| File | Summary |
|---|---|
| `src/verification.rs` | Z3 String Sort integration, `parse_constraint_to_z3_string()`, sort-aware timeout pre-scan, constraint budget fix, ConflictingMerge warnings, `not_contains` support |
| `src/mir.rs` | While-loop off-by-one fix, TODO comments for nested control flow fragility |
| `src/mir_analysis.rs` | **New** — Liveness analysis, drop insertion, move analysis with correct iteration bounds |
| `docs/ARCHITECTURE.md` | Z3 String Sort section, verification steps updated |
| `docs/ROADMAP.md` | Z3 String Sort integration status updated |
| `docs/CHANGELOG.md` | This entry |

### Test Results

- 181 tests passing (175 existing + 6 new Z3 String Sort tests)
- New tests: `test_constant_path_ok`, `test_constant_path_ng`, `test_z3_string_parse_constraint_starts_with`, `test_z3_string_constraint_satisfiability`, `test_contains_constraint`, `test_z3_string_performance`

---

## PR #69: Phase 4a Wiring + HIR Effect Types (Task 5) + Capability Security (Task 6)

### Summary

Completes Phase 4a LinearityCtx wiring, adds HIR effect type information, and evaluates capability security for the parameterized effect system.

### Part A — LinearityCtx Wiring (Phase 4a completion)

- `VCtx` gains `linearity_ctx` and `effect_ctx` fields (wrapped in `RefCell` for interior mutability)
- `check_alive()` wired into `expr_to_z3` Variable branch for use-after-consume detection
- `borrow()`/`release_borrow()` wired into call-site ref/ref-mut argument handling
- Removed `#[allow(dead_code)]` from `borrow`, `release_borrow`, `check_alive`

### Part B — HIR Effect Type Information (Task 5)

- New types: `HirEffectSet` (`BTreeSet<String>` for deterministic iteration), `HirEffectUsage`
- Added `effect_set` to `HirAtom`, `callee_effects` to `HirExpr::Call`, `effect_usage` to `HirExpr::Perform`
- New `lower_atom_to_hir_with_env()` populates effect info from `ModuleEnv`
- Codegen + all 3 transpilers read from `hir_atom.effect_set.effects` with `atom.effects` fallback for parameterized detail

### Part C — Capability Security (Task 6)

- `verify_effect_params()` and `verify_effect_consistency()` wired into `verify_inner()`
- `EffectCtx` wired into `VCtx` and `Perform` handling in `expr_to_z3`
- `SecurityPolicy` field added to `ModuleEnv`; `is_effect_allowed` check in Perform handler
- `build_effect_feedback()` wired into `verify_effect_containment()` error path (human-readable explanation)
- `docs/CAPABILITY_SECURITY.md`: evaluation document recommending Option A (parameterized effects + Z3)

### Test Results

- 140 existing Rust unit tests pass
- New test `.mm` files: `test_borrow_tracking.mm`, `test_use_after_consume.mm`, `test_capability_evaluation.mm`

---

## Four-Task Implementation: Parser Migration + Extern Codegen + Span Fix + MIR Foundation

### Summary

Implements four interconnected roadmap tasks as a single cohesive change: item parser regex→recursive descent migration, LLVM codegen for extern functions, import span mismatch fix, and MIR foundation with LinearityCtx wiring.

### Task 1: Item Parser regex → Recursive Descent

- **`src/parser/item.rs`**: Rewrote `parse_module_from_source()` and `parse_atom_from_source()` to use token-based parsing via `Lexer` + `ParseContext` instead of ~20 `Regex::new()` calls
- Smart token-to-text reconstruction with `append_token()` helper for context-aware spacing
- All 134 existing tests pass unchanged — backward compatible

### Task 2: LLVM Codegen for Extern Functions (P1-A Completion)

- **`src/codegen.rs`**: Added `declare_extern_functions()` that emits LLVM IR `declare` statements for each `ExternFn`
- Maps Mumei types → LLVM types via `resolve_param_type()`
- Sets calling convention based on `extern_block.language` ("C" or "Rust")
- **`src/main.rs`**: Added `collect_extern_blocks()` helper to gather `ExternBlock` items for codegen
- **`docs/ROADMAP.md`**: Marked P1-A LLVM codegen as ✅

### Task 3: Import Span Mismatch Fix

- **`src/main.rs`**: Created `resolve_source_for_span()` helper that checks `Span.file` and reads the imported file when needed
- Fixed all 5+ locations where `e.with_source(&source, &atom.span)` used the wrong source for imported atoms/impls
- Removed all TODO comments related to the span mismatch bug

### Task 4a: LinearityCtx Wiring into Verification Pipeline

- **`src/verification.rs`**: Added `linearity_ctx: Option<&'a RefCell<LinearityCtx>>` field to `VCtx` struct
- Wrapped `LinearityCtx` in `RefCell` for interior mutability (avoids refactoring 60+ call sites)
- Wired `check_alive()` into `expr_to_z3` Variable branch (use-after-consume detection)
- Wired `borrow()` into call-site `ref`/`ref mut` argument handling
- Wired `consume()` into call-site `consumed_params` argument handling
- `LinearityCtx.borrow()`, `check_alive()`, `consume()` are no longer dead code

### Task 4b: MIR Data Structures + HIR → MIR Lowering

- **`src/mir.rs`** (new): MIR data structures (`Local`, `Place`, `Rvalue`, `Operand`, `MirConstant`, `MirStatement`, `Terminator`, `BasicBlock`, `MirBody`, `LocalDecl`)
- `lower_hir_to_mir()`: Flattens nested HIR expressions into three-address code across BasicBlocks
  - `HirStmt::Let` → `MirStatement::Assign` + `StorageLive`
  - `HirExpr::BinaryOp` → temp + `Rvalue::BinaryOp`
  - `HirExpr::IfThenElse` → 3+ BasicBlocks with `Terminator::SwitchInt`
  - `HirStmt::While` → loop header / body / after blocks with back-edge
  - `HirExpr::Call` → `Rvalue::Call`
- 6 unit tests covering addition, if/else, let binding, function call, while loop, constants
- **`src/hir.rs`**: Updated TODO comment to reference `src/mir.rs`
- **`src/main.rs`**: Added `mod mir;`

### Files Changed

| File | Summary |
|---|---|
| `src/parser/item.rs` | Regex → recursive descent migration with smart token reconstruction |
| `src/codegen.rs` | `declare_extern_functions()` for LLVM IR extern declarations |
| `src/main.rs` | `resolve_source_for_span()`, `collect_extern_blocks()`, `mod mir;` |
| `src/verification.rs` | LinearityCtx wired into VCtx via RefCell, borrow/consume/check_alive at call sites |
| `src/mir.rs` | **New** — MIR data structures + HIR → MIR lowering + 6 unit tests |
| `src/hir.rs` | Updated MIR TODO comment |
| `docs/ROADMAP.md` | P1-A LLVM codegen ✅, Phase 4 status updated |
| `docs/ARCHITECTURE.md` | Pipeline diagram + source file table updated |
| `docs/CHANGELOG.md` | This entry |

### Test Results

- 140 tests passing (134 original + 6 new MIR tests)

---

## PR #62: Parser Migration — Recursive Descent with Proper Lexer

### Summary

Migrates the parser from regex-based approach to a full recursive descent parser with proper lexer. Replaces monolithic `src/parser.rs` (3,052 lines) with 7 focused modules under `src/parser/`. Also incorporates PR #61's `contract()` clause parsing for higher-order function parameters.

### Parser Module Structure

| Module | Role |
|---|---|
| `src/parser/mod.rs` | Public API, `ParseContext` struct, 84+ tests |
| `src/parser/token.rs` | `Token` enum (60+ variants), `SpannedToken` with line/col/len |
| `src/parser/lexer.rs` | `Lexer` — source string → `Vec<SpannedToken>` with span tracking |
| `src/parser/ast.rs` | All AST types (`Expr`, `Stmt`, `Item`, `Atom`, etc.) |
| `src/parser/expr.rs` | Pratt parser for expressions (operator precedence via binding power) |
| `src/parser/item.rs` | Recursive descent for top-level items (replaces ~15 regex patterns) |
| `src/parser/pattern.rs` | Match arm pattern parsing |

### Key Changes

- **Lexer**: Proper tokenization with span tracking (line/col/len per token), handles comments, string literals, multi-character operators (`==`, `!=`, `>=`, `<=`, `=>`, `&&`, `||`, `|>`, `->`)
- **Pratt Parser**: Extensible operator precedence via binding power table — trivial to add `|>`, `@`, future operators
- **Item Parsing**: All top-level items (import, type, struct, enum, trait, impl, resource, effect, extern, atom) parsed via recursive descent instead of regex
- **contract() Clause**: `Param.fn_contract_requires` and `Param.fn_contract_ensures` fields for higher-order function parameter contracts (from PR #61)
- **Keyword Field Access**: Keywords like `mode`, `priority` correctly handled as field names after `.` and as function names in expression contexts
- **Backward Compatible**: All public APIs preserved (`parse_module`, `parse_expression`, `parse_body_expr`, `parse_atom`, `tokenize`) — zero caller changes needed

### Unblocks

- Phase 2: Basic Effect System (`<E: Effect>` generic syntax)
- Phase C: Lambda syntax (`fn(x) => x + 1`)
- MIR introduction (CFG with accurate source spans)

---

## PR #61: call_with_contract — Z3 Verification of Higher-Order Functions

### Summary

Implements `call_with_contract` in the verification engine so that higher-order functions (`map`, `fold_left`, `result_map`, etc.) can be formally verified by Z3 without `trusted` markers.

### Key Changes

- **`contract(f)` clause syntax**: Declare requires/ensures constraints for function parameters
- **Phase B verification**: `CallRef` dynamic case expands contracts via Z3 (requires validation + ensures assertion)
- **Removed `trusted`** from `map`, `fold_left`, `list_map`, `result_map`, `apply`, `apply_twice`, `fold_two`
- **Documentation**: `instruction.md` §3.5 — contract syntax reference

### Test Results

- `tests/test_call_with_contract.mm`: 10/10 atoms verified
- `std/option.mm`: 8/8 verified (including `map` without `trusted`)
- `std/result.mm`: 12/12 verified (including `result_map` without `trusted`)
- `std/list.mm`: `fold_left` and `list_map` verified without `trusted`

---

## Effect System: Inference, Refinement Types × Effects, Hierarchy

### Summary

Implements comprehensive Effect Inference and Refinement Types × Effects integration with a hybrid verification approach (Constant Folding + Symbolic String ID).

### Effect System Core

- **Effect/EffectDef structs**: `Effect` with params, `EffectDef` with constraint and `parent:` for hierarchy
- **Parser**: `effects: [...]` clause in atoms, `effect` declarations with `parent:` and `where` constraints
- **Effect Hierarchy (Subtyping)**: `parent:` field enables Network → HttpRead/TcpConnect relationships
- **`get_effect_ancestors()` / `is_subeffect()`**: Traverse hierarchy chain for subtype checking

### Effect Inference

- **`infer_effects()`**: Call graph traversal infers required effects from callee atoms
- **`infer_effects_json()`**: JSON serialization for CLI/MCP integration
- **`verify_effect_consistency()`**: Checks declared vs inferred effects with subtyping support

### Hybrid Path Verification

- **Constant Folding**: Rust-side compile-time check for literal path constraints (e.g., `starts_with`)
- **Symbolic String ID**: Path strings mapped to Z3 Int sort for variable path verification
- **`verify_effect_params()`**: Effect parameter constraint verification

### CLI & MCP

- **`mumei infer-effects <file>`**: New CLI subcommand for JSON effect inference output
- **`get_inferred_effects` MCP tool**: Pre-check tool for AI to verify required permissions before writing code

### File Consistency

- All transpilers (Rust/Go/TypeScript) output effect annotations as doc comments
- LLVM IR codegen includes effect metadata
- LSP hover displays effect information
- Resolver handles `Item::EffectDef` registration with FQN support
- `compute_atom_hash()` includes effect fields for cache invalidation

### Documentation

- **ROADMAP.md**: Z3 String Sort migration plan + Effect hierarchy extensions
- **ARCHITECTURE.md**: Updated verification steps (1f, 1g) and pipeline diagram
- **instruction.md**: Updated coding conventions for `Item::EffectDef` and `Atom.effects`

---

## PR #35: miette Rich Diagnostics (Phase 1) + Higher-Order Functions `atom_ref` (Phase 2)

### Summary

Replaces plain-text error output with [miette](https://crates.io/crates/miette)-powered rich diagnostics (colored output, source code context, underline highlighting, actionable suggestions). Introduces first-class function references via `atom_ref(name)` and indirect invocation via `call(f, args...)` with automatic contract propagation through Z3.

### Phase 1: miette Integration

- `MumeiError` now derives `thiserror::Error` + `miette::Diagnostic` with `NamedSource`, `SourceSpan`, and `#[help]`
- `span_to_source_span()` converts line/col/len `Span` → byte-offset `SourceSpan` (handles `\n` and `\r\n`)
- Builder methods `.with_source()` and `.with_help()` for post-hoc error enrichment
- `original_span: Span` field preserved for LSP backward compatibility
- Help suggestions for: postcondition violations, precondition violations, division by zero, out-of-bounds, refinement type predicates

### Phase 2: Higher-Order Functions (Phase A)

- **AST**: `Expr::AtomRef { name }` and `Expr::CallRef { callee, args }` variants
- **Parser**: `atom_ref(name)` and `call(expr, args...)` in `parse_primary()`; depth-tracking parenthesis parser for nested `atom_ref(i64, i64) -> i64` in parameter lists
- **Verification**: `CallRef` resolves `atom_ref(concrete_name)` contracts; parametric function-type parameters return unconstrained symbolic values (atoms must be `trusted`)
- **Codegen**: `AtomRef` → function pointer via `ptr_to_int` with lazy forward declaration; `CallRef` → direct call optimization or `build_indirect_call`
- **Transpilers**: Function type mapping for Rust (`fn(T) -> R`), Go (`func(T) R`), TypeScript (`(arg: number) => number`)
- **Std library**: `map` (option.mm), `fold_left`/`list_map` (list.mm), `result_map` (result.mm) — all `trusted` for Phase A
- **Example**: `examples/higher_order_demo.mm`

### Bug Fixes

- Fixed `to_detail()` LSP regression — `original_span` field restores `Span` propagation
- Fixed `parse_atom` regex `[^)]*` — replaced with depth-tracking parenthesis parser
- Fixed `collect_callees` missing `AtomRef`/`CallRef` match arms (cycle detection)
- Fixed `count_self_calls` missing `AtomRef`/`CallRef` match arms (async recursion depth)
- Fixed `collect_acquire_resources` missing `AtomRef`/`CallRef` match arms (BMC resource safety)
- Fixed `body_contains_float` missing recursion into `CallRef` args (Rust transpiler)
- Fixed codegen forward reference — `AtomRef` lazily declares functions not yet in LLVM module
- Fixed indirect call f64 type — inspects actual argument types via `is_float_value()`

### Files Changed

| File | Summary |
|---|---|
| `src/verification.rs` | `MumeiError` restructured with miette derives, `span_to_source_span`, `original_span`, `AtomRef`/`CallRef` in `expr_to_z3`/`collect_callees`/`count_self_calls` |
| `src/parser.rs` | `AtomRef`/`CallRef` expr variants, depth-tracking param parser, `split_params`, fn type parsing |
| `src/codegen.rs` | `AtomRef` → `ptr_to_int` with lazy declare, `CallRef` → direct/indirect call |
| `src/main.rs` | miette handler init, `load_and_prepare` returns source, `with_source` at all error sites |
| `src/ast.rs` | `TypeRef::fn_type()`, `is_fn_type()`, monomorphizer `AtomRef`/`CallRef` traversal |
| `src/transpiler/*.rs` | Function type mapping, `AtomRef`/`CallRef` formatting |
| `src/lsp.rs` | `to_detail()` now uses `original_span` for LSP positioning |
| `Cargo.toml` | Added `miette` (v7, fancy) and `thiserror` (v2) |
| `std/option.mm` | `trusted atom map` with `atom_ref` parameter |
| `std/result.mm` | `trusted atom result_map` with `atom_ref` parameter |
| `std/list.mm` | `trusted atom fold_left`/`list_map` with `atom_ref` parameters |
| `examples/higher_order_demo.mm` | **New** — `atom_ref` + `call` demonstration |
| `docs/DIAGNOSTICS.md` | Rewritten for miette integration (English) |
| `README.md` | Higher-order functions section, rich diagnostics showcase, roadmap updates |

---

## PR #32: Strategic Roadmap v0.3.0+ — Full Implementation (P1 + P2 + P3)

### Summary

Implements all 3 priorities from the strategic roadmap defined in PR #31.
Network-first standard library, runtime portability, and CLI tools.

### Implementation Highlights

| Priority | Phase | Implementation |
|---|---|---|
| P1-A | FFI Bridge | `src/main.rs` + `src/resolver.rs`: extern → trusted atom auto-registration |
| P1-B | std.json | `std/json.mm`: 19 atoms (parse, stringify, get, array, object) |
| P1-C | std.http | `std/http.mm`: 11 atoms (get, post, put, delete, status, body) + reqwest dependency |
| P1-D | Integration Demo | `examples/http_json_demo.mm`: task_group + HTTP + JSON parallel processing |
| P2-A | CI Portability | `release.yml`: LLVM 17 apt setup + dependency libraries (aarch64-linux planned) |
| P2-B | Homebrew | `scripts/homebrew/mumei.rb`: Formula template |
| P2-C | WebInstall | `scripts/install.sh`: curl \| sh installer |
| P3-A | REPL | `src/main.rs`: `mumei repl` command (interactive execution) |
| P3-B | Doc Gen | `src/main.rs`: `mumei doc` command (HTML/Markdown auto-generation) |
| P3-C | Integration | `:load std/http.mm` in REPL → HTTP atoms available |

### Files Changed

| File | Summary |
|---|---|
| `src/main.rs` | FFI Bridge, `mumei repl`, `mumei doc` commands |
| `src/resolver.rs` | ExternBlock → trusted atom registration (via import) |
| `Cargo.toml` | inkwell fix (0.5.0), reqwest added |
| `std/json.mm` | **New** — JSON operations standard library (19 atoms) |
| `std/http.mm` | **New** — HTTP client standard library (11 atoms) |
| `examples/http_json_demo.mm` | **New** — task_group + HTTP + JSON integration demo |
| `scripts/install.sh` | **New** — curl \| sh installer |
| `scripts/homebrew/mumei.rb` | **New** — Homebrew Formula template |
| `.github/workflows/release.yml` | LLVM 17 apt setup + dependency libraries |
| `docs/STDLIB.md` | std.json, std.http reference updated |
| `docs/ROADMAP.md` | Status updated to Implemented |
| `docs/CHANGELOG.md` | This changelog entry |

---

## PR #31: Strategic Roadmap v0.3.0+ (docs update)

### Summary

Defines 3 strategic roadmap priorities to evolve Mumei from an experimental language to a practical tool.
All related documentation updated with priorities, dependencies, and timelines.

### 3 Strategic Priorities

| Priority | Theme | Key Deliverable |
|---|---|---|
| 🥇 P1 | Network-First Standard Library | FFI Bridge + std.json + std.http |
| 🥈 P2 | Runtime Portability | Static linking + Homebrew + WebInstall |
| 🥉 P3 | CLI Developer Experience | mumei repl + mumei doc |

### Files Changed

| File | Summary |
|---|---|
| `docs/ROADMAP.md` | **New** — Detailed strategic roadmap (Phase A–D, dependencies, success metrics, timeline) |
| `README.md` | Added std.json, Runtime Portability, REPL, doc gen to Roadmap section |
| `instruction.md` | §11 rewritten as Strategic Roadmap v0.3.0+ (3 priorities) |
| `docs/TOOLCHAIN.md` | Future Roadmap updated to 3-priority table format |
| `docs/FFI.md` | Added FFI Bridge Completion implementation plan to future extensions |
| `docs/CONCURRENCY.md` | Added std.http integration demo + Task refinement items |
| `docs/STDLIB.md` | Added Planned: std/json.mm + std/http.mm sections |
| `docs/CHANGELOG.md` | This changelog entry |

---

## PR #16 (feature/alloc → develop)

### Summary

This PR implements dynamic memory management, ownership system, borrowing, and completes the remaining roadmap items (except LSP) for the Mumei language.

---

## Phase 1–3: Standard Prelude Foundation

- **`std/prelude.mm`**: `Eq`/`Ord`/`Numeric` traits with Z3 laws, `Option<T>`/`Result<T,E>`/`List<T>`/`Pair<T,U>` ADTs, `Sequential`/`Hashable` abstract interfaces
- **`src/resolver.rs`**: `resolve_prelude()` for auto-import
- **`src/main.rs`**: Prelude auto-loading in `load_and_prepare()`

## Phase 4: Trait Method Refinement Constraints

- `TraitMethod.param_constraints` field in `src/parser.rs`
- Syntax: `fn div(a: Self, b: Self where v != 0) -> Self;`
- `Numeric` trait gains `div` with zero-division prevention

## Phase 5: Law Body Expansion

- `substitute_method_calls()` in `src/verification.rs`
- Word-boundary-aware `replace_word()` substitution
- `split_args()` for nested parenthesis handling
- Error messages now show expanded law expressions

## Phase 6: Dynamic Memory (alloc)

- **`std/alloc.mm`**: `RawPtr`, `NullablePtr`, `Owned` trait, `Vector<T>`, `HashMap<K,V>`
- **`src/verification.rs`**: `LinearityCtx` — ownership + borrowing tracking
- **`src/codegen.rs`**: `alloc_raw` → `malloc`, `dealloc_raw` → `free` (LLVM IR)

## Ownership & Borrowing

- **`consume` modifier**: `Atom.consumed_params` parsed from `consume x;` syntax
- **`ref` keyword**: `Param.is_ref` parsed from `ref v: T` syntax
- **Z3 integration**: `__alive_` / `__borrowed_` symbolic Bools
- **LinearityCtx**: `register()`, `consume()`, `borrow()`, `release_borrow()`, `check_alive()`
- **Transpiler**: Rust `ref` → `&T`, TypeScript `ref` → `/* readonly */`

## HashMap\<K, V\>

- `struct HashMap<K, V> { buckets, size, capacity }` with field constraints
- 11 verified atoms: `map_new`, `map_insert`, `map_get`, `map_contains_key`, `map_remove`, `map_size`, `map_is_empty`, `map_rehash`, `map_drop`, `map_insert_safe`, `map_should_rehash`

## Equality Ensures Propagation

- `ensures: result == n + 1` now propagates through chained calls
- `propagate_equality_from_ensures()` recursively extracts `result == expr` from `&&`-joined ensures

## FQN Dot-Notation

- `math.add(x, y)` resolved as `math::add` in both verification and codegen
- Automatic `.` → `::` conversion

## Incremental Build

- `.mumei/cache/verification_cache.json` with enhanced per-atom verification cache
- `compute_proof_hash()`: hashes `name | requires | ensures | body_expr | consume | ref | effects | trust | callee signatures | type predicates`
- Transitive dependency tracking: callee contract changes automatically invalidate callers
- `VerificationCacheEntry`: stores `proof_hash`, `result`, `dependencies`, `type_deps`, `timestamp`
- Old `.mumei_build_cache` automatically migrated via `migrate_old_cache()`
- Unchanged atoms skip Z3 verification
- Cache invalidation on verification failure

## Nested Struct Support

- `v.point.x` resolved via recursive `build_field_path()`
- Path flattening: `["v", "point", "x"]` → `v_point_x` / `__struct_v_point_x`
- LLVM codegen: recursive `extract_value` chains

## Struct Method Definitions

- `StructDef.method_names` field for FQN registration as `Stack::push`

## Negative Test Suite

8 test files in `tests/negative/`:

| File | Tests |
|---|---|
| `postcondition_fail.mm` | ensures violation |
| `division_by_zero.mm` | zero-division detection |
| `array_oob.mm` | out-of-bounds access |
| `match_non_exhaustive.mm` | non-exhaustive match |
| `consume_ref_conflict.mm` | ref + consume conflict |
| `invariant_fail.mm` | loop invariant initial failure |
| `requires_not_met.mm` | inter-atom precondition violation |
| `termination_fail.mm` | non-decreasing ranking function |

---

## Files Changed

| File | Summary |
|---|---|
| `std/prelude.mm` | Traits, ADTs, interfaces, alloc reference |
| `std/alloc.mm` | **New** — Vector, HashMap, ownership primitives |
| `src/parser.rs` | `param_constraints`, `consumed_params`, `is_ref`, `method_names` |
| `src/verification.rs` | LinearityCtx, law expansion, equality propagation, nested struct, FQN |
| `src/codegen.rs` | malloc/free, FQN dot-notation, nested extract_value |
| `src/resolver.rs` | Prelude auto-load, incremental build cache |
| `src/main.rs` | Prelude integration, incremental build in verify/build |
| `src/transpiler/rust.rs` | `ref` → `&T` |
| `src/transpiler/typescript.ts` | `ref` → `/* readonly */` |
| `tests/negative/*.mm` | 8 negative test files |
| `README.md` | Full documentation update |
| `docs/STDLIB.md` | **New** — Standard library reference |
| `docs/CHANGELOG.md` | **New** — This file |

---

## Remaining Roadmap (pipeline integration pending)

The following data structures and logic are implemented but not yet wired into the compiler pipeline:

| Item | Data Structure | Status |
|---|---|---|
| Struct method parsing | `StructDef.method_names` | ⏳ Parser for `impl Stack { atom push(...) }` syntax |
| Trait method constraints | `TraitMethod.param_constraints` | ⏳ Z3 injection in `verify_impl` and inter-atom calls |
| Automatic borrow tracking | `LinearityCtx.borrow()` / `release_borrow()` | ✅ Integrated (PR #69) |
| Use-after-consume detection | `LinearityCtx.check_alive()` | ✅ Integrated (PR #69) |
| Effect tracking context | `EffectCtx` | ✅ Integrated (PR #69) |
| Security policy enforcement | `SecurityPolicy` | ✅ Integrated (PR #69) |
| Effect consistency check | `verify_effect_consistency()` | ✅ Integrated (PR #69, warning level) |
| Effect parameter constraints | `verify_effect_params()` | ✅ Integrated (PR #69) |
| Effect feedback | `build_effect_feedback()` | ✅ Integrated (PR #69) |
