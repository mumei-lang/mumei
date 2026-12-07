# observation_command flake root cause and hardening (issue #1530)

Date: 2026-12-02.

## Symptom

`observation_command_resolves_a_relative_executable` failed once under the
parallel pre-commit harness with `SpawnFailed`, while passing in isolation.

## Root cause analysis

The observation helpers spawned each probe executable exactly once and
**discarded the underlying `io::Error`** (`map_err(|_| SpawnFailed)`), so the
failure was undiagnosable after the fact. No test in the tree mutates the
process working directory (`set_current_dir` does not appear anywhere), and
all fixture paths are absolute, ruling out the cwd-race hypothesis in the
issue.

The remaining explanation matching "fails only under the parallel harness"
is transient OS resource pressure at spawn time: the harness runs hundreds
of test threads in one process, and every observation allocates two pipe
pairs plus a fork/exec. Momentary `EAGAIN` (task/memory accounting),
`EMFILE`/`ENFILE` (descriptor pressure) or `ENOMEM` (fork overcommit) fails
`posix_spawn`/`fork` even though the executable is perfectly spawnable a few
milliseconds later. These errors are transient by construction — nothing
about the observation target changed — so a bounded retry is the correct
fix, not a workaround.

## Fix

- New `spawn_observation_command` retries transient kinds
  (`ResourceBusy`/`EAGAIN`/`EMFILE`/`ENFILE`/`ENOMEM`) up to 5 attempts with
  linear backoff (25–100 ms). Non-transient errors return immediately, so a
  genuinely missing executable still fails fast.
- `SpawnFailed` now carries `(ErrorKind, raw_os_error)` — Copy-friendly
  diagnostic detail — so any future occurrence identifies the actual OS
  error instead of an opaque variant. The existing spawn-failure test pins
  `ENOENT` (`Some(2)`) for a missing executable.

## Validation

- All 13 observation tests pass, including the pinned spawn-failure
  diagnostic.
- Full `cargo test --bin mumei` (the original flake environment — parallel
  harness) repeated runs green.
