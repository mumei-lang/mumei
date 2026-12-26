# Effect event / trace profile v1

`mumei.effect-trace-profile/v1` and `mumei.effect-trace/v1` define a minimal,
schema-versioned way to describe and inspect a finite sequence of effect events.
The supported domains are `single_file_line_read.v1` (`read_all_lines`) and
`single_file_line_write.v1` (`write_all_lines`). A profile selects exactly one
family; mixing their vocabulary or family-specific rules is rejected.

The checker is deterministic and does not delegate adoption to the trace
producer. An agent-generated trace is treated exactly like any other untrusted
input: it is parsed strictly, checked against the closed schema and profile
rules, and never adopted merely because the producer claims that it is correct.

## Boundary

A `checked` result means only: **this finite runtime observation satisfied the
declared narrow profile**. It is not a deductive proof, not a proof-certificate
promotion, not a native artifact acceptance decision, and not a claim about
unobserved or future executions.

The following remain outside this profile unless separately evidenced:

- behavior outside the two supported single-file operations
- OS, filesystem, network, signal, process, loader and dynamic-linker behavior
- whether runtime capture was complete in reality
- whether the runtime preserved ordering across threads or processes
- producer identity, authenticity, freshness and artifact identity
- whether the recorded path names refer to real files or their contents
- file contents, line ordering across overlapping requests, buffering, IO
  causality, or whether a response bytes-for-byte came from the named path

The profile itself carries explicit `assumptions.os`, `assumptions.runtime` and
`assumptions.loader` fields so consumers can see which environmental premises
are assumed rather than checked.

## Vocabulary and observation classes

Every event has:

- `sequence`: the producer-reported order within the finite trace
- `visibility`: `observable` or `internal`
- `kind` and `effect`: abstract event identity, not an OS syscall model
- `request_id`: correlation identity for request/response events
- `arguments` and `result`: deliberately abstracted JSON values

Observable domain events are part of the checked behavior. Internal events may
be present for diagnostic context, but they are not observable effect evidence
and do not satisfy request/response obligations. Marking a domain request or
response as internal, or marking an internal transition as observable, is
inconsistent.

The report reuses the assurance vocabulary `checked`, `assumed`, `unchecked`,
`unsupported` and `inconsistent`. `assumed` is reserved for consumers that
explicitly record assumptions; this checker does not promote a trace to
`assumed` by itself.

## Request/response semantics

Each domain covers one file per trace. Requests use one non-empty, trimmed
`path` string. Different paths in a trace are inconsistent. Requests have a
null `result`, and responses have null `arguments`. Both domains recognize
`internal_state_transition` with effect `internal` when marked internal.

### Line read

- `file_line_read_request` / effect `file_line_read`
- `file_line_read_response` / effect `file_line_read`

A request has exactly one string `path` argument. A response result is one of:

- `{ "status": "ok", "line": "..." }`
- `{ "status": "eof" }`
- `{ "status": "error", "error": "..." }`

The profile can declare these always-invariants:

- `request_precedes_response`
- `response_requires_request`
- `at_most_one_response_per_request`
- `no_request_after_eof` (line read only)

Always-invariants are evaluated at every observed event position when the
observed events themselves establish the outcome. In an incomplete capture,
absence-dependent judgments do not by themselves become violations. These
rules are separate from domain terminal postconditions, which are evaluated
only when capture is complete and the execution itself reached normal or
abnormal termination:

- `normal_termination`
- `eof_observed` (line read only)
- `no_unresolved_requests`

A profile intentionally chooses its rules. Omitting a rule means the checker
must not invent that requirement. Consequently `checked` is profile-relative:
when terminal postconditions are omitted, even an empty event sequence can
satisfy the declared rules vacuously. `checked` is not by itself evidence that
a `read_all_lines` operation occurred; consumers needing that profile-level
evidence must pin `eof_observed` together with `response_requires_request` and
`request_precedes_response`.

### Line write

- `file_line_write_request` / effect `file_line_write`
- `file_line_write_response` / effect `file_line_write`

A request has exactly two arguments, `path` and a string `line`. A response
result is exactly one of:

- `{ "status": "committed", "bytes_written": 6 }`
- `{ "status": "partial", "bytes_written": 2, "error": "short write" }`
- `{ "status": "error", "error": "write rejected" }`
- `{ "status": "resource_exhausted", "resource": "storage", "error": "quota exhausted" }`

`bytes_written` is a non-negative integer within the unsigned 64-bit range;
error and resource names are non-empty, trimmed strings. The checker does not
verify the actual bytes, file contents, or durability.

In addition to the shared correlation, uniqueness, and termination rules,
line-write profiles can declare `no_request_after_partial_write` (no request
may follow a partial response) and `all_writes_committed`. When evaluated, the
latter requires a committed response after every observed request and fails on
any non-committed response. It is vacuously satisfied for no observed writes;
consumers must inspect the observation for an actual write.

## Termination, incomplete observation and external intervention

Missing EOF, an apparently unresolved request, or a response whose request may
fall outside an incomplete capture window is absence of evidence, not by itself
proof of a violation; those cases remain `unchecked` unless independent
observed events are inconsistent or unsupported. Externally interrupted but
otherwise complete observations can still expose positive event contradictions.

`termination.kind` distinguishes:

- `normal`
- `abnormal`
- `external_intervention`
- `incomplete_capture`

An abnormal termination is inconsistent when the profile requires normal
termination. External intervention or incomplete capture makes the observation
insufficient, so the result is `unchecked` rather than `checked`. A trace with
`runtime_observed: false`, or an `observation_kind` other than
`finite_runtime_observation`, is also `unchecked` even if the event sequence is
internally coherent.

## World-parameterized effect checks

A profile can opt into a `world` without changing the input trace vocabulary.
Older profiles without `world` retain their original behavior and report
shape. The three independent parameters are:

| Parameter | Values | What the checker uses it for |
| --- | --- | --- |
| `scheduler` | `uninterrupted`, `external_kill` | A complete trace must match the expected absence or presence of external intervention. |
| `resources` | `available`, `exhaustible`, `unspecified` | `available` assumes resources are available and does not cover explicit exhaustion. `exhaustible` covers explicit exhaustion independently of the service response model. `unspecified` leaves the trace unchecked. |
| `service_response` | `success_only`, `success_or_error`, `success_error_or_partial` | All cover successful responses. The last two cover errors; only `success_error_or_partial` additionally covers partial writes. |

The diagnostic echoes the parameters and lists assumptions under
`environment_premise_ids`: `io.trace-capture-fidelity` for every world,
`io.write-commit-observability` for the write domain, and
`io.resource-exhaustion-reporting` for the `exhaustible` world. They refer to the
[environment premise ledger](../tests/fixtures/environment-premise-ledger.json).
The reference does not establish that the premise holds. A `success_only` world
does not establish that the trace came from a fixed-input replay. Nor does a
response establish resource availability or scheduler progress.

World projection requires a structurally valid, complete finite runtime
observation. It always checks request/response correlation, ordering and
uniqueness, even if those invariants are omitted from the profile. The report
sets `world.projection_available` to `false` when it cannot extract this
information. In that case the empty lists do not establish that there were no
effects or uncovered responses. When the projection is available, the lists
have distinct meanings:

- `world.observed_effects` identifies each observable effect by trace sequence.
  `request` and `error_response` are shared. `commit` means a successful read
  (line or EOF), not a filesystem mutation. A reported state change in a write
  is `state_commit` or `partial_commit`. An explicit exhaustion response is
  `resource_exhausted`. Internal events are not included.
- `world.uncovered_responses` identifies the affected request sequence. An
  `error_response`, `partial_write`, or `resource_exhausted` outside the world's model is
  `model_unsupported`; a request still pending at the boundary is
  `no_response`, or `aborted` if the execution was interrupted, using
  `incomplete_execution` from the
  [failure mapping vocabulary](TRANSFORMATION_EDGE_VOCABULARY.md).
  A lost acknowledgement is indistinguishable from an unreceived request at
  the trace boundary. Neither classification implies that the service could
  not have acted. Uncovered responses prevent a checked
  result but do not erase earlier observed commits.

`world.terminal_postconditions_evaluated` records whether the declared
postconditions were evaluated, not whether they passed. The applicable checks
require a normal or modeled abnormal termination in the declared world with
no uncovered response. A profile only requires a normal exit if it declares
`normal_termination`; for example, a covered error can still satisfy
`no_unresolved_requests`. A kill
prefix with any terminal postcondition is rejected, even if the supplied
profile names the uninterrupted scheduler or an EOF was seen before the kill.
A matching kill prefix without those postconditions is still unchecked as a
completed run. A covered error can be checked as a finite error observation
without witnessing successful completion. Likewise, a covered partial or
exhausted response alone does not satisfy `all_writes_committed`.

The [fixtures](../tests/fixtures/effect_trace/) exercise a normal ideal replay
(`world_ideal_profile.json` with `line_read_valid_trace.json`), an error response,
and a kill after a commit with a later request still pending. Compare them
using the same `mumei evidence check-effect-trace <trace> --profile <profile> --json`
command. The `world_write_*` fixtures exercise full and partial state commits,
resource exhaustion, and a pending acknowledgement after a kill. These are
checker fixtures, not an independent validation of the capture premises.

mumei-lean has an independent Lean model of this classifier
([`EFFECT_TRACE_WORLD_MODEL.md`](https://github.com/mumei-lang/mumei-lean/blob/develop/docs/EFFECT_TRACE_WORLD_MODEL.md)).
`tests/fixtures/effect_trace/world_lean_corpus.json` covers the existing
line-read model and is replayed by both checkers. When that shared behavior
changes, change the model and regenerate the corpus there, then copy it back.
The write family and new world options are not covered by that corpus.
Agreement on it is testing, not a proof that the two checkers are equivalent.

## Failure classes and fail-closed behavior

Machine-readable failure kinds include:

- `unsupported_effect_event`
- `event_order_violation`
- `observability_mismatch`
- `malformed_domain_event`
- `duplicate_request_id`
- `multiple_file_paths`
- `duplicate_response`
- `response_without_request`
- `response_before_request`
- `unresolved_request`
- `request_after_eof`
- `request_after_partial_write`
- `terminal_postcondition_violated`
- `abnormal_termination`
- `external_intervention`
- `capture_incomplete`
- `runtime_observation_absent`
- `kill_prefix_terminal_postconditions`
- `world_scheduler_mismatch`
- `world_resources_unspecified`
- `world_uncovered_responses`

Unsupported effects and unsupported event kinds fail closed as
`unsupported`, including when a producer marks an unsupported event as internal. Invalid JSON shape, duplicate JSON keys, schema-version mismatch,
wrong profile domain and malformed top-level representations are rejected before
trace evaluation.

When several failure classes are present, report precedence is `unsupported`,
then `inconsistent`, then `unchecked`. Thus external intervention or incomplete
capture yields `unchecked` only when no independent unsupported or inconsistent
failure is present; it never yields `checked`.

The closed JSON Schema artifacts are
`schema/effect-trace-profile.schema.json`,
`schema/effect-trace.schema.json` and
`schema/effect-trace-check.schema.json`.
JSON Schema checks parsed values, not input bytes. The CLI additionally
rejects duplicate object keys and oversized inputs; the Rust wire types
require integer tokens for unsigned counters and sequence numbers.

## Finite observation versus deductive proof

The report field `proof_relationship` is always
`finite_runtime_observation_not_deductive_proof`. Consumers must not flatten a
finite replay or trace check into a deductive verifier verdict. Runtime
observation can complement deductive evidence, but it does not replace it.

In particular, a record with no runtime observation must never become `checked`
through schema validity alone. Static inference and agent-generated claims may
be useful inputs to a producer workflow, but they remain `unchecked` as runtime
evidence unless a separately trustworthy runtime observation exists.

## Consumer-side recheck

Consumers that pin this profile can recheck a trace without executing the
artifact:

```bash
mumei evidence check-effect-trace \
  tests/fixtures/effect_trace/line_read_valid_trace.json \
  --profile tests/fixtures/effect_trace/line_read_profile.json \
  --json
```

Exit status is:

- `0`: `checked`
- `1`: `inconsistent` or representation rejection
- `2`: `unsupported`
- `3`: `unchecked`

The emitted `mumei.effect-trace-check/v1` diagnostic is static evidence about
this input pair only. It is not reusable Evidence, a certificate, an acceptance
receipt or a grade promotion. A consumer needing artifact identity, freshness,
producer authenticity or broader OS/runtime behavior must combine this diagnostic
with independent evidence instead of inferring those properties from the trace.
