# Claim Book

See [Assurance Matrix](ASSURANCE_MATRIX.md) for the shared CLI, MCP, and report
projection of Claim Book evidence and unchecked correspondence.

The Claim Book is a read-only report of which atom contracts are machine-checked, which rest on reviewed assumptions, and whether their evidence remains current after source edits. It reads existing proof certificates and current sources; it does not change verification results.

## CLI

```bash
mumei claims src/main.mm
mumei claims src/main.mm --cert src/main.proof.json --format json
mumei claims src/main.mm --allow-lean-verified --out-dir build/claims
mumei claims src/main.mm --require-grade G1
mumei claims src/main.mm --observations build/test-harvest.json
mumei claims src/main.mm --controls --max-mutants 16
mumei claims src/main.mm --require-discriminating
mumei claims src/main.mm --trust-inventory --out-dir build/claims
mumei claims src/main.mm --require-grade G4 --require-complete
```

The default format is `both`, writing `claimbook.json` and `CLAIMBOOK.md` in the current directory. `--format` accepts `json`, `md`, or `both`; `--out-dir` selects the output directory. The default certificate path is the same path used by `mumei verify --proof-cert`. If that derived path is absent, every current atom is `uncertified`; an explicitly supplied but missing `--cert` path is an input error. The command prints a short grade and freshness summary.

`--observations` accepts the `mumei.test-harvest/v1` file consumed by
[`mumei observe`](CLI.md). Each observation is matched to its exact atom target,
including qualified method names such as `Struct::method`. `consistent` and
`entailed` support a claim; `contradicts_ensures` and `not_entailed` contradict
it; other verdicts are neutral. A claim is `contradicted` if any observation
contradicts it, `supported` if at least one supports it and none contradicts
it, `inconclusive` if it has only neutral observations, and `not_observed` if
there is no matching observation.

A `supported` observation lifts a claim whose current base grade is G0 (own
grade G0, or a non-fresh certificate) to G2 unless a fresh certificate records
an unsatisfiable specification. This uses observations checked against current
source, so certificate absence or drift does not block the lift; fresh G1 and
G4 claims do not change. The lift reason preserves the previous grade, evidence
kind, and reason. With the flag, JSON adds each claim's
`observation` (`status`, `supporting`, `contradicting`, and `neutral`) and
`summary.by_observation`; Markdown adds an Observation column and status-count
table. Without the flag, these fields and Markdown additions are omitted.

`mumei claims` does not write the resolver cache, though manifest dependencies that have not been fetched yet may still be fetched into the dependency store.

## Trust Inventory

`--trust-inventory` adds a per-module counts table to stdout and
`CLAIMBOOK.md` (in Markdown formats). The Markdown report also lists each
boundary and the atoms that transitively depend on it. JSON formats attach
`trust_inventory` to the Claim Book and write the same object separately as
`trust-inventory.json` (`mumei.trust-inventory/v1`).

The inventory covers the input and its resolved imports, using paths relative
to the working directory where possible. It uses the selected certificate for
the input and adjacent `<module>.proof.json` files, when present, for imports.
Imported sidecars must name the corresponding module and be regular files
no larger than 32 MiB. A missing sidecar is allowed; an invalid one is an error.
It counts one entry per declaring atom and distinct boundary: trusted atoms,
assumed clauses, extern/FFI functions, verification skips, and Lean kernel
axioms. Evidence for concrete generic instances is grouped under the source
declaration. The `assume` column is zero: Mumei supports clause-level assumption
modes, not an inline `assume(...)` construct. Source declarations are included
even without a certificate, and current source determines which assumed
clauses are present. Missing certificate evidence is not itself a skip.

Use `mumei verify --proof-cert` to capture reasons for skipped clauses
(`skipped_clause_details`); older certificates without details report
`unverifiable` or an unclassified skip. The inventory also reports
`unverified` atoms whose bodies the verifier skips because both contracts
are trivial and there are no cover clauses. Proof-store, project-cache, and import
reuse are listed separately as `non_trust_skips`, not counted as trust
additions. Inventory is reporting only: it does not change proof results,
grades, or reuse decisions.

### Approval gate

Save a reviewed `trust-inventory.json` as your baseline, and run the gate from
the same working directory used to create it:

```sh
mumei claims src/main.mm --trust-inventory --format json --out-dir reports
mumei claims src/main.mm --trust-baseline audit/trust-baseline.json \
  --trust-approvals audit/trust-approvals.json --out-dir reports
```

`--trust-baseline` implies `--trust-inventory`. The gate rejects additions that
lack an exact matching approval (exit 1). Removed or unchanged boundaries
pass, and changes to dependent atoms, counts, and non-trust reuse do not
trigger the gate. Both input files must be regular files no larger than
32 MiB, addressed without symlinked files or directories. An invalid
supplied file rejects the gate. Omit `--trust-approvals` if you have no
approvals. Keep the reviewed files
separate from the output artifacts; a collision is an input error (exit 4).

Approval files follow [`mumei.trust-approvals/v1`](../schema/trust-approvals.schema.json):

```json
{
  "schema": "mumei.trust-approvals/v1",
  "approvals": [{
    "module": "src/main.mm",
    "kind": "assumed_clause",
    "atom": "read_counter",
    "detail": "requires: counter >= 0",
    "reason": "The device guarantees a nonnegative counter",
    "approver": "Verification maintainer",
    "revisit_trigger": "When the device contract can be verified"
  }]
}
```

Copy `module`, `kind`, `atom`, and `detail` from the inventory entry;
matching is exact except for a leading `./` on the module path.
When the entry has no detail, omit it or use `null`. `reason`, `approver`, and
`revisit_trigger` must contain non-whitespace characters. The gate checks
that the record exists; code review must validate who approved it and why.
The `trust_gate` object in `claimbook.json`, stdout, and `CLAIMBOOK.md` report
additions, whether each was approved, and unchanged/removed counts. They do
not copy approval metadata. Approvals never change claim grades or proof status.

In GitHub Actions, compare against the **base branch's** reviewed baseline
so changing the baseline in the PR cannot authorize an addition. For a
repository with a committed baseline and a step that builds `mumei`:

```yaml
- uses: actions/checkout@v7
  with:
    fetch-depth: 2
# Build mumei and generate reports/main.proof.json before this step.
- name: Gate new trust boundaries
  if: github.event_name == 'pull_request'
  env:
    BASE_SHA: ${{ github.event.pull_request.base.sha }}
  run: |
    set -euo pipefail
    baseline=$(mktemp)
    trap 'rm -f "$baseline"' EXIT
    git show "$BASE_SHA:audit/trust-baseline.json" > "$baseline"
    ./target/release/mumei claims src/main.mm --cert reports/main.proof.json \
      --trust-baseline "$baseline" \
      --trust-approvals audit/trust-approvals.json --out-dir reports
```

The `stdlib-proof-gate` job runs [`check_std_trust.py`](../scripts/check_std_trust.py)
on every `std/` module using its generated certificate. Record approved
additions in [`std_trust_approvals.json`](../scripts/std_trust_approvals.json).
Maintainers can regenerate the reviewed baseline with
`python3 scripts/check_std_trust.py --mumei-bin ./target/release/mumei --snapshot`
after generating the per-module certificates under `std/certs/`.

## Negative controls

`--controls` adds per-claim negative-control results using the same mutation
engine as [`mumei controls`](CONTROLS.md). `--max-mutants N` sets the
per-atom limit (default 32) and is valid only with `--controls`. The
`--require-discriminating` gate enables controls automatically and exits 1 if
any claim is `weak` or `inconclusive`. `discriminating`, `no_mutants`, and
`not_checked` pass this gate; trusted atoms remain subject to the grade gate.

Controls are orthogonal to Seal Grade: enabling them does not change grades,
effective grades, freshness, or observation results. JSON adds optional
`discrimination` fields on claims and `summary.by_discrimination`; Markdown
adds a Controls column and status-count summary. Both optional outputs are
omitted when `--controls` is not requested, preserving the existing report
bytes. Controls analysis remains read-only and writes no cache.

A `weak` result identifies a surviving mutant, not necessarily a real
specification weakness. The generator skips a small set of obvious equivalent
mutations, but other semantically equivalent mutants may survive and need
human judgment; see [Contract controls](CONTROLS.md).

## Dual-checker release gate

`mumei claims source.mm --require-dual-checker LEAN_CERT SHA256` opts into
`closed-integer-contracts/v1`. In a trusted release job, run
`mumei verify --proof-cert source.mm` in a clean working directory, then run the
Lean bridge with `--cert source.proof.json --dual-check --lean-cert-out LEAN_CERT`.
Pass the SHA-256 of that bridge output through the trusted job, not through an
untrusted artifact manifest. Keep the original certificate for `claims` (the
default certificate path, or pass it explicitly with `--cert`).

The original must use the current certificate format and verifier policy, be
intact, and record a fresh Z3 discharge and a successful specification
validation without skipped clauses for every atom. The bridge must preserve
the original typed payload except for the derived certificate hash and Lean
producer metadata (dual-check results, the harness contract, and additions to
the translation diagnostics and available bridge lemmas). The profile is
limited to standalone integer atoms without imports, calls, external effects,
assumed clauses, or fixed-width overflow checking. Bounded `forall` and
`exists` postconditions can pass when both checkers prove the contract.
Precondition quantifiers extracted by the parser are incomparable: the
specification check covers only the remaining precondition text. The gate
requires at least one atom and a live, current, axiom-audited Lean proof
alongside each Z3 discharge. It checks the evidence but does not execute either checker or
authenticate the producer; the job must run and trust both tools.

The report distinguishes agreement, comparable atoms, and incomparable atoms.
The stage table states what a successful run establishes; those guarantees
do not apply to a rejected report.
Unknown, resource limit, timeout, stale or missing evidence, and a failed
proof attempt without a refutation do not count as agreement. A disagreement,
any incomparable atom, or any input blocker rejects the release (exit 1 when
the report is produced). The stage table distinguishes separate checkers from
their shared specification, exported obligations, and acceptance policy; it
does not claim independence end to end or attest to native binaries. A
freshness-only external check claim is not admissible in this gate. The gate
does not change Seal Grades, verifier verdicts, or the default gate. See
[Artifact identity](ARTIFACT_IDENTITY.md) for the separate check that compares
loaded and regenerated evidence.

## Seal Grade

| Grade | Label | Meaning |
|---|---|---|
| G5 | dual-sealed | Z3 returned `unsat` and a current Lean dual-check passed its axiom audit; requires `--allow-lean-verified`. Evidence: `z3+lean`. |
| G4 | machine-sealed | Closed by a machine checker. |
| G3 | range-sealed | Reserved until a bounded-proof evidence source exists. |
| G2 | observed | No machine proof; current test observations agree with the contract (`--observations`). |
| G1 | vouched | Rests on a reviewed assumption (`trusted`). |
| G0 | open | No current evidence. |

Z3-discharged obligations are G4 unless an explicitly enabled, current Lean dual-check also passes its axiom audit, which yields G5. Lean-only evidence remains G4. A `trusted` source declaration is G1, and a `trusted` certificate entry is also G1. Other evidence is G0. An unsatisfiable specification is G0. Trust is read from the source declaration because certificates for trusted atoms record the solver result of the contract-only check.

## Freshness

- `fresh`: the source still matches its certificate; proof failures remain fresh evidence about the current source.
- `drifted`: the atom content or a recorded dependency contract changed, Lean translator metadata is stale, or a comparable certificate integrity mismatch was found.
- `uncertified`: the source atom has no certificate entry.

An integrity mismatch marks every claim as drifted. An integrity mismatch from a different generator version is shown as `incomparable_version` without changing grades on that basis. Certificate atoms absent from the source are listed in `orphaned_entries`.

When a dependency contract changed, the claim is `drifted`, its reason is
`a dependency's contract changed since the certificate was produced`, and its
own grade is capped at G0. Certificates without dependency hashes retain the
current freshness grade because the dependency check is unavailable.

## Effective grade and limiting premises

The base grade is the own grade for fresh evidence and G0 otherwise, except that observation-backed G2 remains G2 even when the certificate is absent or drifted. If source or certificate assumed clauses are present, the base grade is capped at G1, including for G2. The effective grade is the minimum of that base grade and the effective grades of dependencies present in the Claim Book. Grades are lowered by monotone fixpoint iteration, so mutually recursive dependencies settle at their minimum grade.

- A dependency resolves to an exact claim name first; otherwise a bare method name resolves only when exactly one claim ends in `::<name>`; these suffix matches propagate grade but mark completeness false because the match may be an imported free function, and their limiting premise identifies the method-name match.
- `assumed_clauses` is the sorted, deduplicated union of certificate values and source clauses declared with `assume` mode, rendered as `requires: ...` or `ensures: ...`.
- `unresolved_dependencies` lists only direct missing dependencies, and `effective_grade_complete` is false when any transitively reachable resolved dependency has unresolved dependencies; it is also false when a method-name match is reachable.

Dependencies not present in the claim set do not lower the grade. `limiting_premises` lists the freshness state, assumed clauses, and direct dependencies that lower the effective grade below the own grade. Each entry includes its kind, name, and grade; method-name dependency entries keep the qualified claim in `name` and record the bare name in `matched_from`. The list is empty when the effective grade equals the own grade. Markdown presents examples as `dependency b (G1); assumed_clause x > 0 (G1)`, or `dependency \`Point::get\` (matched from \`get\` by method name) (G1)`, with `-` when there are no limiting premises.

## Trusted base

The `trusted_base` section lists the solver and generator versions, translator versions, bridge lemma hashes, kernel axioms, trusted atoms, and assumed clauses represented by the report. Certificate-backed values come only from entries matching current source claims; source declarations contribute trusted atoms and assume-mode clauses. Assumed clauses retain the `requires:` or `ensures:` kind, so identical expressions of different kinds remain distinct. Lists are sorted and unique. Without a certificate, versions are null and the trusted atoms and assumed clauses are read from the source declarations.

## Gates and exit codes

`--require-grade G0` through `--require-grade G5` requires every claim to meet the requested effective grade. The report files are written before the gates are evaluated. A failing claim is printed to standard error with its limiting premises. The grade gate checks grade only.

`--require-complete` additionally requires at least one claim and every claim's
`effective_grade_complete` to be true. Coverage refers to dependencies recorded
in the Claim Book, not an additional analysis of all calls. It rejects direct or
transitive unresolved dependencies and method-name matches, even when the
effective grade meets the requested minimum. Diagnostics list incomplete claims
and their unresolved or incomplete dependencies; non-exact method-name resolution
is identified separately.
Complete dependency coverage does not establish proof, remove assumptions, or
verify external services. Combine this flag with a grade requirement when both
are needed. Unresolved built-ins or imported claims are not exempted by name.
Coverage remains scoped to each source's Claim Book; separate source reports
are not merged into a project-wide dependency closure.

The flag is opt-in and does not change report bytes, grade calculation, or
existing exit behavior when omitted. An empty Claim Book still succeeds without
this flag when the other requested gates pass.

`--require-discriminating`, `--require-complete`, and `--require-grade` can be
combined; reports are written before any gate is evaluated, and any requested
gate failure produces exit 1.

| Exit code | Meaning |
|---|---|
| 0 | Reports written; every requested gate passes, or no gate was requested. |
| 1 | A claim is below `--require-grade`, has weak/inconclusive controls when required, or fails required dependency coverage (including an empty Claim Book). |
| 2 | Command-line arguments are invalid, including an unsupported grade. |
| 4 | Input or certificate could not be loaded. |
| 5 | An output artifact could not be written. |

## Running the gate in CI

Call the reusable workflow from a repository workflow:

```yaml
name: Mumei gate

on: pull_request

jobs:
  gate:
    uses: mumei-lang/mumei/.github/workflows/mumei-gate.yml@develop
    with:
      working-directory: .
      sources: |
        src/main.mm
      require-grade: G4
      charter: true
```

Inputs:

| Input | Type | Default | Meaning |
|---|---|---|---|
| `mumei-version` | string | `""` | Empty downloads the latest release; otherwise downloads that release, accepting a version with or without a leading `v`. |
| `working-directory` | string | `"."` | Project directory containing the sources and optional `mumei.toml`. |
| `sources` | string | required | Whitespace-separated `.mm` paths relative to `working-directory`. |
| `require-grade` | string | `""` | Empty reports grades without gating; otherwise requires `G0` through `G5`. G5 also requires `allow-lean-verified: true` and matching upgraded `certificates`; stale supplied certificates are G0. |
| `allow-lean-verified` | boolean | `false` | Accept current Lean evidence for imports and Claim Book grades; required for G5. |
| `certificates` | string | `""` | Optional whitespace-separated proof certificates, one per source in the same order, relative to `working-directory`; Claim Book and Charter use these instead of the fresh certificate. |
| `require-discriminating` | boolean | `false` | Require the Claim Book negative-control gate to pass. |
| `require-complete` | boolean | `false` | Require a non-empty Claim Book with complete dependency coverage for each source. |
| `observations` | string | `""` | Test-harvest path relative to `working-directory`, passed to `mumei claims --observations`. |
| `charter` | boolean | `false` | Run `mumei charter check` using the `[charter]` configuration in `mumei.toml`. |
| `artifact-name` | string | `mumei-gate-reports` | Uploaded artifact name. |
| `runs-on` | string | `ubuntu-24.04` | Runner image; the GNU release binary needs glibc 2.39. |

Each run appends per-source command exit codes, Charter status, and the
`CLAIMBOOK.md` report to the GitHub Actions job summary. The
`mumei-gate-reports` artifact (or the configured artifact name) contains each
source's proof certificate and generated reports.

Set `require-complete: true` to enable the coverage gate. The Mumei binary must
include the `--require-complete` option; releases through v0.6.23 do not support
it. An older pinned binary fails explicitly rather than skipping the gate. The
workflow still runs the remaining enabled commands and uploads reports on a
gate failure. Leave the input false to preserve commands used by older releases.

`observations`, `allow-lean-verified`, and supplied `certificates` require a
Mumei release newer than v0.6.23.

G5 requires `allow-lean-verified: true` and `certificates` pointing at proof
certificates upgraded by mumei-lean's `bridge.py --dual-check` and present in
the checked-out repository. Fresh verification still runs for each source;
Claim Book and Charter use the supplied certificate instead. Claims checks
freshness against the current source, so a stale supplied certificate grades
G0, or G2 when `observations` support the claim. The gate rejects it only when
that grade is below `require-grade`, or, with `charter: true`, below G4, which
Charter requires when `require-grade` is empty. For example:

```yaml
with:
  allow-lean-verified: true
  certificates: src/main.proof.json
  require-grade: G5
```

## Native chain coverage

`mumei claims source.mm --chain-coverage coverage.json <trusted-sha256>`
adds a reference to an existing [native chain coverage matrix](VERIFICATION_NATIVE.md#per-atom-chain-coverage)
in the JSON and Markdown reports. The file digest and source binding must
match, including every explicitly imported source in a multifile bundle.
The reference does not affect claim grades, evidence acceptance or
the trusted base, and the Claim Book does not run any of the native checks.
It does project the matrix's transformation cells into the additive upper
summary described below; this projection is reporting only.

## External check claim

```sh
mumei claims source.mm --external-check-claim \
  claim.json replay.json toolchain.json options.json profile.json
```

The [external check claim schema](../schema/external-check-claim.schema.json)
currently recognizes `translator_acceptance`. The four inputs are the replay
artifact and the current toolchain, effective options, and checking profile.
Supply these independently of the recorded claim, from the configuration you
intend to use now. A file representing more than one component must bind the
contents of every component; file names and paths alone do not bind them.
The producer and consumer hash the same exact bytes in each dimension.

Claim Book JSON reports `external_check.status = "freshness_only"` when
all four digests match. The producer must rerun the check before recording
a new outcome and report digest. Claim Book checks only the four digests;
it does not authenticate the producer, read the historical report, or verify
that the producer reran the check. The outcome remains a historical claim,
not a verdict.

A mismatch yields `external_check.status = "stale"`; `changed_dimensions`
lists the mismatched keys by dimension, and the recorded outcome is excluded
without failing the command. Translator or bridge inventory drift is one
example of a toolchain mismatch when the toolchain file binds those versions.
A match is not a replacement for the external checker's translator gate.
Invalid or missing inputs produce an input error rather than a projection;
consumers must check the command succeeded before using an output file.
These statuses describe the claim, not the freshness or integrity of a proof
certificate; neither affects Seal Grades, acceptance paths, or grade gates.
Without the option, the field is omitted and the existing output is unchanged.

## Assurance upper summary

`summary.upper` is a schema-versioned upper projection
(`mumei.claimbook-upper-summary/v2`) intended as a first human and machine
orientation layer. It is additive: it does not change claim grades, evidence
acceptance, solver verdicts, gates, or exit codes. Version v2 names the general
property table `assurance_properties`; the v1 key
`termination_progress_resource` did not cover vacuity and panic/abort rows and
is superseded rather than interpreted as current evidence.

The upper summary classifies each source-contract target into the assurance
vocabulary `checked`, `assumed`, `unchecked`, `unsupported`, or
`inconsistent`, and records the target objects in each state. The projection is
conservative:

- fresh, complete G3+ evidence whose dependency contracts are freshly
  established (or absent) is `checked`;
- fresh, complete G1 evidence is `assumed`;
- stale, incomplete, failed, uncertified, dependency-unchecked, or
  observation-only claims are `unchecked` (observations are not deductive
  correctness proof);
- a fresh claim whose certificate records an unsatisfiable specification, or a
  claim contradicted by attached runtime observation evidence, is
  `inconsistent`;
- an atom declaring a semantics mode outside the verifier's supported model is
  `unsupported`; incapacity is never treated as an unchecked solver result or
  as evidence either way.

The layer table separates source contracts from HIR, LLVM IR, object code,
executable code, and runtime observation. A linked native chain coverage matrix
projects only its transformation cells into that table. `hir_mir` feeds `hir`,
`llvm_tv` feeds `llvm_ir`, and `machine_lift`, `independent_semantics`, and
`native_acceptance` feed `object`. The matrix's pinned `source` cell is not a
transformation edge and is never projected as one; because the current matrix
has no executable-target transformation edge, `executable` remains unsupported
unless a future edge provides scoped evidence. Without linked transformation
evidence the transformation layers are `unsupported` by this artifact.

Each non-empty transformation layer carries row-scoped `transformation_cells`
entries keyed by matrix row and cell. In the current chain-coverage producer
that row key is the certificate atom name, so the row/cell pair preserves the
atom-to-pinned-evidence-entry correspondence without rebinding it. Their
status applies only to that row/cell and its recorded bounded profile or input
domain; it is never a matrix-wide, all-machine-code, backend-wide, or
semantic-equivalence claim. Cells carrying
`unchecked`, unsupported/outside-profile, or not-applicable evidence remain
fail-closed and are never promoted. A verified chain-coverage cell is projected
as `checked` only when it also carries pinned evidence, a bounded profile, and
an input domain; missing scope or evidence makes the projection inconsistent
input rather than a positive claim. Projection input that cannot be represented
as a valid edge is disclosed as a fail-closed projection error rather than
dropped or upgraded. Valid edge entries preserve the transformation-edge
schema version, edge identifier, relation kind, endpoints, bounded
profile/domain, evidence reference, excluded behavior, optional failure
mapping (in JSON), assumptions, backend
toolchain identity, and consumer-recheck state/procedure/reason. When a chain
cell has an existing consumer-side CLI replay, the entry also carries the
schema-versioned `consumer_recheck.linkage` object
(`mumei.chain-cell-recheck-linkage/v1`) with the matrix row key, cell, pinned
evidence reference, native-bundle build ID, matrix source-closure digest plus
any multifile source-input member digests (together the matrix's closure
binding, rechecked against the current merged closure for multifile inputs),
procedure kind, command template and canonical comparison rule. Projection
errors disclose only the fail-closed row/cell outcome rather than treating
malformed input as evidence. The digest pins identify bytes only; matrix and
pinned-evidence producer authenticity remain explicit unverified assumptions
rather than correctness evidence. Recheck availability means only that the
indexed existing CLI procedure can be rerun or inspected for that row/entry.
It does not mean the rerun succeeded, and it never replaces acceptance,
erases the bounded profile/excluded behavior/toolchain assumptions, proves
producer authenticity, or makes a matrix-wide, backend-wide,
all-machine-code or semantic-equivalence claim. Cells without such an existing
procedure remain `unavailable` with explicit reasons.
The upper-summary version remains v2 because `transformation_cells` is an
additive optional field and no existing v2 field is renamed or removed. The
summary does not replace the pinned matrix, evidence reports, certificate, or
other detailed evidence needed for an acceptance decision.
Mixed rows use the same fail-closed rollup as the assurance properties: a
checked cell plus an unchecked or unsupported cell does not make the whole
layer checked. Runtime observations can make observational contradictions
visible as `inconsistent`, but supporting observations remain `unchecked`
because finite observation is not proof.

The property table projects per-atom assurance classifications from the
certificate into termination, progress, resource-failure, vacuity, and
panic-abort orientations. The projection uses a classification only when the
certificate integrity matches, the atom and its dependency evidence are fresh
for the current source, the schema and honesty boundary are exactly a supported
v1 or v2 pair, and the classification identity matches the certificate atom
name/content/proof hashes. v1 remains a backward-compatible input for the
non-positive evidence it defined; because v1 never defined positive structural
termination, even its reserved `termination=proven` spelling is projected only
as `unknown`. Only v2 can project `termination=proven`. The canonical contract
hash is recomputed from the current source atom and module environment rather
than trusted as producer metadata. Positive termination evidence must use the
exact versioned basis `mumei.structural-termination/loop-free-static-dag/v1`
and is independently re-analyzed against the current source atom, module
environment, and transitive static call closure; a producer claim whose closure
no longer satisfies that profile is unusable rather than projected.
Structural termination is independent of the partial-correctness verdict:
within those freshness and identity gates, once its embedded basis matches
exactly and the current closure reanalysis succeeds, it may project even when
partial correctness failed or remains unknown, without upgrading either one.
Its meaning and outer boundary are defined by
[Assurance Classification](ASSURANCE_CLASSIFICATION.md); in particular it is
not a time/resource bound, panic/abort claim, OS/runtime/loader behavior claim,
type/encoding/compile-time well-formedness proof, or semantic-equivalence
claim. Other proof-dependent positive evidence (a ruled-out resource/panic row
or an existing success witness) is projected only when the consumer-side
certificate check accepts the atom as proven. A success witness of `exists` is
also rejected unless the same classification reports proven partial correctness
and at least one reached cover.

A missing classification is `unsupported`; stale, malformed,
identity-mismatched, or unrecognized-vocabulary evidence is fail-closed and
never becomes `checked` (unsupported schema versions remain `unsupported`,
while other unusable current evidence is `unchecked`).
Unrecognized detailed statuses are aggregated only as `unrecognized_vocabulary`;
the summary does not echo arbitrary producer-supplied status strings.

The detailed-to-upper mapping is:

| Property | `checked` | `inconsistent` | `unchecked` | `unsupported` |
|---|---|---|---|---|
| termination | `proven` | — | `unknown`, `not_claimed`, or unrecognized | absent |
| progress | `exists` | `impossible` or an unreachable cover | `unknown`, `not_checked`, or unrecognized | absent |
| resource failure | `ruled_out` | — | `may_satisfy_contract` or unrecognized | `outside_model` or absent |
| vacuity | `not_vacuous` | `vacuous` | `unknown`, `not_checked`, or unrecognized | absent |
| panic/abort | `ruled_out` | — | `allowed` or unrecognized | `outside_model` or absent |

For these property rows, `inconsistent` means machine-checkable negative
evidence against the expected property (for example a contradictory
specification, an unreachable declared cover, or a vacuous specification), not
that two evidence artifacts corruptly disagree.

The artifact-wide rollup is fail-closed and the per-state target lists are in
each row's non-empty `states` object: negative evidence makes the row
`inconsistent`; inconclusive or stale evidence makes it `unchecked`; a mixture
of positive and unsupported targets is `unchecked` rather than silently
complete; when no target is inconsistent or unchecked, `unsupported` means
there is no checked/assumed target to balance the unsupported ones; otherwise
`assumed` or `checked` reflects the weakest represented evidence. A
solver-model cover witness is finite evidence, not runtime execution,
termination, or total correctness. Mutation non-vacuity is scoped to the
checked mutation operators and is not universal non-vacuity proof. `outside_model` means the current verification model does not represent
that runtime behavior.

The upper summary also reports trust-boundary count and provenance,
freshness/staleness, dependency freshness, toolchain identity, and the
consumer-side recheck entrypoint (`mumei verify-cert <certificate> <input>
--strict`). Dependency freshness is separate from source freshness:
`dependency_unchecked` certificates do not establish that current dependency
contracts match the checked evidence. Freshness remains evidence-currency
metadata: a stale result is not treated as current correctness evidence, and
freshness itself is not a correctness proof.

**The upper summary does not replace detailed evidence.** Consumers must use
`claims`, certificates, trust inventory, native coverage matrices, and other
linked evidence for acceptance decisions. In particular, a target counted as
`checked` is checked only for the source-contract claim represented by the
Claim Book, and a transformation cell counted as `checked` is checked only for
that matrix row/cell within its recorded bounded profile; the summary never
claims that all HIR, LLVM IR, machine code, executable behavior, termination,
progress, or runtime behavior has been verified.

## JSON

The deterministic JSON schema is `mumei.claimbook/v1`. A compact example (repetitive empty upper-summary state objects omitted):

```json
{
  "schema": "mumei.claimbook/v1",
  "input": "src/main.mm",
  "certificate": "src/main.proof.json",
  "certificate_integrity": "match",
  "generator": {
    "mumei_version": "0.6.22",
    "z3_version": "4.14.1"
  },
  "trusted_base": {
    "solver_version": "4.14.1",
    "mumei_version": "0.6.22",
    "translator_versions": [],
    "bridge_lemma_hashes": [],
    "kernel_axioms": [],
    "trusted_atoms": [],
    "assumed_clauses": []
  },
  "summary": {
    "by_effective_grade": {"G0": 0, "G1": 0, "G2": 0, "G3": 0, "G4": 1, "G5": 0},
    "by_freshness": {"fresh": 1, "drifted": 0, "uncertified": 0},
    "total": 1,
    "upper": {
      "schema": "mumei.claimbook-upper-summary/v2",
      "boundary": "human-oriented upper projection of existing Claim Book evidence only; it does not replace detailed evidence, establish transformation correctness, termination, progress, runtime correctness, or semantic equivalence",
      "headline": "source-contract targets: 1 checked, 0 assumed, 0 unchecked, 0 unsupported, 0 inconsistent; non-source layers and assurance properties are projected separately and do not upgrade these source-contract counts",
      "source_contract_claims": {
        "checked": {"count": 1, "targets": ["increment"]},
        "assumed": {"count": 0, "targets": []},
        "unchecked": {"count": 0, "targets": []},
        "unsupported": {"count": 0, "targets": []},
        "inconsistent": {"count": 0, "targets": []}
      },
      "layers": {
        "source": {"status": "checked", "detail": "source-contract claim states: checked=1, assumed=0, unchecked=0, unsupported=0, inconsistent=0"},
        "hir": {"status": "unsupported", "detail": "no transformation-edge evidence is linked into this Claim Book artifact"},
        "llvm_ir": {"status": "unsupported", "detail": "no transformation-edge evidence is linked into this Claim Book artifact"},
        "object": {"status": "unsupported", "detail": "no transformation-edge evidence is linked into this Claim Book artifact"},
        "executable": {"status": "unsupported", "detail": "no transformation-edge evidence is linked into this Claim Book artifact"},
        "runtime_observation": {"status": "unsupported", "detail": "no runtime observation evidence is attached to this Claim Book artifact"}
      },
      "assurance_properties": {
        "termination": {"status": "unchecked", "detail": "inputs: not_claimed=1; ..."},
        "progress": {"status": "unchecked", "detail": "inputs: not_checked=1; ..."},
        "resource_failure": {"status": "unsupported", "detail": "inputs: outside_model=1; ..."},
        "vacuity": {"status": "unchecked", "detail": "inputs: not_checked=1; ..."},
        "panic_abort": {"status": "unsupported", "detail": "inputs: outside_model=1; ..."}
      },
      "trust_boundaries": {"count": 0, "source": "trusted_base_projection", "detail": "projected from trusted atoms, assumed clauses, and kernel axioms"},
      "freshness": {
        "status": "fresh",
        "detail": "freshness is evidence currency, not correctness; fresh=1, drifted=0, uncertified=0",
        "by_freshness": {"fresh": 1, "drifted": 0, "uncertified": 0}
      },
      "dependency_freshness": {
        "status": "not_applicable",
        "detail": "dependency freshness is separate from source freshness",
        "states": {
          "fresh": {"count": 0, "targets": []},
          "stale": {"count": 0, "targets": []},
          "unchecked": {"count": 0, "targets": []},
          "unavailable": {"count": 0, "targets": []},
          "not_applicable": {"count": 1, "targets": ["increment"]}
        }
      },
      "toolchain": {"mumei_version": "0.6.22", "z3_version": "4.14.1", "translator_versions": [], "bridge_lemma_hashes": []},
      "consumer_recheck": {
        "status": "available",
        "entrypoint": "mumei verify-cert <certificate> <input> --strict",
        "input": "src/main.mm",
        "certificate": "src/main.proof.json",
        "detail": "consumer recheck remains required for acceptance; this summary is an index into detailed evidence, not an independent checker verdict"
      }
    }
  },
  "claims": [{
    "atom": "increment",
    "grade": "G4",
    "grade_label": "machine-sealed",
    "effective_grade": "G4",
    "effective_grade_label": "machine-sealed",
    "effective_grade_complete": true,
    "evidence_kind": "z3",
    "freshness": "fresh",
    "reason": "Z3 discharged the obligation",
    "requires": "true",
    "ensures": "result == x + 1",
    "assumed_clauses": [],
    "dependencies": [],
    "unresolved_dependencies": [],
    "limiting_premises": [],
    "content_hash": "...",
    "proof_hash": "..."
  }],
  "orphaned_entries": []
}
```
