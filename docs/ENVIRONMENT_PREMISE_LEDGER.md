# Environment premise ledger

The [v1 schema](../schema/environment-premise-ledger.schema.json) records
which environment conditions evidence depends on, who can break each
condition, and what conclusions must be revisited if it stops holding.
The [sample ledger](../tests/fixtures/environment-premise-ledger.json) shows
the difference between an assumed condition and one tested on fixed cases.

`assumed` means no check is recorded, `tested` means selected cases were
checked, and `measured` means an observation was taken within the stated
scope. `expired` marks a stale check, whereas `invalidated` marks a condition
known not to hold. None of these labels is a proof. The ledger records the
impact of invalidation; the validator does not infer expiration, rerun
checks, verify evidence artifacts, or change verification verdicts.

A scenario may declare `environment_premise_ids` as a list of exact,
case-sensitive IDs from a single ledger. IDs must be unique within that
ledger; a ledger with no premises is valid and cannot satisfy a nonempty
reference list.

The validator uses Python and `jsonschema`. Validate just the sample or
include a scenario to also check its references:

```sh
python3 scripts/validate_environment_premise_ledger.py \
  tests/fixtures/environment-premise-ledger.json

python3 scripts/validate_environment_premise_ledger.py \
  tests/fixtures/environment-premise-ledger.json --scenario path/to/scenario.json
```
