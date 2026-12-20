---
layout: default
title: "Cross-Repo Adoption Guide — Mumei"
description: "Minimal safe defaults, first-contract selection, CI maturity, and the cross-repository option matrix for mumei, mumei-agent, and mumei-lean."
keywords: "mumei adoption, minimal safe defaults, CI verification, mumei-agent audit, mumei-lean bridge, proof certificates"
---

# Cross-repo adoption guide and option matrix

Use this guide when the individual command references feel like a large list of knobs. The short version is:

1. audit the code and specifications you already have;
2. formalize one small critical contract;
3. make contract erosion, trust inventory, and certificate drift visible in review;
4. turn on trust-expanding or execution-expanding lanes only after you can state exactly what boundary they cross.

For the gradual migration path, also see the [Onboarding Guide](ONBOARDING.md). This page focuses on operational defaults and on what a green run does and does not mean.

## 1. Read the option surface by category

Most confusion comes from treating unlike options as if they were the same kind of knob. Classify an option before enabling it:

| Category | What it changes | Examples | Initial posture |
|---|---|---|---|
| output / review artifact | presentation or preservation of evidence; the option itself does not strengthen the proof claim | `--json`, `--format`, `--output`, `--sarif-output`, `--report-dir` | safe to use early |
| coverage / diagnostic | what is checked or how much diagnostic information is produced | `--warn-fragment`, loop detection, untyped-array warnings | add gradually; report first when noisy |
| semantic model | the mathematical/machine meaning of the proof obligation | `--bitvec-i64`, `--ieee754-f64` | pin deliberately; never treat different models as interchangeable green runs |
| additional checking / assurance | adds a safety or contract-strength check without changing the base encoding | `--check-i64-overflow`, `--enable-vacuity-check`, `controls` | treat as evidence-scope/quality policy, not as numeric semantics |
| trust / admission | which external evidence can count as proof | `--allow-lean-verified`, `--strict-imports`, evidence acceptance commands | keep off until the consumer policy is explicit |
| generation / transformation | creates or rewrites candidate artifacts | `--auto-migrate`, `--auto-heal`, spec extraction, external proof/proposal generation | treat output as a candidate until independently rechecked |
| execution / side effect | executes code, tools, adapters, or workflow actions | `--enable-native-replay`, external adapter execution, migration execution | use deliberately; execution success is not proof by itself |
| execution envelope / resource bound | bounds the run in which evidence can be established | solver timeout, tactic-search timeout, retry/resource caps | document the bound; timeout is incomplete evidence, not success or refutation |
| performance / proof search | cost, caching, retry, or search behavior | proof store, proof-cache tuning, CEGIS/loop suggestions | tune after correctness boundaries are understood |
| consumer CI policy | which existing evidence rows or trust additions are allowed to fail a gate | `--fail-on`, `--baseline`, `--trust-baseline`, `--require-*` gates | introduce only after the evidence rows themselves are understood |
| experimental / bridge-developer-only | unstable internals or lanes intended for bridge development | external verifier orchestration, external proof injection, deep artifact-chain controls | ignore in the minimal path |

These labels are risk categories, not a claim that every flag is mutually classifiable into exactly one bucket. Profiles and gates can be mixed presets; the matrices below call those cases out explicitly.

Two failure modes follow from mixing these categories:

- a noisy gate: hypotheses and diagnostics block CI before they are actionable, so reviewers bypass the gate;
- a weak green run: execution success, generated output, or a certificate is read as broader proof than it is.

The defaults below are designed to avoid both.

## 2. Minimal safe default by adoption stage

| Stage | Repository / surface | Goal | First command / artifact | Report-only initially | CI-blocking maturity |
|---|---|---|---|---|---|
| 0. inventory existing code | mumei-agent audit | find actionable defects and extraction limits before writing `.mm` | `uv run mumei-agent audit --code-file src/ --format json --output reports/audit.json --sarif-output reports/audit.sarif --fail-on refuted` | LLM hypotheses, spec-quality rows and unsupported extraction | operational/environment failures block as not-established lane failures; new verified-defect evidence after review, interpreted within the extraction/correspondence boundary |
| 1. brownfield baseline | mumei-agent audit | avoid a gate that fails on all legacy debt at once | `uv run mumei-agent audit --code-file src/ --write-baseline audit-baseline.json --sarif-output reports/audit.sarif`, then review and commit the baseline; later run with `--baseline audit-baseline.json` | suppressed rows remain visible evidence | new non-suppressed verified-defect evidence |
| 2. bootstrap specifications | mumei-agent extraction / test observation | reuse examples and requirements instead of inventing contracts | `harvest-tests`, `observe-tests`, `extract-spec --code-file` | extracted candidate specs, finite observations, unsupported assertions | only after human review turns them into owned contracts |
| 3. first `.mm` contract | mumei core | prove one small critical claim | use `mumei check specs/payment.mm` only as a pre-verification parse/resolve/monomorphize smoke check (no Z3), then `mumei verify specs/payment.mm --json --report-dir reports/payment`; add `--proof-cert --output payment.proof.json` when evidence must be preserved | unknowns and solver diagnostics while learning | verifier failure for the reviewed contract and explicit verification mode |
| 4. contract quality | mumei erosion | prevent silent weakening | `mumei erosion candidate.mm --baseline baseline.mm --format markdown` | initial baseline-review diffs | erosion against the reviewed baseline |
| 5. assurance inventory | mumei claims | know what remains trusted or unproved | `mumei claims specs/payment.mm --cert payment.proof.json --trust-inventory --format both --out-dir reports/claims` | inventory at first; approvals are reviewed separately | unapproved additions to the reviewed trust baseline, or required grade/coverage for critical atoms |
| 6. contract discrimination | mumei controls | check whether simple mutations are rejected | `mumei controls specs/payment.mm --json` or `mumei claims specs/payment.mm --controls --max-mutants 16` | `weak`/`inconclusive` while equivalent mutants are triaged | discriminating controls for selected critical atoms |
| 7. consumer recheck | mumei verify-cert / Claim Book | verify distributed evidence against the same source | `mumei verify-cert payment.proof.json specs/payment.mm --strict` | missing or legacy evidence fields during migration | freshness, source binding and toolchain policy now; semantic-mode policy after #1819 or through an external pinned invocation |
| 8. escalation lanes | mumei core + mumei-lean + adapters | handle Z3 `unknown` or artifact-chain needs | `--escalate-lean`, `--allow-lean-verified`, native/evidence lanes, external adapters | bridge fallback, proposal output, adapter observations | only after explicit acceptance criteria pass |

Do not start with every stage. For most teams, stages 0, 3, and 4 are enough for the first useful deployment; use stages 1 and 2 when brownfield scale or existing tests justify them, and add stage 7 as soon as certificates become distributable artifacts. This assurance rollout intentionally starts `audit` without `--auto-migrate` / `--auto-heal`; the broader onboarding route uses those flags to demonstrate migration and healing artifacts, but they remain proposal-generation lanes rather than assurance by themselves.

For the brownfield baseline, resolve operational/extraction errors first: an audit with such errors does not normally refresh the baseline because the code was not checked normally.

### Evidence-boundary matrix

Use this row shape when adding a lane or option to the matrix. It keeps producer power, artifact shape, consumer checking and dangerous inference separate:

| Task | Producer command | Artifact | Consumer check | Trust-base expansion | Safe initial posture | Never infer |
|---|---|---|---|---|---|---|
| audit existing code | `mumei-agent audit` | audit JSON, SARIF, finding rows and evidence tiers | parse evidence tier, confidence, operational errors and extraction limits; do not rely on annotations alone | none by itself; LLM extraction increases producer power, not consumer trust | start with audit output; block verified defect evidence only within its extraction/correspondence boundary | a tier or SARIF row is final host semantic-equivalence evidence, or every row is a defect |
| bootstrap specifications | `harvest-tests`, `observe-tests`, `extract-spec` | observations and candidate specifications | human review, then `observe-tests` or `.mm` verification against an owned contract | none | report-only until reviewed | finite observations or extracted text prove the implementation |
| verify one `.mm` contract | `mumei verify` | `report.json` and optional proof certificate | `verify-cert --strict` when distributed; pin semantic/checking mode and toolchain where needed | no additional expansion beyond the baseline verifier/solver trusted base for ordinary Z3 proof; trusted atoms, assumptions and import policy are separate trust boundaries | small reviewed contract with explicit mode | `mumei check`, certificate-file existence, or terminal success is portable proof acceptance |
| preserve contract quality | `mumei erosion`, `mumei claims`, `mumei controls` | erosion report, Claim Book, controls report | compare with reviewed baselines, trust approvals and selected critical-atom policy | reporting itself adds none; the trusted atoms/assumptions being inventoried are the trust base | erosion can gate early; controls usually report first | no erosion, a high grade, or killed mutants prove correctness or absence of trust |
| migrate or heal host code | `audit --auto-migrate --auto-heal` with migration artifact options, or MCP `scan_and_fix` | generated `.mm`, healed files, proof certificates, migration readiness/execution artifacts | parse artifact `summary` and per-candidate `execution_state`; independently verify generated `.mm`; review host correspondence | generation/transformation power plus tool execution; no consumer trust expansion if independently rechecked | opt-in after manual review | audit exit `0` is migration acceptance, migration “execution” is direct host-code execution, or a verified skeleton proves the original host function |
| deepen host evidence | `audit --enable-body-port`, `--enable-native-replay` | `body_ports` and `native_replays` rows | compare port evidence and native observations with the original code; review extraction fidelity | body-port uses LLM generation; native replay executes audited code locally | off initially | a translated body or finite replay is the original program's universal semantics |
| escalate to Lean | `mumei verify --escalate-lean` or `mumei-lean` bridge | `.lean-cert.json`, bridge summary, failure report | consumer accepts `lean_verified` explicitly; inspect fallback/failure fields rather than exit code alone | yes: admission of Lean evidence expands the accepted evidence base | off until acceptance policy is explicit | `lake build` success, preserved artifacts, or `--ci-mode` exit `0` is proof acceptance |
| use external adapters | adapter scheduling/orchestration | adapter-specific artifacts | independent checker or explicit acceptance lane | potentially both execution and trust/admission expansion | defer | producer output is evidence merely because an adapter ran |

### CI maturity has two axes

Do not treat maturity as a linear accumulation of more flags. Track these axes separately:

**Operational fail-closedness**

0. collect JSON/SARIF artifacts and inspect failures manually;
1. fail the lane for malformed extraction, tool startup failure, missing required artifacts and other operational errors — in `mumei-agent audit`, these already exit `2` even when `--fail-on never` is selected;
2. validate artifact shape/freshness and consumer rechecks where evidence is distributed;
3. reject fallback or artifact-preservation modes unless the consumer parses their explicit fallback fields.

**Evidence strictness**

0. observe and report without blocking on findings;
1. block new verified-defect evidence within its extraction/correspondence boundary;
2. introduce a reviewed baseline as explicit risk acceptance, not noise removal;
3. choose `--fail-on refuted` or `--fail-on high-confidence` deliberately for the extraction lane and tolerance for medium-confidence verified evidence;
4. pin semantic/checking modes, certificate freshness/toolchain policy, trust inventory and selected controls for critical contracts;
5. admit Lean or deeper/external lanes only where their artifact acceptance semantics are enforced consumer-side.

A mature lane can be strict operationally while still conservative about evidence strictness. The reverse ordering — weak operational handling with aggressive finding gates — recreates noisy or weak green runs.

### Baselines and `--fail-on` policy

The current audit baseline format is a small schema plus sorted fingerprints; it has no machine-enforced owner, scope, expiry or re-review metadata. Treat it as a reviewed risk-acceptance record anyway: keep it repository-local, review it like code, assign ownership through the surrounding repository process, scope it as narrowly as practical, and re-review or regenerate it after extractor/rule upgrades and at an explicit cadence. If machine-checkable ownership/expiry becomes necessary, that is a schema follow-up rather than a reason to treat the current file as evidence removal.

For initial finding policy, `--fail-on refuted` remains the safer default for deterministic extraction lanes: deterministic static analysis and native replay can be verified defect evidence. In an LLM-influenced extraction lane, solver-backed rows are `llm_hypothesis` rather than verified defect evidence, so `refuted` does not silently make model-produced intent self-certifying. Treat the audit artifact's `spec_extraction_llm` provenance as a run-level approximation rather than a precise cache key: a no-key run can still serve a spec-cache entry written by an earlier LLM run. When strict lane separation matters, leave `MUMEI_SPEC_CACHE_DIR` unset (which disables the opt-in cache) or clear that cache, or conservatively treat the lane as LLM-influenced. `--fail-on high-confidence` is not a strictness upgrade over `refuted`: it is a noise-control tradeoff that can leave medium-confidence verified-defect evidence non-blocking. Use it only when that residual risk is explicitly accepted. `--fail-on never` is observation mode for findings, not a way to make operational failure green.

## 3. Choosing the first contract

Score candidate contracts by these properties:

| Property | Good first candidate | Defer initially |
|---|---|---|
| blast radius | money movement, authorization, state transition, serialization boundary, safety invariant | cosmetic behavior or rapidly changing business logic |
| locality | small deterministic function with few effects/FFI dependencies | framework-heavy workflow or broad I/O boundary |
| dependency closure | small import/callee closure that reviewers can inspect | broad orchestration graph or unstable generated dependencies |
| ownership | the team can change both implementation and contract | unclear ownership or third-party behavior |
| stability | interface and requirements change slowly | exploratory APIs |
| solver tractability | arithmetic, Boolean state machines, simple bounds, small arrays, explicit finite cases | nonlinear arithmetic, complex quantifier alternation, unbounded memory/loops, large bit-level models |

A useful heuristic is: choose a contract where a concrete counterexample would immediately change either the implementation or the specification. The point of the first contract is not coverage; it is learning what proof obligations and counterexamples mean in your domain.

## 4. Report-only versus CI-blocking

Use evidence strength, not just severity, to decide when a finding becomes blocking.

Usually CI-blocking early:

- operational/extraction errors that mean code was not normally checked;
- new verified-defect evidence after a reviewed baseline, within the extraction and host-correspondence boundary that produced it;
- contract erosion against a reviewed baseline;
- proof-certificate/source drift when certificates are distributed or consumed;
- unapproved additions to a reviewed trust inventory;
- loss of required proof coverage for a small set of critical atoms.

Usually report-only initially:

- LLM hypotheses and extracted-spec quality diagnostics;
- cross-validation gaps caused by incomplete extraction;
- body-port mismatches until a reviewer decides whether the port or the original code is wrong;
- mutation-control `weak`/`inconclusive` results while obvious equivalent mutants are being triaged;
- vacuity-check outcomes while the team is learning to write non-vacuous contracts (run them in a non-blocking review lane at first, because the verifier can fail the atom);
- finite replay observations and external adapter observations without an independent acceptance path.

Blocking on hypotheses creates a noisy gate. Ignoring verified defects creates a weak gate. Keep the two classes visibly separate.

### Negative-outcome vocabulary

Repository-specific statuses do not need one universal spelling, but consumers should map them to the same semantic classes before deciding whether CI fails:

| Semantic class | Meaning | Typical examples | Initial interpretation |
|---|---|---|---|
| evidence established | the proposition attached to the evidence is established under the declared input and model | `verified`; accepted `lean_verified`; deterministic `verified_defect_evidence` for a defect | strongest evidence; still scoped to its exact input/model |
| evidence refuted | a counterexample or contradiction is established | solver `sat` for a proof obligation; deterministic defect evidence | actionable failure when the input/model are accepted |
| evidence not established | neither proof nor refutation is established | Z3 `unknown`, missing/stale certificate, inconclusive controls, Lean fallback or missing export | not proof; investigate scope, solver reach, or artifact freshness |
| incomplete within resource bound | the lane reached a declared timeout or resource bound before establishing evidence | solver timeout, tactic-search timeout, retry/resource-cap exhaustion | incomplete evidence; document the bound and do not confuse it with solver `unknown` |
| unsupported / out of scope | the target cannot be represented or is outside the lane | unsupported extraction, outside-fragment warning, unsupported native-replay shape | coverage limitation, not a defect verdict |
| environment / execution failure | the lane did not run normally, so the intended check did not happen | extraction operational error, malformed input, solver/toolchain startup failure, missing required artifact | not defect evidence, but normally blocks a verification gate as an operational failure |
| producer hypothesis / proposal | a producer proposes a claim, candidate, or refinement that still needs independent checking | LLM hypothesis, generated/healed `.mm`, body-port candidate, external proof script, spec refinement candidate | report-only input to review or verification |
| consumer policy rejection | evidence may exist, but it does not satisfy the consumer's acceptance policy | unapproved new trust boundary, disallowed Lean evidence, missing semantic/evidence pin after #1819, stale toolchain pin | acceptance failure; distinct from “the implementation is wrong” |

For `mumei-agent audit`, the tier names make part of this mapping explicit: `verified_defect_evidence` is established defect evidence; `llm_hypothesis` is producer hypothesis; `spec_quality` is a report-only specification signal; `unsupported_extraction` is unsupported/out-of-scope; `environment` is environment/execution failure; `spec_refinement_candidate` is an unreviewed proposal. A baseline can suppress known rows from CI failure evaluation, but it does not rewrite those tiers.

The tier does not erase the extraction/correspondence boundary. Solver-backed deterministic-extraction evidence is verified evidence about the extracted model; native replay is direct but finite evidence about the audited code; LLM-influenced solver-backed rows remain hypotheses. Do not read any of those as whole-program semantic-equivalence proof.

## 5. Core `mumei` option matrix

| Option / command | Category | Minimal-safe use | Do not assume |
|---|---|---|---|
| `--json`, `--report-dir` | output / review artifact | use in CI and for diagnosis | output existence is not proof acceptance |
| `--profile strict` | mixed preset: coverage / diagnostic / strict-import admission | useful for newly authored small contracts; enables strict imports/array typing and fragment warnings | not an evidence grade and not a semantic-mode pin |
| `--profile audit` | mixed preset: coverage / diagnostic / strict-import admission | useful exploratory review; adds untyped-array and loop diagnostics plus outcome-affecting vacuity checks | do not make all resulting diagnostics or vacuity outcomes blocking before triage |
| `--warn-fragment` | coverage / diagnostic | learn which obligations leave the Z3-stable fragment | a warning is not a proof failure by itself |
| `--enable-vacuity-check` | additional checking / assurance: outcome-affecting contract-quality check | run in a non-blocking review lane first, especially for important contracts; a surviving mutation can fail the atom | vacuity evidence is about contract strength, not implementation proof |
| `--bitvec-i64` | semantic model | pin when machine-width wrapping and bitwise semantics are the claim | not interchangeable with default unbounded-integer evidence |
| `--check-i64-overflow` | additional checking / assurance | pin when fixed-width integer overflow/underflow rejection is part of the claim; despite the CLI name, this is not i64-only and can remain meaningful under BV64 or for other declared fixed-width integer types | green without this check is not the same evidence as green with it |
| `--ieee754-f64` | semantic model | pin when binary64 rounding/NaN behavior is the claim | default exact-rational `Real` evidence does not cover IEEE754 behavior |
| `--proof-cert`, `verify-cert --strict` | output / evidence artifact + consumer recheck | use once verified packages or certificates are distributed | a certificate is evidence only for the exact source and verification context it records |
| `--allow-lean-verified` | trust / admission | enable only where Lean evidence is an explicit consumer policy | off by default; Lean provenance alone does not make acceptance generic |
| `--escalate-lean` | mixed: trust / admission / proof search / execution | use when Z3 `unknown` is a real bottleneck and the Lean acceptance policy is explicit | not part of the minimal first pass |
| `--strict-imports` | trust / admission | appropriate for strict source verification and packaged evidence | do not use it as a substitute for consumer certificate policy |
| `--solver-timeout` | execution envelope / resource bound | pin when CI needs a bounded solver run and record the value with results | timeout is incomplete evidence within that bound, not success, refutation, or numeric semantics |
| proof store/cache, CEGIS and loop-tuning options | performance / proof search | tune after the proof boundary is stable | performance reuse must not change proof semantics |

## 6. `mumei-agent` option matrix

| Option / command | Category | Minimal-safe use | Do not assume |
|---|---|---|---|
| `audit --format/--output/--sarif-output` | output / review artifact | start here; make findings reviewable | SARIF annotations are not proof acceptance |
| `audit --fail-on refuted` | consumer CI policy | good default gate: verified defect evidence fails, hypotheses remain report-only | operational/extraction errors still need attention because the code was not checked normally |
| `audit --write-baseline`, `--baseline` | consumer CI policy | brownfield rollout after human review | baseline suppression is a policy overlay, not evidence removal |
| `--auto-migrate` | generation / transformation | use after reviewing a few skeletons manually | generated `.mm` is a candidate, not host-code equivalence proof |
| `--auto-heal` | generation / transformation | use with human review after `--auto-migrate` produces skeletons | healing success is not proof of the original code or intent |
| `--migration-readiness-output` | output / evidence artifact | useful migration planning evidence; requires `--auto-migrate` | verified skeleton ≠ original host function correctness |
| `--migration-execution-output` | output / evidence artifact | useful acceptance evidence for reviewed migration runs; requires `--auto-migrate` and also runs the self-healing loop | audit process exit code is not the migration-execution acceptance verdict; inspect the artifact |
| `--enable-body-port` | mixed: generation / transformation / execution-adjacent hypothesis | use for deeper review when LLM translation fidelity is acceptable; requires LLM credentials and sends function source to the LLM after pattern-based redaction | verifies the translated candidate body, not the original host-language body; review sensitive or unusual code before enabling it |
| `--enable-native-replay` | execution / finite observation | use only for code you are willing to execute locally; Python/TypeScript/Go/Rust only | finite replay is not semantic equivalence or universal proof |
| `harvest-tests`, `observe-tests` | coverage / evidence bootstrap | use existing Python/Rust tests to discover contract intent | observations remain finite evidence, not proof |
| `generate`, `heal` | generation / transformation | let verifier, erosion, controls, and human review decide what survives | do not make LLM output self-certifying |
| `--controls-gate` | mixed: coverage / diagnostic / consumer CI policy | adopt after understanding mutation-control noise; classic `heal` defaults to `off`, while `generate` defaults to `warn` unless `CONTROLS_GATE` overrides it | surviving mutants can be equivalent and still need judgment |
| external verifier scheduling/orchestration | trust / admission / execution | defer until input fidelity and acceptance lanes are explicit | adapter output is an observation unless promoted through a trusted acceptance path |

For MCP-facing workflows, apply the same evidence boundaries as the CLI. `scan_and_fix` is not a read-only inventory surface: it follows the audit → migration-suggest → heal contract for the no-`.mm` route. Its audit information can inform inventory, but generated migration and healing artifacts remain proposals until verifier, erosion/controls where applicable, and human review accept them. Do not let an agent treat its own generated output as self-certifying evidence.

Extraction support is broader than strict validation support. Treat extraction of a specification as a starting artifact, not proof that the source implementation was verified.

| Surface | Languages | Meaning |
|---|---|---|
| spec extraction (`extract-spec --code-file`) | Rust, C, C++, Go, Python, JavaScript, TypeScript, Java, Solidity | heuristic/LLM extraction of a candidate specification |
| strict contract validation (`audit`, `validate-code`, `validate-spec-to-code`, `validate-code-to-spec`) | Python, Rust, TypeScript, Go, Solidity | deterministic foreign-code checking of extracted contracts with Z3-backed evidence; extraction can still be heuristic/LLM, and by default this is not whole-body equivalence proof |
| conformance / traceability (`verify-conformance`, `verify-traceability`) | Python, Rust, TypeScript, Go | natural-language spec-to-code conformance plus bidirectional traceability/drift reporting |
| native replay | Python, TypeScript, Go, Rust | finite execution of supported integer/boolean/array shapes on the local machine |
| test harvesting / observation | Python and Rust tests | deterministic extraction of examples, relations, properties, and expected-failure observations |

The same repository can therefore extract a spec from a language whose implementation it cannot strictly validate. Keep that distinction in CI and in user-facing reports.

## 7. `mumei-lean` option matrix

`mumei-lean` is an escalation backend for obligations Z3 leaves `unknown`, not a separate tool most teams need to learn first.

Normal mental model:

```text
mumei verify -> Z3 unknown obligation -> Lean translation/build/kernel audit -> .lean-cert.json -> explicit mumei acceptance policy
```

A direct bridge run is useful for debugging:

```bash
python scripts/bridge.py \
  --cert module.proof.json \
  --lean-cert-out out/module.lean-cert.json
```

| Option | Category | Minimal-safe use | Do not assume |
|---|---|---|---|
| `--cert`, `--bundle`, `--scan-unknown` | input selection | use a certificate or bundle containing Z3 `unknown` atoms | input existence is not proof acceptance |
| `--lean-cert-out` | output artifact | required for certificate export unless intentionally doing a no-export diagnostic | generated files alone are not accepted proof |
| `--summary-json` | output / CI artifact | use for CI diagnosis | inspect failure/fallback fields rather than relying only on process exit code |
| `--dual-check` | coverage / independent re-proof | audit/assurance experiment for Z3-discharged atoms | does not change proof status by itself |
| `--tactic-search-timeout` | execution envelope / resource bound | pin when escalation CI needs a bounded proof-search run | timeout is incomplete evidence within that bound, not proof or refutation |
| tactic-search and history options | proof search / performance | bridge-developer or escalation-tuning knobs | not first-use operational settings |
| `--external-proofs` | generation / proof-candidate injection | only with reviewed provenance and normal export gates | supplied proof text is a candidate, not evidence until Lake/export/kernel-audit gates pass |
| `--no-build` | diagnostic | dry-run generation only | cannot establish proof |
| `--no-export` | diagnostic | artifact generation without certificate export | no consumer evidence is produced |
| `--ci-mode` | diagnostic / artifact preservation | use deliberately for debugging CI collection | can return exit 0 after a `lake build` failure while skipping export; consumers must fail closed on `ci_mode_fallback` or failure-report fields |

Promotion requires the export gates, current translator metadata, kernel axiom audit, and consumer acceptance of `lean_verified` evidence. A successful `lake build` or preserved artifact is not, by itself, proof acceptance.

## 8. Options to leave alone initially

These options are useful later, but they are poor first defaults:

- `--auto-migrate` / `--auto-heal` before manual review of generated skeletons;
- `--enable-body-port` until the team understands that the checked body is an LLM translation candidate;
- `--enable-native-replay` unless executing the audited code locally is acceptable;
- `--allow-lean-verified` and `--escalate-lean` until the consumer policy is explicit;
- external verifier scheduling/orchestration and deeper native/evidence lanes;
- tactic-search/history/external-proof controls in `mumei-lean`;
- proof-store/cache tuning, solver tuning, CEGIS/loop suggestions, and other performance or experimental controls.

Semantic-model and additional-checking flags are a special case. Do not casually toggle `--bitvec-i64`, `--check-i64-overflow`, or `--ieee754-f64`. Choose the model/checking mode that matches the implementation claim, write the exact command into CI, and treat a change in that mode as a change in evidence semantics.

## 9. A small CI progression

A practical progression looks like this:

```bash
# 1. Audit existing code with reviewable output.
uv run mumei-agent audit --code-file src/ \
  --format json --output reports/audit.json \
  --sarif-output reports/audit.sarif \
  --fail-on refuted

# 2. Smoke-check syntax/resolution, then verify one critical contract and preserve its evidence.
#    `mumei check` runs parse/resolve/monomorphize only; it is not contract evidence.
mumei check specs/payment.mm
mumei verify specs/payment.mm --json --report-dir reports/payment \
  --proof-cert --output payment.proof.json

# 3. Review contract weakening against a reviewed baseline.
mumei erosion candidate.mm --baseline baseline.mm --format markdown

# 4. Inspect trust and claim coverage.
mumei claims specs/payment.mm --cert payment.proof.json \
  --trust-inventory --format both --out-dir reports/claims

# 5. Recheck distributed evidence as a consumer.
mumei verify-cert payment.proof.json specs/payment.mm --strict
```

Add `--toolchain-pin` or `--require-z3-match` to certificate rechecking when solver/compiler version drift matters. Add `controls` and vacuity checks for selected critical contracts after the team can triage weak or inconclusive results without bypassing the gate.

## 10. Green-run checklist

Before treating a green run as assurance, answer these questions:

1. Which exact source bytes and contract were checked?
2. Which semantic model and additional checking mode were used for integer and floating-point behavior?
3. Which parts are verified, refuted, unknown, unsupported, trusted, assumed, or only observed?
4. Which output is evidence, and which output is a candidate, diagnostic, or finite observation?
5. Can a consumer re-check the artifact without trusting producer terminal output?
6. Which trust boundaries were newly introduced, and who approved them?
7. Did the command execute or transform code, and was that intended?
8. What is report-only today, and what is the explicit trigger for making it CI-blocking?

If any answer is unclear, treat the run as operational evidence or review input rather than portable proof acceptance.

## 11. Evidence-semantics identity and option mapping

Current proof certificates expose integer encoding, IEEE754/f64 model, and fixed-width overflow checking through the additive `evidence_generation` metadata introduced for #1819 / #2042. Strict consumers can pin those modes with `--evidence-pin`; missing legacy metadata remains unknown-generation evidence rather than default-mode evidence. Continue to pin the exact semantic/checking mode that matches the claim instead of comparing green results produced under different modes as interchangeable.

The machine-readable option/effect foundation is split across four distinct layers:

1. **Central controlled vocabulary and capability contract**: `conformance/option-taxonomy.v1.json` and `conformance/capability-contract.v1.json`.
2. **Static repo-local option-surface mappings**: generated from real parser/registry/MCP sources (e.g., `inventory/mumei-option-surface-mapping.v1.json` and `docs/OPTION_SURFACE_MAPPING.md` in `mumei`; see [Option/effect taxonomy and static capability mapping](OPTION_CAPABILITY_TAXONOMY.md)).
3. **Producer-declared runtime effective configuration**: `mumei verify --proof-cert` emits additive `runtime_effective_configuration` (`mumei.runtime-effective-configuration/v1`, #2046) recording effective values, provenance (`explicit_cli`, `config_file`, `profile_expansion`, `environment`, `integration_injection`, `internal_propagation`, `default`), per-atom solver timeouts, and cache/reuse lanes without copying secret values. Producer runtime metadata is operational provenance, not consumer acceptance evidence.
4. **Consumer-side policy evaluation vs. curated adoption guidance**: consumers evaluate runtime provenance fail-closed with `mumei verify-cert --runtime-policy <PATH>` (`mumei.runtime-consumer-policy/v1`); legacy certificates without `runtime_effective_configuration` preserve legacy validation when no runtime policy is requested and fail closed as `not_established` when a runtime policy is required. Adoption posture labels in this guide (such as `safe-early`, `report-first`, `requires-explicit-policy`, `defer-experimental`) are curated guidance only — never intrinsic runtime facts or machine-enforced policy.

## 12. Related references

- [Onboarding Guide](ONBOARDING.md)
- [CLI Option Reference](CLI_REFERENCE.md)
- [Option/effect taxonomy and static capability mapping](OPTION_CAPABILITY_TAXONOMY.md)
- [Proof Certificate](PROOF_CERTIFICATE.md)
- [Erosion](EROSION.md)
- [Claim Book](CLAIMBOOK.md)
- [Controls](CONTROLS.md)
- [Verification-Native Architecture](VERIFICATION_NATIVE.md)
