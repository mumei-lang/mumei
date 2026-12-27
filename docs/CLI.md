---
layout: default
title: "CLI Reference — Mumei"
description: "Mumei CLI commands for running, verifying, emitting LLVM IR or binaries, and executing proof-driven programs."
keywords: "mumei CLI, formal verification CLI, LLVM, Z3, mumei run"
---

# Mumei CLI

For the exhaustive generated command, positional-argument, option, default, and
accepted-value list, see the [CLI Option Reference](CLI_REFERENCE.md). The
[Environment Variable Reference](ENV_REFERENCE.md) covers the complete set of
environment variables; this page remains the narrative guide. For adoption
ordering, CI maturity, and the cross-repository option-risk taxonomy, see the
[Cross-Repo Adoption Guide](ADOPTION_GUIDE.md).

## Installation

For environments without Homebrew, the Pages workflow publishes `scripts/install.sh` to `/install.sh`:

```bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash
curl -fsSL https://mumei-lang.github.io/mumei/install.sh | bash -s -- --version v0.7.7
```

To build from source, install LLVM 17 and Z3, then set the LLVM paths used by the Rust bindings:

```bash
export LLVM_SYS_170_PREFIX=/usr/lib/llvm-17
export LIBCLANG_PATH=/usr/lib/x86_64-linux-gnu
cargo install --path .
```

For the release and platform requirements, see [Toolchain setup](TOOLCHAIN.md).

## Capabilities

| Area | Capabilities |
| --- | --- |
| Language | `atom` contracts, refinement and generic types, traits with checked laws, temporal effects, ownership, borrowing, and structured-concurrency checks. |
| Verification | `mumei verify` uses Z3 for supported obligations; counterexamples are validated, while `unknown` stays inconclusive and can escalate to Lean. |
| Evidence & acceptance | `mumei verify --proof-cert`; `mumei verify-cert` with `--toolchain-pin`, `--evidence-pin`, `--runtime-policy`; Claim Book via `mumei claims` and opt-in `--require-dual-checker <LEAN_CERT> <SHA256>`; read-only `mumei inspect-contract`, `mumei inspect-source-hir`, and `mumei inspect-claim-graph`. |
| Native artifacts | `mumei build --emit llvm-ir` and `--emit c-header`; restricted pure-i64 `mumei native-bundle`; bounded `mumei native-bundle recheck-machine-tv`, not a verified compiler or general equivalence proof. |
| Tooling | `mumei lsp`, `mumei repl`, the MCP server, `mumei add`, `mumei publish`, and `mumei doc`. |

## `mumei run`

```bash
mumei run src/main.mm
mumei run src/main.mm --emit binary
mumei run src/main.mm --emit llvm-ir -o dist/app
```

`mumei run <file>` performs the native execution pipeline in one command:

1. parses and resolves the module, including imports and `mumei.toml` dependencies
2. verifies every atom with Z3
3. lowers all atoms into one LLVM module
4. exports `atom main()` as the C-compatible `main` entrypoint
5. compiles LLVM IR to an object file for `--emit binary`
6. links the object/IR with `clang` (falling back to `cc`/`gcc` for object files) and `runtime/mumei_runtime.c`
7. executes the resulting binary and returns its exit code

`atom main()` must be present and take no parameters. Its integer or floating-point result is converted to the process exit code. Runtime support includes channel helpers, named resource mutex lookup, and default effect-handler stubs for compiled `perform Effect.operation(...)` calls.

## `mumei inspect-contract`

```bash
mumei inspect-contract src/main.mm
mumei inspect-contract src/main.mm --format json
```

`inspect-contract` is a read-only view of canonical elaborated contracts after parsing, resolution, monomorphization, clause splitting, clause-mode classification, quantifier extraction, and HIR lowering. It does not run Z3 or write proof evidence. Use it to review surface-vs-elaborated contract differences, semantic mode, logic-fragment classification, and warnings such as trivial or empty contracts. The schema and honesty boundary are documented in [Canonical elaborated contract inspection](CANONICAL_CONTRACT.md).

## `mumei inspect-source-hir`

```bash
mumei inspect-source-hir src/main.mm
mumei inspect-source-hir src/main.mm --format json
```

`inspect-source-hir` is a read-only deterministic checker for the bounded `mumei.source-hir-pure-scalar/v1` source→HIR representation-correspondence profile. It does not run Z3, write proof evidence, verify MIR/LLVM, or establish semantic equivalence. JSON reports use schema `mumei.source-hir-correspondence/v1` and embed one `mumei.transformation-edge/v1` projection per atom. Outside-profile atoms remain `unsupported`; incomplete evidence remains `unchecked`. Exit codes are `0` when at least one atom is present and all atoms are checked, `1` when any atom is inconsistent, and `3` when no atom is present or evidence is unchecked or unsupported. The exact profile, hash-identity boundary, and consumer recheck procedure are documented in [Source→HIR correspondence profile](SOURCE_HIR_CORRESPONDENCE.md).

## `mumei verify`

```bash
mumei verify src/main.mm
mumei verify src/            # every .mm file under the directory
mumei verify src/main.mm --json --proof-cert
mumei verify src/main.mm --proof-store
mumei build src/main.mm --proof-store
```

Postcondition verification checks whether the requires and body constraints
form a reachable context. An unreachable context remains a contradiction
failure; the report classifies its ensures clauses as vacuous and includes a
diagnostic. Ensures entries in `report.json` include the context reachability
and an outcome for each non-trivial clause.

The opt-in `--enable-vacuity-check` flag runs Phase 1i: up to ten
deterministic, one-site mutants are checked through the real verifier. A
surviving mutant fails the atom; only structured `Rejected` verdicts count as
kills, while unknown or otherwise unanalyzable mutants do not. No-op `Pow`
mutations are skipped. This shares the site-mutant engine with
[`mumei controls`](CONTROLS.md), which provides a fuller per-atom report.

### Profiles

`--profile strict` enables `--strict-imports`, `--strict-array-types`, and
`--warn-fragment`. `--profile audit` enables those checks plus
`--warn-untyped-arrays`, `--enable-vacuity-check`, and `--detect-loops`.

| Profile | Enabled flags |
|---|---|
| `strict` | `--strict-imports`, `--strict-array-types`, `--warn-fragment` |
| `audit` | All `strict` flags, `--warn-untyped-arrays`, `--enable-vacuity-check`, `--detect-loops` |

An explicit `--profile` overrides `[verify].profile` in `mumei.toml`; otherwise
the manifest profile is used. Explicit flags still apply, and a profile never
turns a flag off. `--suggest-cegis` still requires an explicit
`--detect-loops`, because clap's `requires` check only sees CLI flags.

### Effective settings with `mumei config`

`mumei config` reports the discovered `mumei.toml`, its verify profile, and
registered environment variables. Use `--all` to include unset variables and
`--json` for machine-readable output. Values of variables classified as
sensitive in the registry are never printed, only whether they are set. URLs
are shown without credentials, query, or fragment. The CLI `--profile` is
per-invocation, so this command reports only the manifest profile.

The local proof store is opt-in with `--proof-store` or `[proof] store = true`
in `mumei.toml`. `MUMEI_PROOF_STORE` selects its directory; otherwise it uses
`$HOME/.mumei/proof-store`. Setting the environment variable does not enable
the store. In `build`, `[proof] cache = false` disables it; an explicit
`--proof-store` then prints a warning. Only successful Z3 proofs are stored.
Trusted atoms, Lean-verified results, escalation candidates, failures, and
inconclusive results are never stored or reused.
On Unix, store directories are created with mode `0700` and entry files with
mode `0600`; existing group- or other-writable directories and entries are
refused. Store directories and entry files must be owned by the current
effective user; stores owned by another user are ignored with a warning.

### `mumei proof-store`

```bash
mumei proof-store stats [--dir <directory>] [--json]
mumei proof-store prune [--dir <directory>] [--older-than-days <N>] [--invalid]
```

`stats` reports the entry count, total bytes, and invalid-entry count.
`prune` removes entries selected by age and/or invalidity; at least one
selector is required (otherwise the command exits with code 4).

### Exit codes

Only `0` and `1` are verdicts about the program. Every other code means the
verifier never judged the obligations, so a CI or benchmark harness should
treat it as "no verdict" rather than as a caught counterexample. `1` keeps its
historical meaning (rejection), so callers that only distinguish `0` / `1`
keep working.

| Code | Meaning | Typical cause |
|---|---|---|
| `0` | Verified | every obligation discharged (or delegated to an accepted certificate) |
| `1` | Rejected | confirmed Z3 counterexample, contract / type / session-protocol violation, strict array-type violation |
| `2` | Usage error | invalid command-line arguments (reported by the argument parser), including unsupported `--emit` / `--no-emit` targets |
| `3` | Inconclusive | no confirmed counterexample, but an obligation ended `unknown` / `timeout` / `resource_limit`, Z3's model was classified a spurious candidate (`spurious_candidate`: the counterexample replay could not confirm it), the obligation was reported `unverifiable` (unsupported Z3 clause), a cross-file session check exceeded its bounds, or a `--escalate-lean` candidate was left inconclusive by Z3 and not discharged by the Lean bridge |
| `4` | Input error | the input file, a `--cross-spec-files` entry, or the directory could not be read, parsed, or resolved (missing file, unresolved import, empty directory) |
| `5` | Internal error | the verifier panicked, or an artifact / certificate / Lean-bridge step could not be completed |

For a directory run the process exit code is the most severe per-file outcome
(`5` > `4` > `1` > `3` > `0`); the per-file summary still lists each file's
own result. Rejected obligations are still counted in the `failed` field of the
printed summary and of `--json` output. The `--json` payload also carries the
outcome directly: `exit_code` is the process exit code from the table above,
`infra_errors` counts internal failures, and `status` is `passed` / `failed`
(rejected) / `unverifiable` / `inconclusive` / `input_error` / `internal_error`
in agreement with `exit_code` (a run whose only open items are Lean escalation
candidates or an infrastructure error reports the aggregate summary rather than
the single atom's `report.json`). A single-file run whose atoms all verified
prints the last atom's `report.json` instead of the summary, with `exit_code: 0`.
When a run includes the last atom's report fields in stdout, its top-level
`status` still describes the run. For example, constraint-budget exhaustion
can produce an atom report with `status: "failed"` while the run reports
`status: "inconclusive"` and exits `3`.
An atom whose body was not checked retains `trusted` or `unverified` on a
project-cache hit. Warnings for unchecked covers on trusted atoms appear in the
main JSON even if a later atom supplies the report. Runs that stop before any
atom is checked — unreadable input, an unresolved import, a failed
`--cross-spec-files` load, Z3 unavailable — still print one summary payload
with zero counts and the reason under `diagnostics`, so stdout is a single
JSON document for every single-file run that gets past argument parsing.
When an unsupported contract clause is skipped during proof, its atom is
`unverifiable` rather than successful, in both the default and strict profiles.
The JSON includes `skipped_clauses` (count) and `skipped_clause_details`
(entries containing the atom and a diagnostic with the clause and reason).
If an atom would pass but depends on an import without accepted certificate
evidence, it is `unverifiable` (exit `3`), with an `unproven_import`
diagnostic naming the dependency. This is not a skipped contract clause and
does not replace a syntax, type, or proof rejection. With `--strict-imports`,
ordinary imports require accepted evidence at load time; an otherwise passing
caller that uses an uncertified implicit prelude atom gets an input error
(exit `4`). Loading an unused implicit prelude does not require a certificate.
When a cross-file session protocol exceeds the state or role limit, the main
JSON lists the unchecked effects and exceeded bounds in `session_analysis_skips`
and reports `session_analysis_skipped` warnings. The run is `inconclusive`
(exit `3`) unless another check determines a stronger outcome.
For this inconclusive case, `--emit loss-vector` reports
`verification_unverifiable` rather than `verification_passed`.
If an executed `cover` query returns solver Unknown, verification is
`inconclusive` (exit `3`) unless another check determines a stronger outcome.
The main JSON reports a `cover_solver_unknown` warning; this is not a skipped
contract clause and there is no cover witness.
If the temporal effect merge probe is skipped for exceeding its MIR
complexity budget, the main JSON reports a
`temporal_merge_budget_exceeded` warning and the run is `inconclusive`
(exit `3`) unless another check determines a stronger outcome.
Usage errors (`2`) are reported by the argument parser on stderr and print no
JSON. `--emit loss-vector` / `--emit structured-feedback` print the emitted
artifact to stdout as a second JSON document ahead of the summary. A directory
run with `--json` prints one payload per file followed by the text summary;
parse it line-oriented or verify files individually.

### Replay a scalar counterexample

```sh
mumei verify withdraw.mm --emit repro --report-dir reports
mumei verify reports/withdraw.repro.mm
```

For a scalar refutation with concrete inputs and a recorded violated clause,
`--emit repro` writes `<stem>.repro.json` and, when the expression can be
reproduced without dependencies, `<stem>.repro.mm`. They go in
`--report-dir` or, if omitted, the current directory. Multiple files or
refutations get numbered suffixes. Verification without `--emit repro` does
not create replay files; ordinary reports are unchanged. Passed, inconclusive,
and unsupported checks produce no replay files.

The fixture pins the recorded inputs; use the semantic flags shown in its
header when replaying it. The JSON labels fidelity as exact, bounded,
approximate, or partial, and does not invent missing path or branch data.
Finite replay is **not deductive proof**: it checks only the recorded input
under the recorded model profile. Passing replay does not prove absence of
bugs, and bounded or approximate evidence retains those limitations.

## `mumei publish`

Publication aborts (exit `1`) if an atom or implementation method would
verify only by relying on a contract from an uncertified import or implicit
prelude. The diagnostic names the dependency. Generate an accepted proof
certificate for the dependency before retrying; merely loading an unused
import does not block publication.

## `mumei verify-cert`

`mumei verify-cert <certificate> <input>` checks certificate entries against
the current source. Trusted entries remain distinct from solver-proven entries
and do not fail `--strict`.

| Result | Meaning |
|---|---|
| `proven` | The source matches and the certificate records solver-proven evidence. |
| `trusted` | The source matches and the certificate records a trusted atom; its body was not checked. |
| `changed` | The source content hash differs from the certificate. |
| `dependency_changed` | A resolved dependency contract or effect definition differs from the certificate. |
| `dependency_unchecked` | One or more dependency hashes are absent or could not be resolved. |
| `stale_translator` | Lean translator metadata does not match the current version. |
| `unproven` | The source matches, but the certificate does not establish the contract. |
| `axiom_rejected` | The Lean axiom audit rejected the certificate evidence. |
| `missing` | The source contains no matching certificate entry. |

Dependency freshness includes resolved effect definitions under
`effect:<name>` keys, including definitions reached through `parent` and
`includes`.

The command exits 1 for a tampered certificate, `unproven`, `axiom_rejected`,
or `missing`. With `--strict`, it also exits 1 for `changed`,
`dependency_changed`, `dependency_unchecked`, or certificate integrity that
cannot be established because `certificate_hash` is absent or non-comparable
across mumei versions. A missing, unparseable, or runtime-mismatched recorded
Z3 version is a warning by default; `--require-z3-match` makes either
condition exit non-zero after the normal results are printed. This flag is
independent of `--strict`. The command exits 0 otherwise.

Use `--toolchain-pin <PATH>` to require an exact match against expected
values in a [toolchain pin file](PROOF_CERTIFICATE.md#toolchain-pins). Any
mismatch, unrecorded pinned value, or invalid pin file makes the command exit
1. This compares recorded certificate values to the supplied pin, not to the
running toolchain, and does not authenticate the publisher.

`--json` writes a toolchain report to stdout and sends the normal source
verification output to stderr. The report distinguishes `observed_toolchain`
from `pin_verification`; without a pin file the status is `unchecked`. Use the
process exit code to check the combined result, including source verification.

## `mumei claims`

```bash
mumei claims <input.mm> [--cert <path>] [--format json|md|both]
  [--out-dir <directory>] [--controls] [--max-mutants <N>]
  [--observations <harvest.json>] [--trust-inventory]
  [--trust-baseline <PATH> [--trust-approvals <PATH>]]
  [--require-discriminating] [--require-complete] [--require-grade <G0..G5>]
```

`claims` writes a read-only Claim Book report. `--controls` attaches negative
control results to claims; `--max-mutants` sets the per-atom cap (default 32)
and requires `--controls`. `--require-discriminating` enables controls and
fails with exit 1 if any claim is weak or inconclusive. It may be combined
with `--require-grade` and `--require-complete`; reports are written before any
requested gate is evaluated. `--require-complete` requires non-empty claims and
complete dependency coverage, independently of grades and controls. It exits 1
on missing direct/transitive dependencies or ambiguous method-name resolution;
without the flag, existing completeness reporting does not cause rejection.
`--observations` accepts the `mumei.test-harvest/v1` JSON file used by
`mumei observe` and attaches its verdict counts to Claim Book claims. Supporting
observations can lift eligible G0 claims to G2; contradictions never lift a
grade. Controls remain orthogonal to grades. Without `--observations`, its
optional JSON and Markdown output is omitted.
Controls do not affect grades or freshness. Without `--controls`, JSON and
Markdown output are unchanged. Equivalent mutants beyond the generator's
small syntactic filter can still survive and require human judgment; see
[Contract controls](CONTROLS.md) and the [Claim Book guide](CLAIMBOOK.md).

`--trust-inventory` adds a module-level trust boundary summary and reports
transitively dependent atoms. See [Trust Inventory](CLAIMBOOK.md#trust-inventory).
`--trust-baseline` enables the inventory and rejects new trust boundaries
unless an exact matching record is supplied via `--trust-approvals`.
See [Approval gate](CLAIMBOOK.md#approval-gate) for the record format and CI example.

## `mumei erosion`

```bash
mumei erosion <candidate.mm> --baseline <baseline.mm> [--json]
```

Compares the contracts in a candidate file with the same atoms in a baseline
file. A result distinguishes preserved, strengthened, and refined contracts
from missing or weakened contracts. The command checks top-level atoms and
implementation methods; newly added atoms are reported for information.
`--json` prints the deterministic `mumei.erosion-report/v1` report to standard
output. The command does not write report files.

Exit codes are `0` when no erosion is found, `1` when at least one baseline
contract is missing, mismatched, weakened, or inconclusive, and `4` for an
input or candidate-loading error. See [Contract Erosion](EROSION.md) for the
report schema and status definitions.

## `mumei charter`

```bash
mumei charter lock [--charter <file>]... [--lock <path>]
mumei charter check <impl.mm> [--charter <file>]... [--lock <path>] [--cert <path>] [--require-grade <G0..G5>] [--allow-lean-verified] [--json]
```

`charter lock` writes deterministic hashes for the selected Charter files.
`charter check` verifies the lock, checks that implementation atoms have the
same signatures as the Charter atoms, and proves that their contracts refine
the Charter contracts. With `--cert`, it also requires each otherwise-passing
atom to meet the certificate's effective Seal Grade, defaulting to G4.
`--require-grade` selects a threshold from G0 through G5, and
`--allow-lean-verified` accepts current Lean-verified certificate evidence.
The grade gate builds a read-only Claim Book from the current implementation
and certificate; incomplete dependency coverage is reported but does not by
itself fail the gate. When `mumei.toml` has a `[charter]` section, its
`files` and `lock` values supply defaults; the lock path defaults to
`charter.lock`. A check covers every Charter in the lock plus any files passed
with `--charter`. A Charter symlink that resolves outside the project is
rejected.

The check writes `charter_report.json`; `--json` also prints the report to
standard output. Its top-level `status` is `pass` or `fail`, and every atom
result identifies its relative Charter path. When a matching claim exists,
certificate-backed results include `effective_grade` and
`effective_grade_complete`. If the lock is mismatched, otherwise-passing
atoms are marked `unpinned` after the grade check. A passing check exits `0`,
a failed gate exits `1`, and an input or report I/O error exits `4`. See
[Charter](CHARTER.md) for the file format, lock behavior, and check semantics.

## `mumei controls`

```bash
mumei controls src/main.mm
mumei controls src/main.mm --json --atom Point::get
mumei controls src/main.mm --max-mutants 16
```

`controls` reports whether each verified atom contract rejects deterministic
one-site implementation mutations. It defaults to 32 mutants per atom and
supports an optional qualified atom filter. JSON reports use
`mumei.controls-report/v1`. Exit code `0` means no atom is weak, `1` means at
least one mutation survived, and `4` indicates missing or unparsable input or
an unknown atom. See [Contract controls](CONTROLS.md) for statuses, outcomes,
and the distinction from `verify --enable-vacuity-check`.

## `mumei observe`

```bash
mumei observe src/main.mm test-harvest.json
mumei observe src/main.mm test-harvest.json --json --atom Point::get
```

`observe` checks `mumei.test-harvest/v1` examples, relations, expected
rejections, and property-test observations against atom contracts using the
verifier. A property observation declares its generator `variables` (with
optional inclusive `min`/`max` bounds), `assumptions`, `args` that pin atom
parameters to literals or generator variables, and a `predicate` over those
variables and `result`.

JSON output uses `mumei.observation-check/v1`; each observation is `consistent`,
`contradicts_ensures`, `outside_requires`, `rejection_explained`,
`requires_admits_rejected`, `entailed`, `not_entailed`,
`domain_exceeds_requires`, `inconclusive`, or `not_checked`. Property checks
distinguish a contract that entails the predicate from one that does not, and
report when the generator domain extends beyond `requires`. Exit code `1`
indicates a contradiction or a rejected input admitted by `requires`;
`outside_requires` and `rejection_explained` never fail the run. For a relation,
`contradicts_ensures` means no result the contract allows satisfies the tested
predicate. Code `4` indicates invalid input or an unparsable source file.
`--atom` filters by the observation's target name.

### SARIF output

`mumei verify <file-or-directory> --emit sarif` writes a SARIF 2.1.0 log to
`<report-dir or .>/report.sarif`. A directory run contains the results from all
files in one log. Each result refers to an existing failure type, verification
outcome, or status; its `properties` always includes `atom` and `obligation`
(`requires`, `ensures`, `cover`, `atom`, `lean_proof`, `trait_law`, or
`session_protocol`), with `clause`,
`label`, `outcome`, `failure_type`, `z3_result`, `context_reachability`,
`counterexample`, `counterexample_fidelity`, and `witness` when available.
Session-protocol results also include `effect`, `protocol_state`,
`protocol_path`, `callee_atom`, and `suggested_fix`.
Covered cover clauses are represented as pass results (`kind: "pass"`,
`level: "none"`). `ruleIndex` refers to the matching entry in the run's rules.
A rule's `defaultConfiguration.level` is the most severe level among its
results (`error` > `warning` > `note` > `none`); rule order follows first use.

| Finding | SARIF rule ID | Level |
|---|---|---|
| Failed atom or postcondition | report failure type (or `failed`) | `error` |
| Spurious counterexample candidate | `spurious_candidate` | `warning` (review) |
| Vacuous, unknown, or skipped ensures clause | `vacuous`, `unknown`, or `skipped` | `warning` |
| Unverifiable atom | `unverifiable` | `warning` |
| Unknown cover result | `unknown` | `warning` |
| Covered cover result | `covered` | `none` (pass result) |
| Assumed clause | `assumed_clause` | `note` |
| Axiom-audit rejection | `axiom_rejected` | `warning` |
| Trait-law or impl error | `trait_law_violated` when a law has a counterexample; solver result when inconclusive; otherwise `failed` (e.g. a missing method or trait) | `error` (`warning` when inconclusive) |
| Session protocol violation | violation kind (`duality_mismatch`, `unreachable_receive`, `deadlock_no_progress`) | `error` |

The SARIF invocation records the combined process exit code (including all
files in a directory run); `executionSuccessful` is true for exit codes 0, 1,
and 3. Requesting SARIF does not change verification verdicts, the `--json`
payload, or the exit-code contract above.

### Bounding normal verification

`mumei verify --verifier-resource-limit N` sets a positive Z3 `rlimit` for
each solver query in normal verification, including specification checks,
body and law checks, and Unknown retries. A retry never uses more than the
smaller of `N` and its existing limit. This is not a wall-clock timeout or a
shared budget across queries, atoms or files. If a query exhausts the limit,
the atom is inconclusive rather than verified (exit code 3 when there is no
definite rejection). Omitting the flag keeps existing solver and cache behavior.

Bounded verification bypasses the project verification cache, proof store,
and SMT query cache so a pre-existing proof cannot stand in for a bounded
query. Existing import trust rules still apply to imported contracts.
`--solver-resource-limit` belongs to the separate evidence commands and is
not an alias for this flag. Independently requested Lean checks and
cross-spec reports are not part of the normal Z3 solver budget.

The opt-in `verifier_resource` object has `limit`,
`unknown_retry_fired`, and `exhausted`. It appears per atom in
`report.json` and `phases.json`, and in `report.json` when a trait law
exhausts the limit. In each file's `--json` result the booleans summarize
the verdict checks and `checks` maps atom or trait implementation names
to their individual observations. Checks not executed (for example, an
imported contract trusted under the existing import policy) have no entry.
If the run generates a proof certificate, its separate checks for
specification metadata are reported under `certificate_spec_validation`.
Exhausted metadata checks leave the certificate's corresponding
`spec_validation_result` unset; they do not change the verdict.
The certificate also records an explicit limit as
`mumei.cli.verify.verifier_resource_limit`, which a
`verify-cert --runtime-policy` `surface_value` requirement can match.

### Preserving phase artifacts

`mumei verify <file-or-directory> --keep-phase-artifacts <DIR>` preserves each
atom's verification phases and the SMT-LIB queries issued during them:

```text
<DIR>/<source>-<hash8>/<atom>-<hash8>/phases.json
<DIR>/<source>-<hash8>/<atom>-<hash8>/<NNNN>-<phase-slug>.smt2
```

`<source>` is the atom's source path with every character outside
`[A-Za-z0-9._-]` replaced by `_`; `<atom>` uses the same sanitization (so
`S::m` becomes `S__m`). Each component is suffixed with `-<hash8>`, the first
eight lowercase hexadecimal characters of the SHA-256 hash of the original,
unsanitized value. The hash keeps distinct paths or atom names from colliding
when sanitization is lossy. An empty sanitized component becomes `_`. `NNNN`
is a 1-based query number for that atom, and the phase slug is the lower-case
phase name with non-alphanumeric runs replaced by `-`. Each `.smt2` file
contains comments for the atom, phase, and source origin, followed by the
solver text and its `(check-sat)` or `(check-sat-assuming (...))` command.

`phases.json` has `version: 1`, `atom`, `source_file`, `outcome`, `error`,
`partial`, and an ordered `phases` array. `partial` is `true` when a query
could not be captured; otherwise it is `false`. Each phase entry has `phase`,
`result`, and `queries`; each query has `index`, `file`, `origin`, and solver
`result` (`sat`, `unsat`, or `unknown`). Completed phases are included even
when they have no queries. Results may be `passed`, `failed`, `unknown`,
`unverifiable`, `contradiction`, or `aborted`. For an unchanged cached atom,
the file records `outcome: "cached"` and an empty `phases` array. An
unrecognized phase is retained verbatim and marked `in_phase_contract: false`.

The `cost_report` in `phases.json` covers explicit postconditions in Phase 5.
Its `primary_query_assertions` metric counts the active solver assertions
(`smt_assertion` units) for the first query that checks each conjunct, including
the negated conjunct. This is a count of query input, not solver effort or a
count of checks. Fallback, witness and consistency queries are not counted.
The same encoded query has the same assertion count even when it times out.

`obligations` lists the observed conjuncts, with assumed conjuncts first,
then the remaining conjuncts in check order. An assumed, trivial or unsupported
conjunct has `count: null` and an `unmeasured_reason`, not a zero count.
A standalone literal `true` postcondition is omitted, with or without
parentheses, just like the implicit default when no postcondition is given.
`wall_time_timeout` describes the primary query separately: `timed_out` when
the solver reports a timeout (or cancellation with a timeout configured, as
in the verification diagnostics), `not_timed_out` for a definitive answer,
`unknown` for other inconclusive outcomes, and `not_checked` when no query was
issued. When a query-cache hit answers without running the solver, the count
is still available, but the timeout is `not_observed` with
`wall_time_timeout_reason: "query_cache_reused"`. An empty list can indicate
no explicit checks; when the phase was not reached or the atom was reused
from cache, the report-level
`unmeasured_reason` distinguishes those cases. If verification stops partway
through the phase, only the observations made before it stopped are listed.

Phase capture is diagnostic only: it does not change solver input, the
incremental-cache key, verification verdicts, `report.json`, `--json` output,
or exit codes. If artifact writes fail, one warning is printed to stderr after
verification, including with `--json`:
`warning: --keep-phase-artifacts: <n> artifact write(s) failed (first: <path>: <io error>); phase artifacts are incomplete`.
The failure never changes the verdict, report, JSON output, or exit code.
