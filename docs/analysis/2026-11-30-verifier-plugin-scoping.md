# Wave 5 external verifier plugin mechanism: feasibility scoping

Date: 2026-11-30
Status: analysis only — implementation requires separate approval.
Related: C11 (mumei-agent issue #653, replaceable verifier plugin contracts),
the emitter plugin mechanism (`docs/PLUGIN_GUIDE.md`), Lean escalation
(`docs/VERIFICATION_NATIVE.md` T2/T3), `docs/VERIFIER_SPEC.md`.

## Question

Emitter plugins (`mumei add --emitter`) already exist. What would a
*verifier* plugin mechanism — integrating external provers into the
verification chain — require, and in what order should it be built?

## 1. Extension points in the current verification chain

The chain today, in order of increasing integration depth:

1. **Per-atom obligation discharge** (`verification/executor.rs`
   `verify_inner`): Z3 answers sat/unsat/unknown per obligation under the
   phase contract. This is the innermost, hottest path — every atom,
   every run.
2. **Escalation lane**: obligations Z3 cannot decide become escalation
   candidates; a candidate bundle is exported, an external Lean proof is
   produced out-of-band, and the resulting certificate is kernel-audited
   and imported under `--allow-lean-verified` with the T2/T3 trust
   rules. *This is already a verifier-plugin-shaped integration* — with
   the plugin hardcoded to Lean.
3. **Certificate verification lane** (`verify-cert`): external evidence
   enters the system as certificates whose claims are re-verified
   against source correspondence and dependency freshness.
4. **mumei-agent C04 planner**: verification routing across backends
   one level up, outside this repository.

The natural plugin extension point is **(2)**, not (1): the escalation
lane already has the right shape (bundle out, evidence in, host-side
audit before acceptance), and plugging into (1) would put external code
on the critical path of every verification with no audit boundary.

## 2. Trusted-base boundary design

The verification-native principle: an external verifier's *claim* is
never evidence. Only evidence a small trusted checker inside mumei can
independently re-verify may influence verdicts. This partitions
external provers into three evidence classes:

| class | evidence form | usable as |
|---|---|---|
| kernel-checked proof objects (Lean, Coq, Isabelle) | proof terms re-checked by a small independent kernel | verdict-changing evidence (the Lean lane today) |
| proof-certificate formats for SMT (alethe/LFSC for cvc5, DRAT for SAT) | certificates re-checked by a trusted checker implementation | verdict-changing, *if and only if* a checker enters the trusted base — a significant cost |
| bare sat/unsat answers (most solvers' default output) | none — unverifiable claims | **never verdicts**; usable only as proof *search* hints internal to a run (e.g. lemma suggestions), with any resulting claim still proved by the trusted chain |

Design rule: the plugin contract should accept *evidence bundles*, not
answers. A plugin that can only emit answers is a heuristic oracle and
must not change any verdict, grade, or cache entry. This rule is what
keeps the trusted base constant as plugins proliferate: the trusted
base grows only when a new *checker* is added, never when a new prover
is.

## 3. Relationship to Lean escalation

Lean escalation is the prototype of exactly this design: the bundle
goes out, proof terms come back, the kernel (small, independent) is the
only trusted addition, and T2/T3 name the trust rules explicitly. Wave 5
should **generalize this lane rather than build a parallel one**:

- the candidate-bundle format is already prover-neutral in shape
  (obligations + context);
- the certificate/import lane is already kernel-audited;
- what is Lean-specific today is the bundle translation and the audit
  implementation, not the boundary.

The main difference for SMT-solver plugins: Lean proves mathematical
theorems whose objects are re-checkable terms, while SMT unsat results
need proof-format support (alethe/LFSC) that not all solvers emit, and
sat results are never positive evidence for verification anyway (a
counterexample *is* directly checkable by evaluation — sat-model
confirmation already exists in the machine-TV Int lane and is the model
for cheap host-side checking of negative claims).

## 4. Implementation scale estimate and recommended ordering

1. **Contract documentation (small, days)**: specify the escalation
   plugin contract — bundle schema, evidence forms per class, audit
   requirements, fail-closed rules. No code.
2. **Generalize the Lean lane into the hook (medium, ~1 week)**:
   refactor the escalation export/import path so the Lean translation
   is one registered backend of a generic escalation-hook interface.
   Behavioral identity must be pinned by the existing escalation tests;
   done right this is a no-verdict-change refactor (no POLICY bump) but
   it touches the trust-named T2/T3 paths and needs careful review.
3. **First non-Lean pilot (medium-large, 1–2 weeks)**: cvc5 with alethe
   proof output is the strongest candidate — but only after deciding
   whether an alethe checker enters the trusted base (large) or the
   pilot is limited to search hints (small but evidence-free). A
   cheaper pilot: sat-model confirmation of counterexamples from
   external solvers, which needs no new trusted checker.

Recommended order: 1 → 2, then decide 3 with real usage data. Step 2 is
the risk-bearing step; steps 1–2 alone deliver most of the architectural
value, because the boundary — not any individual prover — is the asset.

## What this analysis deliberately does not propose

- No plugin loading of executable code into the verifier process (the
  emitter-plugin ABI precedent does **not** transfer: verifier plugins
  must communicate by evidence files/streams, not in-process calls, or
  the audit boundary is unenforceable).
- No trust in solver-reported unsat without checkable proof objects.
- No change to verdict, cache-key, or POLICY structure at this stage.
