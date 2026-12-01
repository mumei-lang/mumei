# Verifier Plugin Contract

Status: contract design (step 1 of the Wave 5 scoping in
`docs/analysis/2026-11-30-verifier-plugin-scoping.md`), now partly
implemented. Step 2 (the escalation backend generalization) implemented
the registry, the bundle schema versioning, and the evidence dual-write;
chapter 9 documents the invocation contract as implemented. This document
is normative for any future verifier plugin integration; chapters 2 and 5
are the binding core.

Conventions: "must" is a hard requirement — an integration violating it is
not a verifier plugin under this contract. "Host" is the mumei verification
chain. "Plugin" is any external prover, checker, or oracle process.

## 1. Purpose and scope

This contract specifies how external provers may participate in the mumei
verification chain without weakening its verification-native guarantee: *no
verdict, grade, cache entry, or acceptance decision may rest on a claim the
host cannot independently re-verify*.

Out of scope and unchanged by this contract: verdict semantics, proof
grades, `VERIFIER_POLICY_VERSION` structure, cache-key composition, the
per-atom Z3 pipeline. A plugin integration that needs to change any of
those is a separate design project, not a plugin.

## 2. Evidence classes (formal specification)

Every artifact a plugin produces belongs to exactly one evidence class.
The class determines what the host may do with it. An artifact that does
not parse as its claimed class is class O noise at best and must never be
treated as its claimed class.

### 2.1 Class K — kernel-checked proof objects

**Form.** A proof artifact in a formal system whose inference rules are
small enough to implement in a kernel of order thousands of lines —
currently: Lean 4 proof terms, and structurally equivalent systems (Coq
proof terms, Isabelle proof objects) if ever adopted.

**Checker requirements.** The re-checking kernel must:

1. be independent of the prover that produced the artifact — no code or
   trust shared with the proof-search process;
2. be small enough to audit as a whole, and be named, with its version
   pinned, in the trust rules of every certificate lane that accepts the
   evidence (the T2/T3 pattern: kernel-axiom allowlists, failed audits
   named, never silent);
3. run inside the host trust boundary: the kernel's verdict is the host's
   verdict, so the kernel itself is part of the trusted base;
4. reject — never repair, never guess — any artifact that does not check.

**May influence.** Verdicts, proof grades, certificate acceptance, cache
entries — through the host's existing audit lanes only. Class K evidence
is the strongest form a plugin can produce.

### 2.2 Class C — proof-certificate formats for decision procedures

**Form.** Machine-checkable certificates of solver results in a
standardized format: alethe or LFSC for SMT (cvc5), DRAT/LRAT for SAT
solvers, or a future format of equal rigor. The certificate must cover the
*entire* derivation — a certificate with unchecked `trust` or `sorry`
steps is not class C.

**Checker requirements.** Identical in kind to 2.1: the certificate checker
must be independent, small, pinned, inside the trusted base, and
fail-closed. Because such checkers are substantial software, adopting
class C evidence means **growing the trusted base by one checker**, which
requires the explicit trust-rule documentation of chapter 5 and is never a
side effect of adding a prover.

**May influence.** Same as class K, but only after the checker adoption is
complete and documented. Before that, class C artifacts are class O.

### 2.3 Class O — oracle answers

**Form.** Bare solver answers (`sat`/`unsat`/`unknown`, models, timings)
without checkable derivations. This is the default output of essentially
every solver.

**May never influence.** Any verdict, grade, certificate acceptance, or
cache entry. An integration that lets class O evidence change a verdict is
unsound by construction, regardless of the oracle's reputation.

**May influence.** Proof *search* internal to a single run, under exactly
one condition: every claim the search produces is still proved or refuted
by the trusted chain before it has any effect. Legitimate uses:

- lemma or invariant *candidates* suggested by an oracle, each verified by
  the host's own solver chain before adoption;
- counterexample *candidates* confirmed by direct evaluation — the
  sat-model confirmation pattern already used in the machine-TV Int lane,
  where the returned model must simplify every original assertion to
  literal true before it is accepted;
- search guidance (branching priorities, timeout allocation) that leaves
  no trace in the evidence.

An oracle answer that cannot be re-expressed as a host-checkable claim is
not even a hint; it is noise.

## 3. Escalation bundle schema

The bundle is the only input a plugin ever receives. It must be:

1. **Self-contained**: every obligation with the full logical context
   needed to decide it — declarations, sorts, background axioms — such
   that a reader with no access to the host repository can interpret it.
2. **Prover-neutral**: no field may be specific to one prover's input
   format; translations live behind the bundle, never inside it.
3. **Versioned**: a `bundle_format_version` field, semver-ish, where the
   major version increments on any change to the meaning of existing
   fields. Consumers must reject versions they do not know — fail-closed,
   never best-effort.
4. **Obligation-kind extensible**: obligations are tagged with a kind
   field. Version 1 kinds are source-verification obligations (the Lean
   lane's current content). Future kinds — machine translation-validation
   pairs (source model, LLVM IR, machine code), machine-TV subqueries,
   non-source obligations — are added as *new kinds*, never by
   overloading existing ones. Unknown kinds must be skipped with a named
   diagnostic, never guessed. Kind additions are minor-version bumps;
   reinterpreting an existing kind is a major-version bump.
5. **Provenance-carrying**: each obligation carries enough identity
   (content hashes, not file paths) for the host to bind returned evidence
   back to the exact obligation it proves. Evidence that does not name
   its obligation's provenance hash is not evidence.

## 4. Plugin communication boundary

1. Plugins communicate **exclusively by evidence files or byte streams**.
   No in-process loading, no shared memory, no ABI — the emitter-plugin
   precedent deliberately does not transfer. Rationale: the audit boundary
   must be a point where every byte the plugin contributes can be
   inspected, logged, bounded, and rejected; an in-process boundary has no
   such point.
2. Every invocation carries resource bounds: wall-clock timeout, output
   size cap, process isolation at least equal to the host's existing
   sandboxing. Exceeding any bound is failure, not a skipped check.
3. Every failure mode is fail-closed: malformed bundle output, timeout,
   crash, missing provenance, unparseable evidence — all reduce to "no
   evidence", never to a default answer in either direction.

## 5. Trusted-base invariants (binding core)

**Invariant T1.** The trusted base grows only when a *checker* is added
to it — a kernel (2.1) or certificate checker (2.2) — never when a prover
is added. Provers are untrusted by construction and cost the trusted base
nothing.

**Invariant T2.** Every checker in the trusted base is named with its
version, its trust rules (axiom allowlists, what a failed audit means),
and its failure behavior, in the same document that names the evidence
lane accepting its output. Silent acceptance is a verification bug of the
highest severity.

**Invariant T3.** No plugin artifact may bypass a host audit lane. The
path from plugin output to verdict influence always passes through
re-verification the host controls end to end.

**Invariant T4.** Class O activity leaves no evidence trace. If a run's
verdicts would differ without the oracle, and that difference is not
fully explained by host-checkable evidence, the integration is unsound
even if every individual verdict happens to be correct.

**Enforcement consequence.** These invariants are testable: an integration
test must be able to substitute a malicious or garbage-producing plugin
and observe zero verdict influence beyond what host-checkable evidence
justifies. An integration that cannot pass this substitution test does not
satisfy the contract.

## 6. Verdict, cache, and policy non-variance

A plugin integration must not alter: the meaning of any verdict or grade;
the cache-key composition (a verdict cached from class K evidence is a
verdict of the trusted chain, because the checker is trusted — the prover
identity is not part of the key); the POLICY bump rules. If a plugin
changes *which* obligations get discharged, that is already covered by the
existing policy-version rules for verification behavior changes, not by
anything plugin-specific.

## 7. Conformance mapping: the existing Lean lane

The current Lean escalation lane is the reference instance of this
contract. The mapping certifies that the contract is implementable —
every clause has a working example:

| contract clause | Lean lane instance |
|---|---|
| class K evidence (2.1) | Lean 4 proof terms re-checked by the pinned kernel; kernel-axiom allowlist (`propext` etc.) per T2 of `VERIFICATION_NATIVE.md` |
| bundle schema (3) | escalation candidate bundle: obligations plus context, exported prover-neutrally before Lean translation |
| provenance (3.5) | content-hash binding of certificates to source correspondence and dependency freshness in `verify-cert` |
| evidence-file boundary (4) | out-of-band proof production; certificates re-enter only as auditable artifacts |
| trusted-base invariants (5) | T2/T3 trust rules already named in `VERIFICATION_NATIVE.md`; the kernel is the only trusted addition, the proof search is untrusted |
| class O separation (2.3) | proof *search* (including any AI-assisted lemma search) is outside the evidence path entirely |

Deviations the contract tightening implied for the Lean lane, resolved
in step 2: obligation-kind tagging and bundle schema versioning are now
explicit (`obligation_kind` per candidate, `bundle_schema_version` on the
bundle; schema version 2), and the malicious-plugin substitution test of
invariant T4 exists as the certificate-forgery substitution matrix
(`tests/test_proof_cert_tamper.rs`).

## 8. Invocation contract (implemented in step 2)

This chapter documents the implemented invocation contract every
registered escalation backend satisfies. The normative shape is the
`EscalationBackend` descriptor in `mumei-core/src/escalation.rs`; a
backend is added by registering a descriptor, never by editing the
generic driver.

1. **Registration.** Backends are a compiled-in static registry
   (`escalation_backends()`). There is no dynamic discovery: an
   unregistered prover cannot be reached by the host at all. The
   descriptor names: backend id, evidence class (chapter 2), discovery
   env var and sibling-directory fallback, bridge script path relative
   to the backend repository, interpreter, the freshness pins
   (`translator_version`, `bridge_lemma_hash`), and the verdict marker
   the backend's evidence may produce.
2. **Discovery.** The host resolves the bridge in order: the backend's
   env var (for Lean: `MUMEI_LEAN_PATH`), then a sibling checkout of the
   host repository. A configured-but-missing script is a hard error;
   absence of both paths means the backend is unavailable and its lane
   is inert — never a verdict influence either way.
3. **Invocation.** The host invokes the bridge as a subprocess:
   `<interpreter> <bridge.py> --escalation-bundle <path> --lean-cert-out
   <path> --out-dir <dir>`, with the backend repository as working
   directory. Input is exactly the escalation bundle file (chapter 3) —
   self-contained, prover-neutral, provenance-carrying. Output is
   exactly one evidence file. No other channel exists (chapter 4).
4. **Evidence admission.** Returned evidence is applied only when every
   freshness gate passes: the candidate's `translator_version` and
   `bridge_lemma_hash` must match the backend's current pins, the
   evidence status must be the backend's verdict marker, and the
   backend-specific audit hook (for Lean: the kernel-axiom audit) must
   pass. Failed gates leave the verdict untouched — but the evidence is
   still recorded under the generic per-backend key
   (`escalation_evidence`) as provenance, dual-written with the legacy
   backend-named fields. Recording is unconditional; application is
   gated.
5. **Evidence shape.** Per-backend evidence lives in
   `escalation_evidence[<backend-id>]` on both atoms and candidates.
   Consumers iterate evidence without knowing backend names; the legacy
   fields remain authoritative for freshness in this step, so existing
   certificates stay valid unchanged.
6. **Failure modes.** Any subprocess failure — non-zero exit, missing or
   unparseable evidence, timeout — reduces to "no evidence" (chapter
   4.3). The run's verdicts are then exactly what the host chain alone
   produces.

## 9. Non-goals

- No WASM or in-process plugin execution.
- No answer-trusting plugins under any flag, even opt-in — an opt-in
  trust flag is still a trusted-base violation.
- No universal IR for verification; the bundle is obligation-level, not a
  program representation.
