# Emission triple pinning: design analysis for the v0.7.2 artifact machine-TV defect

Analysis for mumei-lang/mumei#1614. Measured evidence is in mumei-demo#447.

## Problem

musl-built binaries emit native-bundle objects whose recorded target triple is the build host triple (`x86_64-alpine-linux-musl` in the published artifact). `validate_native_module` admits exactly `x86_64-pc-linux-gnu` / `x86_64-unknown-linux-gnu`, so every artifact-produced bundle fails machine-TV acceptance as `source_outside_profile` — 58/71 fixed-case pin diffs in the full bench.

## Key measurement driving the design

`program.o` emitted by the musl artifact and by a gnu source build for the same input is **byte-identical** (GO01-D02 fixed, compared sha256). The only differences are metadata: the IR `target triple` line and the bundle manifest fields. For the pure-i64 bounded profile — no libc calls, no external symbols — the libc component of the triple is codegen-inert.

## Options

**(a) Admit musl triple variants in validation.** Widens the acceptance surface to `*-linux-musl` objects. Sound in practice today (objects are byte-identical), but admits future divergence if LLVM ever lowers differently for musl targets, and the musl triple space is fragmented (`alpine-`, `unknown-`, `pc-` prefixes). The bounded profile is deliberately a tight evidence boundary; widening it weakens exactly the guarantee consumers pin on.

**(b) Pin the emission triple on x86_64-linux hosts (chosen).** Object emission uses the canonical `x86_64-pc-linux-gnu` regardless of build-host libc. Zero codegen impact (proven byte-identical), makes bundle evidence platform-deterministic — aligned with the reproducible native-bundle direction (#1607) — and removes even the existing gnu-host variance (`pc-` vs `unknown-` across distros). Scope is limited to x86_64-linux; other platforms keep host triples because the bounded profile is linux-x86_64-scoped and real-executable cross-compile correctness depends on host targeting there.

## Verdict / policy impact

No verifier-semantics change on already-correct platforms: gnu-host behavior is unchanged except the triple string is now canonical rather than distro-dependent (both forms were already admitted). Artifact-consumer machine-TV outcomes change from wrong `source_outside_profile` back to correct verdicts — a repair of misclassified evidence, not a semantic change. Judged as **no POLICY bump required**; flagged for reviewer disagreement.

## Corpus-wide verification

- Unit: `emission_triple` pinned constant on linux-x86_64.
- Regression: full machine-TV bench on gnu host must remain zero-diff against committed pins (the pin is a no-op there except canonicalization, and Ubuntu's default already is the pinned triple).
- Existing tightness tests preserved: `validate_native_main` still rejects musl-triple IR snapshots, keeping the admission boundary narrow by design.
