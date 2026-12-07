# Post-v0.7.3 evidence baseline and benchmark interpretation

Date: 2026-12-03
Issue: mumei#1656
Roadmap: mumei#1651

This is the canonical interpretation baseline for the current roadmap. Historical analysis documents remain point-in-time evidence and are not rewritten. When older documents report different counts, first check the denominator, verifier/policy version, benchmark arm, and whether the number is raw verifier output or post-gate acceptance.

## Machine-TV baseline

Wave 4 fixed-case machine-TV evidence is:

| Measure | Current interpretation |
|---|---|
| Fixed acceptance over all fixed cases | **58/71 = 81.7%** |
| Fixed acceptance over coverage-reachable cases | **58/61 = 95.1%** |
| Correct machine-boundary refutations | 10 cases are correctly refuted at the machine boundary and are excluded from the coverage-reachable denominator |
| Outside-profile corpus | **4/142 = 2.8%** |
| Full-run verdict variance | zero across three full runs |
| False acceptance | zero observed |

The 95.1% figure is not a claim that 95.1% of the whole benchmark accepts. It is the acceptance rate after removing correct fail-closed machine-boundary refutations. The remaining non-acceptance is dominated by explicit profile boundaries: string contracts, array memory/sum quantifier forms, and solver-hard nonlinear cases.

Post-#1655 array-memory evidence keeps the boundary unchanged: array writes, width-variant input-memory accesses, write-then-read sequences, bounded `sum`/quantified contracts, and array parameter mutation remain outside admission. The documented recommendation is no admission widening now. This is a soundness-preserving coverage boundary, not a defect to hide in the denominator.

## Contract benchmark baseline

The committed contract benchmark distinguishes verification competence from specification-generation competence:

| Arm/evidence | Current interpretation |
|---|---|
| Hand-written reference ports/contracts | **71/71** correct separation of buggy and fixed bodies |
| `mumei + LLM` post-gate false acceptance | **0** |
| `mumei + LLM` fidelity-gate blocking | **21–23 candidate variants per run** blocked because generated ports lose meaning |
| `mumei + LLM contract` false acceptance | **4–5/71** per run |
| `mumei + LLM contract` both-right | **49–51/71** per run |

The correct reading is not "verification fails 4–5 times." The verifier separates bodies when the contract expresses the requirement. The residual false acceptance belongs to the LLM-written-contract arm: weak or wrong contracts can be too weak to catch defects. That is why requirement traceability, specification validation, mutation sensitivity, contract fidelity, and refinement review are roadmap-critical rather than optional reporting features.

## Mutation-control baseline

Mutation control reached **290/290 non-equivalent mutants = 100%** in the benchmark corpus, with 30 additional mutants machine-proven equivalent and therefore outside the scored denominator. This is strong sensitivity evidence for the curated contracts.

Mutation control is not semantic-equivalence proof. It shows that the tested contract/verifier pair notices the pinned semantic mutations. It does not show that the contract is adequate for the business domain, complete for unmutated behaviors, or equivalent to host code.

## Adoption-noise baseline

The real-source migration audit baseline is deliberately less optimistic than the synthetic benchmark:

- migration execution candidates in the first real-source audit were `blocked`;
- generated skeletons often contained weak `requires: true` / `ensures: true` contracts;
- generated skeleton verification success is weak evidence because a vacuous artifact says almost nothing about host behavior;
- finite host observations are not semantic-equivalence proof;
- generated output is provenance, not adoption approval.

The first `_ymd2ord` migration slice exposed two specification-refinement facts that are now pinned:

1. The first draft used epoch ordinal `719162`; the correct Python ordinal base is `719163`.
2. Dropping the valid-month precondition can still verify because the total if-chain gives fallback behavior for invalid months. This is recorded as an accepted fidelity gap, not as evidence about invalid-date host behavior.

## Current end-to-end adoption evidence

The first real migration golden path is complete for `dateutil._CalendarOffset._ymd2ord`:

- reviewed non-vacuous `.mm` contract;
- R1-R11 explicit requirement classification;
- structured caller-assumption/host-enforcement/deliberate-refinement domain decisions;
- generated weak `true/true` artifact retained only as provenance;
- boundary matrix covering epoch, pre-epoch, month rollover, leap/non-leap, century leap rules, and adjacent monotonicity;
- seven mutation controls, including one explicitly accepted fidelity gap;
- digest-pinned evidence pack;
- consumer re-check separating content identity, finite observation, assumed correspondence, unsupported edges, and not-established edges.

The independent consumer pilot additionally re-checks the pinned pack without invoking mumei-demo producer scripts. It uses consumer-owned arithmetic validation, artifact digest recomputation, structural requirement validation, mutation-matrix validation, and optional trusted-binary reruns.

This is real adoption evidence, but still bounded evidence. It does not establish host semantic equivalence or business/domain adequacy.

## Claims explicitly not established

The current baseline does **not** establish:

- whole-domain semantic equivalence between Python host implementations and `.mm` artifacts;
- business/domain adequacy of any specification;
- broad Python type fidelity, including `bool`/`int` subclass behavior, arbitrary-precision integers, strings, exceptions, objects, or structured returns;
- machine-TV admission for array memory writes, caller-memory mutation, bounded `sum`/quantified forms, or byte-granular aliasing;
- semantic completeness of the Evidence Chain across producer, witness, bundle, audit, bench, and consumer artifacts;
- correctness of LLM-generated specifications from LLM self-report alone.

## Operating rule for future measurements

Do not chase acceptance counts. Every future roadmap measurement should state:

1. denominator and exclusions;
2. raw verifier outcome versus post-gate acceptance;
3. whether evidence is independent recomputation, finite observation, producer declaration, assumed correspondence, unsupported, or not established;
4. whether mutation/fidelity evidence is sensitivity evidence only;
5. which human/domain approval edges remain outside mathematical verification.

A regression in false acceptance or fail-closed behavior is a correctness issue. A decrease in an acceptance percentage caused by more precise boundaries can be an improvement in evidence honesty.
