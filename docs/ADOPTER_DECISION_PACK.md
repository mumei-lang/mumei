---
layout: default
title: "Mumei Adopter Decision Pack"
description: "Decide whether to pilot Mumei, what it costs, and what the evidence can establish."
---

# Mumei adopter decision pack

**Start with one deterministic function and one human-owned contract.** Use the
[adopter rendering profile](ASSURANCE_RENDERING.md#rendering-profiles) to decide
whether the evidence is useful enough to keep a CI lane. Do not use it to
approve a system.

## Good first uses

- **[Scalar/contract beachhead](BEACHHEAD_PROFILE.md).** Start with arithmetic
  bounds, validators, or a local decision guard with explicit inputs. You get
  proof or refutation of a reviewed `.mm` contract within the modeled domain
  and arithmetic semantics. This does not cover distributed protocol design,
  concurrency, or liveness verification. Keep TLA+/Quint for system-level models.
- **Audit AI-generated code against independently reviewed intent.** You get
  findings to triage and a way to check a supported `.mm` body or projection
  against that intent. LLM hypotheses are not defect evidence. A proof of the
  projection is not whole-host-program proof for foreign code.
- **Collect migration evidence for one existing function.** You get
  source-contract evidence for the candidate `.mm` implementation and separate
  records for correspondence and runtime observations. This does not establish
  automatic equivalence to the original function, validate unmodeled I/O or FFI,
  or grant production approval.

## Cost and ownership

- **Toolchain:** Pin a [Mumei CLI release](CLI.md#installation) for developers
  and CI. A source build needs Rust, LLVM 17 and Z3. Core verification needs no
  LLM or Lean. Add `mumei-agent` only if you need extraction or audit.
- **CI lane:** Start report-only for one module alongside existing tests. Pin
  the verification mode and solver budget. Retain the report, certificate and
  Claim Book. Track run time and triage effort before making a reviewed
  contract blocking. See the [adoption guide](ADOPTION_GUIDE.md) for rollout
  options.
- **Human review:** Assign a contract owner. Review intent, domain, arithmetic
  semantics, and trust assumptions before baselining. Reopen review on
  counterexamples, weak or overstrict contracts, signature or assumption
  changes, and unresolved or stale evidence. Refresh on input or toolchain
  drift. Review host correspondence separately.

## What the evidence says

- **Canonical:** [Assurance Matrix v1](ASSURANCE_MATRIX.md) owns the states,
  scope, assumptions, and trusted base. Keep every row and all 11 `by_state`
  counts, including zeros. These are **row counts**, not atom counts, a score,
  or a pass rate. A `deductively_established` row records a source-contract
  discharge only within its semantic profile; it is not a fresh recheck or a
  runtime guarantee. Keep bounded correspondence, failed checks, contradicting
  observations, and weak controls visible rather than rolling them into a verdict.
- **Gaps to act on:** None of these states means success or defect absence.
  - `unknown`: Undecided. Review the budget or encoding and recheck.
  - `unsupported`: Outside the supported fragment. Narrow or defer.
  - `stale`: Inputs drifted. Refresh the evidence.
  - `unchecked`: Evidence or checks are missing. Name the missing stage,
    including any unchecked host/projection correspondence.
- **Measured, not proven:** The pinned [Lane D pilot results](BEACHHEAD_PROFILE.md#measurement-anchor-lane-d)
  report **0/6** original-source audit matches. On **4 in-profile** paired
  `.mm` projections (**2 out of profile**), intent-derived contracts
  discriminated **1/4** in the primary check; **3/4** were overstrict.
  Hand-written contracts discriminated **4/4**. Host/projection correspondence
  remained unchecked; this small cohort does not establish general detection
  performance. Use the [field-effectiveness classifications](ASSURANCE_RENDERING.md#field-effectiveness-classifications)
  separately from matrix states. Keep both denominators, exclusions, human
  edits, and verification time visible. Tests, observations and measurements
  do not become proofs.

## 10-minute pilot (after installing the CLI)

- [ ] **0–2 min:** Pick one small scalar function, its intended domain, and a
  known-good and known-bad behavior. Name the owner and what's out of scope.
- [ ] **2–5 min:** In a scratch directory, write `pilot.mm` with one reviewed
  contract (e.g., for `0 <= n < 100`, increment must return `n + 1`).
  Run:

  ```sh
  mumei verify pilot.mm --json --proof-cert --output pilot.proof.json
  mumei claims pilot.mm --cert pilot.proof.json --format both --out-dir reports
  ```

  Try returning `n` in a separate copy. Verify that it refutes the contract.
- [ ] **5–8 min:** Have a reviewer run
  `mumei verify-cert pilot.proof.json pilot.mm --strict` on the pinned inputs
  with the intended policy. Inspect the matrix's gap counts and scope. This
  certificate recheck does not close host/projection correspondence.
- [ ] **8–10 min:** Record time, edits, unresolved gaps, and an owner. Keep a
  report-only CI lane if the contract expresses useful intent and distinguishes
  the two behaviors. Otherwise, narrow the scope or defer.
