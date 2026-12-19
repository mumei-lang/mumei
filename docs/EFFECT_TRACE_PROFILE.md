# Effect event / trace profile v1

`mumei.effect-trace-profile/v1` and `mumei.effect-trace/v1` define a minimal,
schema-versioned way to describe and inspect a finite sequence of effect events.
The initial supported domain is deliberately small: `single_file_line_read.v1`,
operation `read_all_lines`.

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

- behavior outside `single_file_line_read.v1` / `read_all_lines`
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

## Request/response semantics in the initial domain

The domain covers one file per trace. Requests that use different `path` values
are outside the single-file profile and inconsistent. The initial domain
recognizes only:

- `file_line_read_request` / effect `file_line_read`
- `file_line_read_response` / effect `file_line_read`
- `internal_state_transition` / effect `internal` when marked internal

A request has exactly one string `path` argument. A response result is one of:

- `{ "status": "ok", "line": "..." }`
- `{ "status": "eof" }`
- `{ "status": "error", "error": "..." }`

The profile can declare these always-invariants:

- `request_precedes_response`
- `response_requires_request`
- `at_most_one_response_per_request`
- `no_request_after_eof`

Always-invariants are evaluated at every observed event position when the
observed events themselves establish the outcome. In an incomplete capture,
absence-dependent judgments do not by themselves become violations. These
rules are separate from domain terminal postconditions, which are evaluated
only when capture is complete and the execution itself reached normal or
abnormal termination:

- `normal_termination`
- `eof_observed`
- `no_unresolved_requests`

A profile intentionally chooses its rules. Omitting a rule means the checker
must not invent that requirement. Consequently `checked` is profile-relative:
when terminal postconditions are omitted, even an empty event sequence can
satisfy the declared rules vacuously. `checked` is not by itself evidence that
a `read_all_lines` operation occurred; consumers needing that profile-level
evidence must pin `eof_observed` together with `response_requires_request` and
`request_precedes_response`.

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
- `terminal_postcondition_violated`
- `abnormal_termination`
- `external_intervention`
- `capture_incomplete`
- `runtime_observation_absent`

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
