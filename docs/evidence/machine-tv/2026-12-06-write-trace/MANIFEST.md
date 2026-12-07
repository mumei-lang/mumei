# Machine-TV store write-trace evidence

These artifacts record the [test-only store write-trace oracle](../../../analysis/2026-12-06-machine-tv-store-write-trace-oracle.md) at pre-merge source commit `f964c1b483a22a7700e19ec847a628954a6ebf40`. The evidence publication commit follows that source commit.

Logs contain combined stdout and stderr, the command, toolchain versions, and the actual exit code. The replay JSON is derived from the passing test output; it is not a production Machine-TV result. No log was redacted or edited. Local `.gitattributes` disables checkout line-ending conversion. For gzip files, use `gzip -dc FILE` to recover the raw bytes; both raw and stored pins are in `manifest.json`.

| File | Status | Raw SHA-256 | Raw bytes | Command or generation recipe |
| --- | --- | --- | ---: | --- |
| [`machine-tv.log.gz`](machine-tv.log.gz) | `original` | `6826e2bd9210a627af7c1734d7cd3b3c59b6d68f1fe13e29ba0058d32ba7bcda` | 83354 | `cargo test -p mumei-emit-llvm --lib machine_tv -- --show-output` |
| [`clippy.log`](clippy.log) | `original` | `6325a081a8b848fba4028855aef0bed88ee39c1ff8b73de01280d7fdbe453eb4` | 872 | `cargo clippy --all-targets -- -D warnings` |
| [`store-write-trace-replay.json`](store-write-trace-replay.json) | `original` | `39ca249ba891bcdd704601fd8709ecd6066816f4218d5bd21df8a7eda07355a4` | 6513 | `Extract store_trace_replay JSON records from machine-tv.log and sort by case.` |

This evidence does not establish production store semantics, prove writability, or change admission.
