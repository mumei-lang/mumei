# Machine-TV Canonicalization Cohort Scan: machine-checked aggregation over the pinned natural cohort

- **Date:** 2026-12-12
- **Inputs:** the pinned, immutable F0-A0 measurement evidence set
  `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/` and its F0
  predecessor `docs/evidence/machine-tv/2026-12-10-f0-qword-store/`
- **Output artifact:** `docs/evidence/machine-tv/canonicalization-cohort-scan/canonicalization-cohort-scan.v1.json`
  (schema `mumei.machine-tv-canonicalization-cohort-scan/v1`)
- **Machinery:** `scripts/machine_tv_canonicalization_scan.py` (scan/validate/scan-objdump),
  `tests/test_machine_tv_canonicalization_scan.py`
- **Relationship to prior reports:** this scan recomputes, machine-checks and
  pins numbers already reported in prose in
  [`2026-12-11-machine-tv-f0a0-production-admission-measurement.md`](2026-12-11-machine-tv-f0a0-production-admission-measurement.md)
  section 4. It re-runs nothing: no benchmark, no verifier, no solver. It reads
  only committed bytes.

## 1. What this adds

The F0-A0 measurement report states its production-admission provenance table
in prose. This scan turns that surface into a deterministic machine artifact
with strict fail-closed validation:

1. **Digest-pinned inputs.** Every input artifact is verified byte-for-byte
   against the measurement manifest's own sha256 pins before any number is
   read; tampering, missing files, symlinks, unsafe paths and malformed
   manifests fail closed.
2. **Population honesty.** The cohort population is derived from the pinned
   `machine_tv_bench.json` (fixed-side `accepted` cases) — never selected
   after outcomes. The independent-semantics case set must equal it exactly;
   missing, extra, duplicate or injected cases fail closed.
3. **Per-case cross-checks.** Each case's `production_admission` block is
   schema-pinned (schema version, scope, count-semantics pins), internally
   recounted (grouped rows and operation attributions must agree with the
   count fields), and required to agree exactly between advisory and required
   modes. Every case must carry the pinned conservative-fallback provenance
   (`direct_exact_ast: unchanged_by_fallback_provenance`,
   `memory_loads: opaque_to_canonicalized_fallback`,
   `memory_source_arithmetic: not_canonicalized`).
4. **Predecessor invariance.** The scan mechanizes the conservative-fallback
   negative evidence: the surface the F0 and F0-A0 measurements share
   (case-id sets, per-case exit codes, mismatches, summary instruction and
   family counts) must be identical. `production_admission` is explicitly not
   compared because it is absent from the predecessor schema; the artifact
   says so itself.
5. **Positive control.** The pinned synthetic fixture is recounted from its
   own rows: it must fire canonicalization (4/4 rows), so a zero-firing
   natural cohort cannot be confused with an inert implementation.
6. **Generalized lexical scanner.** `scan-objdump` generalizes the one-off
   read-only immediate-operand scan from the F0-A0 report into a reusable
   strictly-lexical scanner over objdump AT&T text. Its positive control is
   the committed disassembly of the synthetic-positive fixture bytes
   (`tests/fixtures/machine-tv/synthetic_positive_f0a0.objdump.txt`), where it
   must detect exactly the `add $0x0,%rdi` at offset 3.

## 2. Results over the pinned inputs

| quantity | value |
|---|---:|
| cohort cases (fixed-side accepted) | 58 |
| F0-A0 canonicalized firing cases | **0** |
| grouped admission rows total | 8 |
| direct exact-AST rows | 8 |
| canonicalized rows | **0** |
| zero-right rewrites (`bvadd` / `bvsub`) | 0 / 0 |
| completed-path store admissions | 40 |
| distinct static store sites | 8 |
| advisory/required per-case agreement | exact, all 58 cases |
| synthetic positive control canonicalized rows | 4 (fires) |
| predecessor invariance (F0 vs F0-A0 shared surface) | holds, zero problems |

These numbers reproduce the measurement report's prose table exactly. They are
counts over the pinned cohort only: no correctness claim, no general semantic
equivalence claim, no defect-absence claim, no production acceptance claim,
and no claim that compiler-generated natural code will use the
canonicalization fragment.

## 3. Lexical scan boundary, exactly

The natural-cohort `program.o` object bytes are **not committed** in this
repository (the bench harness retains them only on the measurer's machine), so
the generalized lexical scanner cannot be applied to the natural cohort
offline today. The scan artifact records this in its boundary statements. The
scanner is validated instead against positive/negative synthetic disassembly
fixtures. Applying it to a future digest-pinned object corpus is additive
scanning work; the semantic `production_admission` provenance remains the
authoritative canonicalization-count source regardless, because lexical hits
say nothing about whether a register is an F0 store-base candidate.

## 4. Reproduction and validation

```bash
python3 scripts/machine_tv_canonicalization_scan.py scan            # byte-identical regeneration
python3 scripts/machine_tv_canonicalization_scan.py validate docs/evidence/machine-tv/canonicalization-cohort-scan/canonicalization-cohort-scan.v1.json
python3 -m pytest tests/test_machine_tv_canonicalization_scan.py -q
```

Validation is fail-closed: strict JSON (duplicate keys and non-finite
constants rejected), exact schema and boundary statements, byte-identity
against deterministic recomputation over the pinned inputs, digest binding,
and all per-case/per-mode cross-checks above. Mutation tests cover tampered
digests, dropped/injected cases, mode divergence, fallback-provenance
mutation, schema mutation, count inconsistency, and injected canonical firing
(which must surface in the aggregate).

## 5. Digest pins

Every artifact this report derives numbers from, sha256 + bytes:

| artifact | bytes | sha256 |
|---|---:|---|
| `docs/evidence/machine-tv/canonicalization-cohort-scan/canonicalization-cohort-scan.v1.json` | 33381 | `6db2ae5a9df731356aa576b7b599fc03fb4d96f8a2049d313b87a438ba29e65e` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/f0a0_independent_semantics.json` | 1483811 | `df72a9c69de3da86479d1d62e91e232b7814cc2a08ec210f592038a6971f32b8` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/machine_tv_bench.json` | 142310 | `d4bdbda4577ee27560faac73b6a5d93a710d9f3484072dc6606ac0a6368eb8fe` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/synthetic_positive_f0a0.json` | 1492 | `954e0a8d8c5e864d5dac59edbb1fe729eca012e633649a76f7dbde57ba33df1e` |
| `docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/manifest.json` | 4750 | `9c579e87cd31e14b1f8d4e46bb9ceb1bf50eebb5865d4b154e63f4d1344c8161` |
| `docs/evidence/machine-tv/2026-12-10-f0-qword-store/f0_independent_semantics.json` | 1339977 | `d052a02e9f5f21fdd788ccf6e60ab570dc1bd50045d70108d71e8fe7fed9860e` |
| `docs/evidence/machine-tv/2026-12-10-f0-qword-store/machine_tv_bench.json` | 142328 | `e160ebd82953b042000491479b855dfb4746f492ca8977614598af2f46e1789b` |
| `docs/evidence/machine-tv/2026-12-10-f0-qword-store/manifest.json` | 3319 | `55109d563be888417946e7d343c7d2bce9ea9fc31350bac7c5651e39f5af827c` |
| `tests/fixtures/machine-tv/synthetic_positive_f0a0.objdump.txt` | 346 | `c68d9a8a9dd8654f03eb827406124f25c576bd6dbdb863ec3a0f9954e56eba36` |

## 6. Non-claims

This scan does not establish or claim correctness, general semantic
equivalence, absence of defects, production acceptance, that natural compiler
output will use the canonicalization fragment, or that the lexical scan is
semantic evidence. The input measurements' own non-claims continue to apply
in full.

## 7. Binding limitations

The current evidence set binds the independent-semantics document to the
pinned bench bytes (`machine_tv_bench_sha256`) and to the measured binary
(`mumei_binary_sha256` == manifest `measured_implementation.binary_sha256`,
exact shape enforced). The predecessor evidence set's manifest schema carries
only `measured_implementation_commit` — no binary digest field exists — so
the predecessor binary digest is **not** bound by its own evidence set. The
scan validates the bench-bytes binding on both paths but cannot bind the
predecessor binary; this is recorded in the artifact boundary statement
`predecessor_binary_digest_is_not_bound_by_the_predecessor_manifest_schema`.
Predecessor comparison invariance therefore covers the shared measurement
surface only, exactly as documented in section 3.
