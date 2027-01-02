# Repository-level intent and evidence binding

**Status: design only; implementation deferred.** This record answers
[issue #3232](https://github.com/mumei-lang/mumei/issues/3232) under the roadmap's
[Strategic position and adoption priorities (2026-12-26)](../CROSS_PROJECT_ROADMAP.md#strategic-position-and-adoption-priorities-2026-12-26).
It adds no code, registered schema, or CLI/MCP flag and changes no verification
verdict, Proof Certificate, Claim Book, Seal Grade, Trust Inventory or routing.
The function-level field-effectiveness gate takes precedence.

## 1. Problem and scope

A contract can verify a transition guard or a local call without saying which
component owns that guard, which other components may call it, or whether all
state-changing entry points obey the same rule. These are separate claims about
a repository snapshot, not consequences of any one atom proof.

Bind each such claim to a reviewed intent, a precisely resolved subject and
evidence for that subject. Keep the claim inspectable even when the evidence is
absent. A paragraph cannot serve as an acceptance check, and a second,
hand-maintained model of the implementation cannot serve as evidence for it.

## 2. Canonical claims and prose

A canonical repository claim needs an owner, a resolvable subject, an explicit
predicate with a way to tell when it is violated, and a declared scope and
evidence boundary. A claim may be canonical and still be `unchecked`. If it
cannot be stated precisely without inventing a second source of truth, keep it
in prose until that changes.

| Statement | Where it belongs |
| --- | --- |
| These modules and symbols belong to this component; only these entry points cross its boundary. | Canonical claim over a declared build scope and resolved ownership rules. |
| No direct resolved import, call or link edge of a named kind may cross this boundary in this direction. | Canonical claim over a declared graph. Transitive reachability is a different predicate. |
| All listed state-changing entry points must enforce the named transition rule. | Canonical binding to effect and contract declarations, with enumeration and implementation correspondence checked separately. |
| Why components are separated, why a policy exists, migration advice, or an unscoped aspiration such as “keep dependencies clean.” | Prose. It can supply intent provenance but is not evidence that the rule is enforced. |

## 3. Vocabulary

| Concept | Meaning |
| --- | --- |
| `RepositoryIntentClaim` | A stable review identity for one predicate, with an owner, scope, subject, intent provenance and references to evidence. A revision of the predicate has a new content identity. |
| `ComponentBoundary` | Ownership selectors over repository-relative paths, resolved modules and symbols, and the entry points expressly exposed to other components for a named build scope. |
| `ForbiddenDependency` | A directed constraint between components for a named edge kind and a declared direct or transitive check. |
| `StateTransitionRule` | A repository claim about which entry points are subject to a named canonical effect rule. States, transitions and atom contracts remain in `.mm`. |
| `SubjectBinding` | The resolved files and symbols, content pins and build/profile scope to which the predicate applies. |
| `IntentProvenance` | The origin and revision of the natural-language requirement, the reviewed mapping to a predicate, reviewer decision and unresolved interpretation gaps. Record intent alignment separately as `intent_fidelity`, not as a proof result or a new harness contract. |
| `EvidenceBinding` | A reference from a particular claim revision and subject to a particular artifact, check or row, with the method, scope, assumptions, exclusions and recheck procedure. |

Reuse the meanings in [Assurance Matrix v1](../ASSURANCE_MATRIX.md)
(`mumei.assurance-matrix/v1`): `deductively_established`, `bounded`,
`heuristic`, `observational`, `assumed`, `identity_only`,
`inconsistent`, `unknown`, `unsupported`, `stale`, and `unchecked`.
This does not add repository rows to v1. Reference applicable rows without
relabeling them. For correspondence, reuse the
[Refinement Claim Graph v1](../REFINEMENT_CLAIM_GRAPH.md)
(`mumei.refinement-claim-graph/v1`) vocabulary: `RelationKind`, `EdgeStatus`
and `EvidenceReference`. A graph edge marked `checked` describes that edge
and its scope, not a proof grade or acceptance decision. Neither vocabulary is
an aggregate score; evidence for one claim never promotes another.

## 4. Bindings

- **Component boundaries.** Declare ownership and exported entry-point policy.
  Resolve path selectors against the declared build inputs and anchor modules
  and symbols to their defining files and qualified names, with signatures
  where needed to disambiguate. Compare the resolved ownership and exposed
  edges with the policy. Overlapping ownership is a policy conflict unless
  the declaration resolves it; an empty or unresolved selection is not a
  passing boundary check. Report excluded targets and unresolved subjects.
- **Forbidden dependencies.** Derive the graph from the selected source and
  build metadata. Resolve aliases and re-exports to definitions and retain
  edge kind, direction and origin. Check imports, calls and link edges only
  with a resolver for that kind. For an absence claim, coverage of the named
  graph is a prerequisite, not something inferred from finding zero edges.
  A counterexample identifies the offending edge or path; an incomplete graph
  leaves absence `unchecked` within the intended scope.
- **State transitions.** Reference the declaring `.mm` effect and its
  `states`, `initial` and `transition`, and bind each selected entry point
  to its atom and explicit `effect_pre` / `effect_post`. Distinguish declared
  operation transitions from whole-atom pre/post steps. Use the verifier's
  effect-conformance evidence for the actual `.mm` bodies and
  [`cross_spec.json`](../REPORT_SCHEMA.md#cross_specjson-schema) for specific
  results such as `contract_consistency` for a named caller/callee pair.
  Inferred `global_invariants` are not declared or proven invariants, and
  the report's atom dependency graph is not the repository build graph.
  A clean report alone proves neither body conformance nor entry-point
  coverage. Record which checks ran and their limits; a session-analysis
  skip, skipped body-conformance check, ambiguous transition or missing
  pre/post must not pass this binding. Follow the
  [state-machine projection policy](2026-12-25-state-machine-protocol-projection-policy.md)
  when distinguishing conformance from session analysis. If the entry point
  is host code, bind its correspondence as a separate edge, not as a consequence
  of the `.mm` proof.
- **Intent and tests.** Pin the requirement, decision or other intent source
  independent of the behavior under investigation. A person reviews the
  mapping to predicate, scope and exclusions; record missing or disputed
  intent and the remaining review work. Link tests and expected outcomes to
  that revision. Where available, check known-good and known-bad cases under
  the same scope and record the paired outcomes, including overstrictness and
  inconclusive results. A predicate extracted from current code alone shows
  consistency, not intent fidelity. A passing test, useful negative control,
  or approved intent record does not establish equivalence to the host code.

This example uses fictional paths and placeholder values. It shows references
and gaps, not a registered schema, proposed wire format or producer verdict.

```json
{
  "claim": "ledger-entry-guard",
  "intent_fidelity": {
    "origin": "requirements/ledger.md#entry-guard",
    "digest": "<requirement digest>",
    "review": "<review of this predicate revision>"
  },
  "predicate": "The listed entry point enforces the referenced effect rule",
  "subject": {
    "profile": "<declared build and semantic scope>",
    "host": {
      "path": "ledger/entry.go",
      "symbol": "ledger.Submit",
      "digest": "<host source digest>"
    },
    "contract": {
      "path": "spec/ledger.mm",
      "atom": "submit",
      "effect": "Ledger",
      "digest": "<.mm source digest>"
    }
  },
  "evidence": {
    "source_contract": "<pinned Proof Certificate entry and Claim Book row>",
    "cross_spec": "<pinned cross_spec.json check>",
    "negative_controls": "<pinned allowed and rejected transition cases>",
    "host_to_contract": {"status": "unchecked", "reason": "no correspondence evidence"}
  }
}
```

## 5. Evidence classes and trusted base

| Class | Example | Limit |
| --- | --- | --- |
| Statically checkable | Unique component ownership, allowed exported entry points, absence of a forbidden resolved import. | Only the enumerated source/graph, edge kinds and build scope; not a source-contract proof. |
| Deductively checkable | A `.mm` atom contract for the transition guard discharged under its declared semantic profile. | The named obligation and body only; cannot cover entry points not modeled by it. |
| Test-bound / heuristic | Paired good/bad transition cases or a forbidden-edge mutation. | Only the observed discrimination for those cases or mutations. |
| Observational | A recorded execution shows an entry point reject a request. | Only the reported inputs and run conditions. |
| Assumed | An explicitly trusted declaration about a boundary that cannot be derived or checked. | A named premise with an owner, not a passing check. |
| Unchecked | Host code identified with a projection but no evidence comparing their behavior. | A missing check remains visible even when the projection verifies. |

For repository checks, the trusted computing base includes snapshot and digest
handling, build-scope selection, source/build readers and resolvers, graph or
subject derivation, and the checker and consumer policy that interpret the
predicate and coverage. Each claim discloses which of those it relies on. A
producer-supplied inventory is an input, not a trusted assertion of coverage;
the consumer's resolver and coverage checks define the checked scope. Test
or observation claims additionally rely on their harness, fixtures or oracle
and execution environment. Human review is trusted for interpretation of
intent, not as a semantic checker. The function-level trusted base remains the
one disclosed by the existing evidence: e.g. parser/resolver/elaborator, HIR
obligation encoding and solver for source checks, with the separate execution
and kernel boundaries described in the Refinement Claim Graph. A repository
check cannot remove those premises or add trust to an unchecked edge.

## 6. Acceptance, freshness and correspondence

1. **Pin the predicate and its inputs.** Bind the reviewed intent and claim
   revision, canonical repository-relative paths and exact source digests,
   resolved module/symbol anchors, referenced `.mm` bodies, effect and
   contract declarations, and the dependency/build closure used for the
   claim. Pin test sources, expected cases and results when relied upon. Pin
   the semantic profile, bounds, checker and toolchain versions and effective
   configuration and policy. A path, branch, timestamp or symbol name alone
   is not an identity.
2. **Pin each evidence item.** Name its artifact digest and its exact
   obligation, certificate entry, report check or Claim Book row. Verify
   that the referenced result applies to this claim revision, resolved
   subject and scope. Unreferenced evidence, evidence for another subject
   and evidence for a narrower domain cannot discharge the claim as stated.
   Bind a projected Assurance Matrix row to its Claim Book and the inputs
   consumed to produce it, including the Proof Certificate and any
   correspondence or other evidence actually used. Record producer,
   invocation or generation procedure and review provenance separately from
   the byte pins; matching digests establish identity only, not producer
   authenticity, checker completion or validity.
3. **Re-resolve before reuse.** Re-expand selectors and derive the current
   input inventory and dependency closure; checking hashes of only the
   previously listed files would miss new files or entry points. A file edit,
   a moved, renamed or deleted symbol, a change in ownership, dependencies,
   enabled targets, generated inputs, build configuration, a `.mm` contract
   or its dependencies,
   toolchain or semantics version, checker, bounds or policy, an intent
   revision, a changed test, or replaced, stale or orphaned evidence can
   invalidate the prior binding. A known mismatch or orphan is `stale`;
   keep it for history and do not reattach it by a matching display name.
   If a required input is missing or cannot be resolved or checked, leave
   the current claim or edge `unchecked`; out-of-profile cases are
   `unsupported`, and an inconclusive check is not a pass. Keep conflicting
   evidence visible in scope; do not choose the favorable result.
4. **Recheck at the consumer.** Starting from the intended snapshot and
   policy, independently resolve subjects and recompute pins and derived
   inputs, then rerun the scoped static check or use the recorded recheck
   procedure. For Proof Certificate acceptance use the existing strict
   `mumei verify-cert <certificate> <input> --strict` path with the intended
   policy. A fresh Claim Book or matrix row is a projection, not independent
   acceptance. A positive claim requires all its required checks to establish
   their respective predicates at the declared scope. For example, current
   conformance of the listed atoms does not establish that every in-scope
   entry point was listed. Missing, unfamiliar or incomplete evidence remains
   explicit; producer prose cannot supply a missing check.
5. **Keep correspondence separate.** Following the
   [Beachhead Profile](../BEACHHEAD_PROFILE.md#admission-boundary), host-to-`.mm`
   correspondence stays `unchecked` unless separately supported. Any
   correspondence evidence must pin both endpoints and state its relation,
   input domain, exclusions, assumptions and recheck limits. An intentional
   assumption may be disclosed as a premise but never closes that edge. If
   correspondence is bounded, only that domain may be reported. Do not
   compose adjacent rows into an end-to-end verdict.

## 7. One owner per fact

| Fact | Owner |
| --- | --- |
| Component ownership, exposed-entry policy and forbidden-edge predicate | Reviewed canonical repository claim declarations. |
| Actual module/symbol definitions and dependency graph inputs | Repository source and effective build metadata for the selected scope. |
| Effects, transitions and contracts | The declaring `.mm` effect and atoms. |
| Verification evidence and its renderings | The Proof Certificate owns recorded source verification evidence; cross-specification results belong to their report; the Claim Book and Assurance Matrix own their evidence projections, not a second proof result. |
| Natural-language origin, interpretation and review decision | The intent record, which refers to its original requirement and claim revision. |
| Expected controls and observed outcomes | The versioned test fixtures and their pinned run results, respectively. |

The resolved subject, dependency graph, evidence view and any model projection
are derived, read-only outputs. Repair a discrepancy at the fact's owner, then
regenerate and recheck. Do not edit a projection to make the evidence agree.
If a rule has no canonical owner or needs facts outside the declared profile,
keep the limitation visible rather than filling the gap with prose.

## 8. Unchecked, assumed and unsupported boundaries

- **Unchecked by default:** semantic equivalence of host code and `.mm`;
  entry points not covered by the selected analysis; drift between the
  checked build and live runtime or deployment configuration. A pinned build
  does not show what is deployed.
- **Assumed when explicitly declared:** trusted input or environment premises,
  resolver/build fidelity, and human judgment that a predicate captures a
  requirement. Identify the premise and affected claim; do not infer it from
  a successful check.
- **Unsupported by the initial scope:** unresolved dynamic dispatch or
  reflection, unsafe behavior, FFI or unmodeled generated/native edges,
  concurrency and distributed liveness. If any is relevant to a negative
  dependency or transition claim, exclude it from a narrower named scope or
  leave the broader claim unestablished.
- **Not established:** completeness of natural-language intent, all possible
  behaviors of a whole repository, or correctness of the toolchain.

## 9. Non-goals

No generic architecture-governance product, hand-maintained duplicate system
model, new proof grade or default aggregate trust score. No weakening of
function-level evidence acceptance, backend switching on the basis of this
record, or expansion to whole-repository, runtime or platform assurance.

## 10. Admission for future implementation

This record does not authorize an implementation PR. Revisit only after a
reviewed function-level result demonstrates practical usefulness of the
discovery, validation and refinement loop under the
[Beachhead Profile](../BEACHHEAD_PROFILE.md). Availability of the measurement
harness or a single green proof is not that result. Use the roadmap's
[Measurement gates 1–6](../CROSS_PROJECT_ROADMAP.md#measurement-gates) and record
the evidence for each before proposing implementation:

| Roadmap gate | Required entry evidence |
| --- | --- |
| 1. Integrity | A reviewed control report shows zero false `proven` outcomes and no promotion of partial, unknown, timeout, stale or unsupported evidence. |
| 2. Initial field effectiveness | A fixed, digest-pinned in-profile corpus and raw results report signature match, generation and verification outcomes, non-vacuity, overstrictness, known-good/known-bad and mutation discrimination, human edits and wall-clock cost. Review against success/stop criteria set before measurement. Separate denominators and report failures, inconclusive cases and exclusions. |
| 3. Expansion | Provide a baseline comparison showing stable or improved discrimination before claiming broader coverage; account for every proposed new shape as checked, assumed, unchecked or unsupported. Do not broaden the first profile to meet demand outside it. |
| 4. Independent rechecking | A consumer independently reproduces certificate or evidence rechecking with the pinned inputs, policy and toolchain, and refuses changed inputs. |
| 5. Adoption | Record a successful end-to-end function-level contract workflow in CI or an agent workflow, and a concrete adopter need for one repository predicate that those function-level contracts cannot express. |
| 6. Usability | Record time to first result and understanding, repair progression, schema-valid agent completion and the adopter's account of checked and unchecked boundaries. Include regression results for the documented `init -> verify` path and representative success, refuted, unknown, unsupported, stale and unchecked results. |

Before opening an implementation PR, review the proposed predicate, fact owners,
scope, trusted base and expected results of positive and negative controls.
Defer if the feature needs a duplicate model, depends on an unimplemented
correspondence check, or cannot expose unresolved inputs without passing them.

**First slice after admission:** one read-only forbidden direct-import claim
between two named components for one fixed build scope. Derive the graph from
source and build metadata, pin the reviewed intent and resolved subjects, and
have a consumer repeat the check. A clean graph must pass within that scope;
an injected forbidden import must be reported; moving a bound symbol or
changing the build graph must invalidate prior evidence; an empty selection
or unresolved import must not pass. Stop if those controls fail. Add no
certificate or acceptance changes; revisit transition bindings separately,
once conformance coverage and correspondence limitations can be made explicit.
