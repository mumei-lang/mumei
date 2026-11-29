# Execution log (Phase A, issue #1556)

Every completed `mumei verify` pass appends one entry to
`.mumei/execution-log.jsonl` — an append-only, hash-chained log of
verification executions.

## Entry format (`mumei.execution-log-entry/v1`)

```json
{
  "schema": "mumei.execution-log-entry/v1",
  "prev_chain_digest": "<digest of previous entry, or \"genesis\">",
  "input_digest": "sha256 of the input file bytes",
  "verdict_digest": "sha256 of the canonical outcome tally",
  "verifier_build": "mumei <version>+policy<N>",
  "declared_at": "producer-declared RFC3339 time — never witnessed",
  "chain_digest": "sha256 over every field above, in fixed order"
}
```

`chain_digest` commits to the entire preceding history through
`prev_chain_digest`, so removing, reordering, or rolling back executions
breaks the chain. Verify with:

```
mumei execution-log verify-chain [--log PATH] [--json]
```

Exit code is 0 for a valid chain, 1 for a broken chain, 2 for an unreadable
or malformed log. The machine-readable report schema is
`mumei.execution-log-chain/v1`.

## The witnessless limit — read this before relying on the chain

**This chain does not resist full-history forgery.** The producer can
always regenerate a complete fabricated history from scratch; nothing
external anchors the chain in time or identity. What the chain does:

- raises tampering cost from single-record edits to wholesale recomputation
- detects accidental corruption and partial tampering (a removed or
  reordered execution breaks every later link)
- establishes execution *ordering* — not absolute time. `declared_at` is a
  producer claim; ordering comes from the chain, not the clock

Closing the forgery gap needs external witnessing (RFC 3161 timestamps or
transparency-log anchoring), which is Phase C and deliberately out of
scope. Consumers must not treat a valid chain as proof that the history is
complete — only that it is internally consistent.

## Deliberate v1 limitations

- **Counts-level verdict granularity**: `verdict_digest` covers the outcome
  tally (exit code plus per-severity counts), not per-atom verdicts. Two
  runs with identical tallies share a verdict digest. Finer binding is
  Phase B evidence work.
- **Completed passes only**: input-error early exits (unreadable or
  unparseable input) do not reach the append point and are not logged.
- **Concurrency**: the append is a single `write` per line, so concurrent
  producers cannot interleave bytes inside an entry on POSIX, but their
  relative ordering is unspecified.
- **Best-effort**: a log write failure surfaces as a stderr note and never
  fails or alters verification. The log is substrate, not a gate.

## Design references

- Scoping analysis: mumei-demo `docs/analysis/2026-11-30-historical-execution-transparency.md`
- Ordering-over-time cut: issue #1556 — clock authenticity is structurally
  unsolvable without external trusted timestamping and is out of scope
