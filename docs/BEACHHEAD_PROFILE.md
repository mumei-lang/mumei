# Initial deterministic-logic adoption profile

This profile selects existing-code functions for the first field-effectiveness corpus and [reference flow](https://github.com/mumei-lang/mumei-demo/issues/997). It does not change `mumei-agent audit` language support, admit new verifier semantics, or establish that a whole application is correct. The [cross-project roadmap](CROSS_PROJECT_ROADMAP.md#strategic-position-and-adoption-priorities-2026-12-26) owns the adoption order.

## Admission boundary

- Select a small, deterministic function or decision fragment with a stable signature, explicit input domain, and an observable result or rejection. A mostly pure function qualifies only when the relevant external facts or state can be supplied as explicit inputs. Record which effects and behaviors the model omits.
- Record where the intended behavior comes from (for example, a requirement, pre-fix documentation, or a human-reviewed decision). Include known-good and known-bad behavior for discrimination where available; keep missing intent visible rather than inferring it from a green verification result.
- Treat extraction and audit findings as distinct from proof. A `proven` result from `mumei verify` establishes the contract for the `.mm` body under the declared semantics and assumptions. A proof of a projection does not prove the original host function: record their correspondence separately and keep it unchecked unless supported by separate evidence.

## Target shapes and expected evidence

These are selection criteria, not a list of measured successes. For a verification claim, retain the reviewed contract, the verification outcome, and, if distributed, a proof certificate for independent strict rechecking. Paired outcomes and mutation checks measure discrimination, not equivalence to the original program.

| Domain | Representative shape | Expected evidence within the profile | Known unsupported cases in this profile |
|---|---|---|---|
| Financial or accounting arithmetic | Update a balance in minor units or enforce an allocation bound | Source-contract proof or refutation of the declared arithmetic and bounds under explicit integer and overflow semantics | Unmodeled floating-point or decimal rounding; persistence, payment providers, or cross-ledger reconciliation |
| Authorization and access decisions | Decide allow/deny from supplied role, resource and operation | Source-contract proof or refutation of the decision rules; negative cases for prohibited input combinations | Identity or credential validation, live policy lookup, and distributed revocation |
| State-transition guards | Check an allowed next state from current state and a requested event | Source-contract proof or refutation of one transition, with rejected transitions tested separately | Concurrent updates, transactional persistence, and invariants across unmodeled calls |
| Bounds, overflow and indexing | Check an index or guard division and signed arithmetic | Source-contract proof or refutation with declared bounds and arithmetic mode; keep any audit evidence separate | Pointer arithmetic, backing-array lifetime or aliasing, and unmodeled host overflow behavior |
| Small validators | Check a numeric range, explicit enum or nullable field in a fixed input shape | Source-contract proof or refutation of the accept/reject predicate on that shape | Unmodeled coercion, arbitrary string/regex semantics or dynamic object behavior |
| Pure or mostly pure protocol decision logic | Choose the next action from explicit message fields and bounded prior state | Source-contract proof or refutation of the local decision; finite observations, if recorded, report only their actual bounds | Network delivery, unmodeled multi-call ordering, concurrency, and distributed liveness |

## Input languages

The [no-`.mm` audit entry point](ONBOARDING.md#first-path-audit-before-mm) already accepts all five languages below. The tiers set measurement priority and semantic scope, not parser eligibility. Go and Rust come first because their explicit types and call structure help pin numeric bounds and function behavior for a comparable baseline, not because Lane D proved a language-wide advantage. Other languages remain candidates where their behavior can be modeled faithfully.

| Tier | Language | In scope for this profile | Limit |
|---|---|---|---|
| 1 — primary measurement baseline | Go | Pure or mostly pure functions with explicit types and inputs, such as scalar arithmetic and bounds guards | Do not infer slice backing-array lifetime, goroutine behavior, or runtime effects from a local contract. |
| 1 — primary measurement baseline | Rust | Pure or mostly pure functions with explicit types and inputs, such as checked arithmetic and small decision functions | Exclude behavior that depends on unmodeled ownership/aliasing, unsafe memory, FFI or concurrency. |
| 2 — scoped audit and extraction | TypeScript | Strictly typed pure boundary functions and validators with explicit input shapes | Dynamic property operations, `any`, prototype mutation and implicit coercion are outside this profile. State any bounds or omitted JavaScript `Number` behavior. |
| 2 — scoped audit and extraction | Python | Specification discovery and deterministic helpers over explicit inputs | Dynamic type changes, monkey-patching and dynamic dispatch are outside this profile. A typed example does not prove Python runtime behavior. |
| 2 — scoped audit and extraction | Solidity | Pure arithmetic or isolated authorization and transition guard fragments with state and caller facts supplied as inputs | EVM storage, reentrancy, gas and external calls need a future dedicated semantic profile; an isolated guard proof is not smart-contract assurance. |

Other existing extraction paths are not part of the initial corpus unless their semantics, scope and evidence can be measured against the same criteria. Across languages, exclude UI-heavy applications, broad runtimes, FFI/OS-heavy paths, distributed-system-wide liveness, hot update, and whole-compiler correctness.

## Measurement anchor: Lane D

Use the existing [Lane D corpus and protocol](https://github.com/mumei-lang/mumei-demo/blob/02c1495a/lane_d/README.md) and [pinned manifest](https://github.com/mumei-lang/mumei-demo/blob/02c1495a/lane_d/manifest.json) as the measurement starting point. The R3-4 cohort has six real bug/fix pairs in Go, TypeScript and Python. Four have limited hand-written projections; Go slice lifetime and Python variable-length indentation scanning remain out of profile. The date-fns and CPython calendar projections illustrate bounded TypeScript and Python cases, not general language coverage. This run does not measure Rust or Solidity.

The [R3-4 intent-origin report](https://github.com/mumei-lang/mumei-demo/blob/02c1495a/docs/analysis/2026-12-26-lane-d-intent-origin.md) records original-source audit matches (**0/6**), intent-derived contract discrimination on projections (**1/4** in the primary check; **2/4** in a separate domain-restricted check), and hand-written contract discrimination (**4/4**) separately. In the primary check, **3/4** intent-derived contracts were overstrict, including **2/4** that passed the buggy projection and refuted the fixed one. These are pilot results, not evidence of broad readiness.

Follow the [field-effectiveness gate](https://github.com/mumei-lang/mumei-agent/issues/1790) for additions: pin the corpus and raw artifacts, separate outcomes and denominators, and report signature fidelity, contract quality, human edits, costs and exclusions. Record unsupported, unknown or unchecked results without promoting them.
