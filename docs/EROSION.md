# Contract Erosion

`mumei erosion` compares the contracts of a candidate `.mm` file with a
baseline version. It reports when a candidate has weakened a baseline
precondition or postcondition, while distinguishing equivalent, stronger, and
refined contracts. Trusted baseline atoms are included because their declared
contracts still describe the obligations being compared. Implementation
methods are reported by qualified name.

The candidate is loaded for comparison, while the baseline is parsed without
resolving its imports. Before accepting a matched candidate, erosion checks
its specification for contradictions, even when the contract text is
unchanged. Only confirmed unsatisfiability of a precondition or postcondition
adds a spec-validation erosion finding. After those checks, unchanged
contract text is preserved directly; whitespace normalization keeps token
boundaries.
Other contracts are compared in both directions. Changes to clause modes,
callback contracts, or effect-state contracts are reported as inconclusive
rather than assumed equivalent. The command is read-only and does not write
cache or report files.

## Usage

```bash
mumei erosion candidate.mm --baseline baseline.mm
mumei erosion candidate.mm --baseline baseline.mm --format json
mumei erosion candidate.mm --baseline baseline.mm --format markdown > erosion.md
```

The default, `--format text`, prints a short summary, every eroded finding,
and the names of newly added atoms. `--format json` writes the complete
report to standard output; the existing `--json` flag is equivalent and
takes precedence over `--format` if both are given.

`--format markdown` writes a self-contained PR review comment to standard
output. It shows the gate result, one row per finding (including passing
findings), next checks and counterexamples when available, and the added
atoms. It does not post to a PR or change the command's exit status.

Use `--enable-vacuity-check` to also run mutation-based vacuity checks on
matched candidate atoms, excluding `trusted` and unmonomorphized generic
bodies. A surviving mutant fails the gate. Unsatisfiable contracts are
checked with or without this flag. A pass is not a proof of implementation
correctness or of non-vacuity (for example, an atom may have no mutations to
test).

## GitHub Actions example

Copy [the contract erosion workflow template](../templates/github-actions/contract-erosion.yml)
to `.github/workflows/contract-erosion.yml`. Set `CONTRACT_FILE` to a
repository-relative `.mm` file that exists on the base branch, and pin
`MUMEI_VERSION` to an available release with Markdown support (v0.7.6 or later).
For multiple files, add a comparison job per path or use a job matrix.

The template compares the file at the exact PR head and base commits, runs
mutation-based vacuity checks, and appends the Markdown to the Actions job
summary before returning the erosion command's exit code. A failure stays
red even though the report is published. It runs on `pull_request` with
read-only repository access and does not build Mumei from the PR or post a
comment. To gate merging, make the erosion job a required status check.
Because `pull_request` uses the PR branch's workflow file, also protect
`.github/workflows/` with required code-owner reviews (via `CODEOWNERS`) or a
repository ruleset. Otherwise a PR author could edit the workflow to bypass
the check.

## Statuses

Each baseline atom has a primary status and a list of findings:

| Status | Meaning |
|---|---|
| `preserved` | The contract text is unchanged or both contract directions are proven. |
| `strengthened` | The candidate contract is stronger than the baseline. |
| `refined` | The candidate refines the baseline, but the reverse implication could not be decided. |
| `pre_weakened` | The candidate requires more than the baseline. |
| `post_weakened` | The candidate does not establish a baseline postcondition. |
| `missing` | No matching candidate atom exists. |
| `signature_mismatch` | A matching atom has an incompatible signature or an ambiguous name. |
| `trust_added` | The candidate marks a baseline atom as trusted. |
| `effects_widened` | The candidate adds an effect outside the baseline allowance or drops a forbidden effect. |
| `decreases_removed` | The candidate drops the baseline's termination measure. |
| `decreases_relaxed` | The candidate changes the baseline's termination measure, and erosion cannot establish that the change is no weaker. |
| `requires_unsat` | The candidate precondition is unsatisfiable. |
| `ensures_unsat` | The candidate postcondition is unsatisfiable under its precondition. |
| `vacuous` | With mutation checking enabled, at least one candidate body mutation still verifies. |
| `inconclusive` | Refinement is undecidable, or clause modes, callback contracts, or effect-state contracts differ. |

All statuses except `preserved`, `strengthened`, and `refined` are erosion
statuses and make the report fail. Differences in `clause_modes`, callback contract fields
(`fn_contract_requires` and `fn_contract_ensures`), or the `effect_pre` and
`effect_post` maps are reported as `inconclusive`. `strengthened` and `refined`
are informational and do not fail the report. For a compatible match, the
command checks trust, effects, termination, spec health, and requires/ensures
refinement independently, in that order. A successful refinement finding does
not override an erosion finding from another check. Missing, ambiguous, or
incompatible atoms get only the matching or signature finding. Candidate atoms
that have no baseline match are listed in `added` and do not affect the result.

Termination measures are compared as text after whitespace normalization.
Changing an existing measure fails closed; the command does not try to prove
that the new measure is equivalent or stronger. Adding a measure where the
baseline has none does not fail the gate.

Positive effects may be narrowed to a sub-effect or to a leaf included by a
composite effect. Effect parameters must still match. When no hierarchy can be
resolved, effect names require an exact match. Adding a negative (forbidden)
effect is narrowing; dropping a baseline negative effect is erosion.

## Inconclusive reasons

Every new `inconclusive` finding includes a stable `reason_code` and a
human-readable `next_check`. Text output shows the code in brackets and the
guidance after `next:`. The code is for automation; use the detail and guidance
when deciding what to inspect.

| `reason_code` | When emitted |
|---|---|
| `quantifier_diff` | The extracted quantified clauses differ. |
| `clause_mode_changed` | Clause modes differ, other than the caller-ensures case below. |
| `caller_ensures_changed` | A mode edit changes the guarantees visible to callers even though the ensures text is unchanged. |
| `callback_contract_changed` | A callback's requires or ensures contract changed. |
| `effect_state_changed` | An `effect_pre` or `effect_post` contract changed. |
| `parameter_contract_lowering` | A parameter type refinement or struct invariant could not be encoded. |
| `unsupported_clause` | An implication clause was skipped or could not be encoded. |
| `solver_unknown` | Z3 returned unknown, including when the solver timed out. |

`refined` still means forward refinement succeeded but the reverse check was
inconclusive. Its detail explains the reverse check; it does not include the
two structured fields and is not an erosion status.

## Exit codes

| Code | Meaning |
|---:|---|
| `0` | No erosion was found. |
| `1` | At least one baseline atom has an erosion status (including candidate spec-health failures). |
| `4` | An input could not be read or parsed, or the candidate could not be loaded. |

## JSON schema

The report uses schema `mumei.erosion-report/v1`. The status values listed
above apply to `atoms[].status`, `atoms[].findings[].status`, and the keys of
`totals.by_status`:

```json
{
  "schema": "mumei.erosion-report/v1",
  "baseline": "baseline.mm",
  "candidate": "candidate.mm",
  "baseline_sha256": "47f4a8851e982b9f9127169c73760b2cabffff41b60351e11f9a2c202ff46882",
  "candidate_sha256": "a7100359a3f71bc6b9db800552f0df6dabb0e56b0a3a233fcf517855e2324569",
  "status": "fail",
  "atoms": [
    {
      "name": "clamp",
      "status": "post_weakened",
      "detail": "implementation ensures do not establish the charter postcondition",
      "counterexample": {
        "requested": "2",
        "max_dose": "1",
        "result": "2"
      },
      "matched_candidate": "clamp",
      "findings": [
        {
          "status": "post_weakened",
          "detail": "implementation ensures do not establish the charter postcondition",
          "counterexample": {
            "requested": "2",
            "max_dose": "1",
            "result": "2"
          }
        }
      ]
    }
  ],
  "added": [],
  "totals": {
    "checked": 1,
    "eroded": 1,
    "by_status": {
      "post_weakened": 1
    }
  }
}
```

`baseline_sha256` and `candidate_sha256` are lowercase, 64-character hex
SHA-256 digests of the exact input file bytes read by the CLI, including
whitespace, line endings, and any encoding marker. Older reports and reports
built directly from parsed items may omit them.

To independently check a report, compare these fields with SHA-256 hashes of
the received files (for example, `sha256sum baseline.mm candidate.mm`), then
rerun `mumei erosion candidate.mm --baseline baseline.mm --json` with the same
Core version, comparison flags (including `--enable-vacuity-check` if used), and
candidate import environment. The digests bind the two files, not transitive
imports or solver configuration; matching digests alone do not verify a
reported verdict.

`atoms` follow baseline source order. Each atom's top-level `status`,
`detail`, and optional `counterexample`, `reason_code`, and `next_check`
mirror its first eroded finding, or
the refinement finding when no check found erosion. Each finding includes
`counterexample` only when available; atoms likewise omit unavailable
`matched_candidate`. `added` is sorted. `totals.eroded` counts atoms, not
findings, and `totals.by_status` counts each atom once by its primary status.

## Example

Given a baseline:

```mumei
trusted atom clamp(requested: i64, max_dose: i64) -> i64
    requires: requested >= 0 && max_dose >= 0;
    ensures: result >= 0 && result <= max_dose && result <= requested;
    body: 0;
```

and a candidate that drops `result <= max_dose`, compare them with:

```bash
mumei erosion candidate.mm --baseline baseline.mm --json
```

The report marks `clamp` as `post_weakened`, includes a counterexample when
available, and exits with code `1`.
