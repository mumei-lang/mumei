# Dual-checker release profile: #2125 measurement

**Verdict: keep the profile opt-in and do not expand it yet.** Only **19/112
representative modules (16.96%)** passed the gate on every scheduled run, and
only **45/479 representative atoms (9.39%)** were comparable. Both are below
the 50% floors. Both positive anchors passed all three trials. The median
representative live-module cost was **5.687 s**, under 30 s, but **46.15×**
verify-only, over the 5× limit. No disagreement was observed; 45 representative
modules had an operational failure rather than an ordinary gate outcome.
This measurement does not change the gate or verification policy.

## Pre-registered cohort and decision rule

The representative cohort is every `.mm` file under `std/` and `examples/`,
recursively, in sorted path order. Modules are not removed for having zero atoms,
unsupported constructs, process failures, or missing reports. The existing
`tests/fixtures/dual_checker_release.mm` and
`tests/fixtures/dual_checker_quantified_release.mm` are separate positive
anchors, excluded from both representative denominators.

We would recommend a **separate review** of expansion or defaulting only if
all of the following criteria are met:

| Criterion | Threshold | Rationale |
|---|---|---|
| Module acceptance and atom comparability | Both at least 50% of the representative cohort | The release gate is all-or-nothing per module; atom coverage alone could hide most modules failing. Requiring both rules out broad but atom-sparse coverage. |
| Agreement and reliable measurement | Zero disagreements and zero unclassified run outcomes | Do not treat an execution or evidence error as a benign exclusion. |
| Positive acceptance | Both anchors pass all three runs | Preserve a real accepting path, including quantified postconditions. |
| Cost | Median of representative live-module total medians at most 30 s, and median of their total/verify-only ratio medians at most 5× | Bound both absolute release-job delay and relative overhead. An empty live cohort cannot pass. |

The numerator for module support is the number of modules accepted in every
scheduled run. The atom numerator is the number of comparable atoms in the
first run with valid process outcomes; repeats do not inflate the denominators.
The first-run atom denominator is the Claim Book atom count, or an explicitly
labelled source-declaration count when no valid report can be produced. The
latter does not infer proof outcomes. The report retains operational failures
and the actual gate's incomparable reasons as separate dimensions.

The runner serially invokes release `verify --proof-cert`, the pinned live
Lean bridge (`--dual-check --no-tactic-search-history`), and
`claims --require-dual-checker` using the produced bridge bytes' digest. It uses
a clean source/Lean workspace for each trial with a private copy of the
once-built `MumeiLean` support-library workspace and a shared
`.lake/packages` dependency tree. The one-time support build is separately
timed (180 s cap) and does not prebuild any measured obligations. No
tactic-search history is used to rank tactics. The bridge may still report
pre-written witnesses, which the gate does not accept as live evidence.
Each subprocess has a 60 s wall timeout. A bridge with no usable original
certificate is explicitly skipped.
The runner measures process elapsed wall time and the end-to-end wall time
including staging, digesting, and reading outputs (excluding workspace cleanup).
Verify-only means the fresh verify subprocess from the same trial. The
anchors and representative modules whose first bridge run reached, or reported
pending generated work for, live Lean checking get three total trials.

## Measured coverage and outcomes

The [reproduction record](../evidence/2026-12-26-dual-checker-release-profile/README.md)
pins the compiler at `c9b4549983a920408721c8a9b85fa151504b4aba` and the Lean
bridge at `dfcc9ff338480ece27aadb6184dab5328ae05e55`. This was a serial Linux
x86-64 run on two logical CPUs with release Mumei 0.7.7, linked Z3 4.14.1,
Lean 4.15.0 and Lake 5.0.0-1165156.

| Cohort | Modules accepted / total | Atoms comparable / total | Agreement | Disagreement | Incomparable | Unclassified atoms |
|---|---:|---:|---:|---:|---:|---:|
| `std/` | 8/59 | 28/356 | 28 | 0 | 328 | 0 |
| `examples/` | 11/53 | 17/123 | 17 | 0 | 65 | 41 |
| Representative total | 19/112 (16.96%) | 45/479 (9.39%) | 45 | 0 | 393 | 41 |
| Positive anchors only | 2/2 | 3/3 | 3 | 0 | 0 | 0 |

First-run module outcomes were 19 accepted, 48 normal gate rejections,
34 bridge exits with status 1, one bridge timeout, and 10 verifier input
errors (exit 4); those 10 also exited 4 in `claims` and produced no report.
The 41 atom declarations in those 10 modules stay in the denominator but
have no checker reason. The bridge was skipped on those same 10 modules.
In total 102/112 representative modules produced a valid gate report,
including reports written after a bridge failure. Such reports preserve
diagnostic reasons and blockers but cannot admit a module. All 268
representative trials are retained (57 accepted, 144 ordinary rejections,
56 bridge exit errors, 10 verifier input errors, and one bridge timeout).
The two anchors passed 6/6 trials, with no blockers.

| First-run incomparable reason | Representative atoms |
|---|---:|
| `unbound_evidence` | 329 |
| `unsupported_atom` | 34 |
| `lean_not_verified` | 22 |
| `no_lean_proof` | 6 |
| `no_solver_decision` | 1 |
| `resource_limit` | 1 |
| Total | 393 |

| First-run module blocker | Representative modules |
|---|---:|
| `unsupported_source` | 55 |
| `atom_set_mismatch` | 55 |
| `evidence_identity_mismatch` | 4 |
| `bridge_input_unavailable` | 1 |
| `empty_scope` | 1 |

Blockers overlap: 59 distinct modules had at least one. A module blocker
makes **every** atom in that module `unbound_evidence`, so the per-atom
reason counts do not diagnose which atoms in those modules could otherwise
be checked. The zero disagreements do not show bidirectional cross-checking:
the bridge's dual-check candidate lane takes Z3 `unsat`, not Z3 `sat`, as
input. A failed Lean proof is not a refutation. The representative cohort
includes intentional negative examples; the separate `std/` slice still
falls well below both coverage floors.

## Elapsed time

Numbers are median [min, max] in milliseconds, excluding skipped stages.
The second row takes the median across the 78 live representative modules'
three-trial medians. The full per-module/per-stage median, min, max, and all
trials are in [measurement.json](../evidence/2026-12-26-dual-checker-release-profile/measurement.json).
The one-time preparation of the Lean support library took 25,478 ms, not
included in the per-module totals.

| Sample | Verify | Bridge | Claims | Total | Total / verify |
|---|---:|---:|---:|---:|---:|
| Representative first trials (112) | 114 [15, 11,402] | 4,927 [921, 60,003] | 16 [8, 117] | 5,013 [78, 60,282] | 34.66× [1.55, 367.57] |
| Representative live-module medians (78; 234 trials) | 114 [31, 10,409] | 5,368 [2,639, 50,630] | 16 [15, 64] | 5,687 [4,698, 51,627] | 46.15× [1.57, 225.36] |
| Standalone anchor (3 trials) | 66 [64, 117] | 6,207 [5,935, 6,498] | 17 [17, 33] | 6,562 [6,102, 6,704] | 95.34× [56.09, 101.58] |
| Quantified anchor (3 trials) | 63 [63, 166] | 12,665 [12,568, 15,784] | 16 [15, 17] | 12,818 [12,738, 16,188] | 202.19× [97.52, 203.46] |

The one bridge timeout was `std/math/pow_nat.mm` (60,003 ms). It wrote
neither a bridge certificate nor a bridge summary, so whether generated
Lean checking began is unobserved. It remains in the first-run denominator
and is not included in the live-module timing cohort. The representative
live-checked modules themselves include both accepted and rejected outcomes.
These wall times describe this host and prepared dependency setup, not a
portable bound.

## Shared trust stages

The stage table describes what an **accepted** report establishes, not a
guarantee for rejected or unavailable evidence. Only the proof checkers
are distinct. There is no independent source-to-obligation reconstruction,
producer authentication, or native-binary attestation.

| Stage | Relationship | Guarantee | Added trust | Recheck |
|---|---|---|---|---|
| `specification` | `shared` | Both paths start from the same contract and body. | Source author and specification adequacy. | Review the source; agreement does not check intent. |
| `normalization` | `shared` | The current source matches the recorded atom content. | Core parser, lowering and content identity. | Re-derive atom content from the current source. |
| `obligation` | `shared_input` | The solver query and translated theorem target the recorded obligation. | Core encoding, exported IR, theorem translation and bridge lemmas. | Compare certificate inputs; no independent reconstruction of the source obligation. |
| `serialization` | `shared_input` | The bridge copy retains the original typed certificate payload. | Certificate writer, both readers, and caller-pinned bridge output. | Check the original integrity, bridge output digest and normalized payload identity. |
| `checker` | `distinct_checkers` | A Z3 discharge is backed by a Lean kernel-checked proof. | Solver, Lean kernel, and audited axioms; translation is not independently validated here. | Run both checkers and audit the Lean theorem's axioms. |
| `acceptance` | `shared` | Every in-scope atom must agree under one opt-in policy. | The trusted producer job and this consumer gate. | Recheck source, identity, typed acceptance path and audit; rerun the producer job for fresh execution. |

## Evidence pins

Run `sha256sum -c SHA256SUMS` from the
[evidence directory](../evidence/2026-12-26-dual-checker-release-profile/).
The JSON is the runner output before any aggregation for this document;
`SHA256SUMS` pins the other directory entries, and this table additionally
pins the manifest itself.

| File | SHA-256 | Bytes |
|---|---|---:|
| `.gitattributes` | `705fd4d6451a31d36b3df7de96f83f30ac976c9b4a6d1e51671d8e2f33e2d0da` | 8 |
| `README.md` | `f44f236e6320398ab763482c30cc1ff165daa09e8a15dce3ed54580f563edd29` | 1804 |
| `measurement.json` | `18aaa8994e23561cb4974430454cb80f00ef789df70b0fb8e08562b7bf99eea2` | 1386554 |
| `SHA256SUMS` | `66dc85ae2c2eee91b6b5e52ee6600f9395c1c2c0909800bbdabd93db5c01d7f9` | 240 |

## Recommended follow-ups

1. Keep `closed-integer-contracts/v1` opt-in. Propose any admission change in
   its own issue and review, with the live positive anchors and negative controls
   preserved.
2. Investigate the largest module blockers separately from Lean proof failures.
   A per-atom advisory profile could be measured separately, but must not make
   partially checked modules appear to pass the existing release gate.
3. Break down Lean's generated theorem and audit costs on the same cohort and
   time bounds. Treat correspondence validation and reverse-direction
   counterexample confirmation as separate assurance work, not benefits shown by
   this measurement.
