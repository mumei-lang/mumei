# Structured Concurrency Design Document

> Mumei's structured concurrency and Z3 verification strategy.

## Overview

Mumei adopts **Structured Concurrency**. The type system and solver check
ownership and lifecycle ordering, including that parent completion implies
child completion. That implication does not establish that a child finishes
or that a held guard is eventually released.

## Existing Async Foundation

### async atom

```mumei
async atom fetch_data(url: String) -> Result<String, Error>
    requires: url.len() > 0;
    ensures: result.is_ok();
    body: ...;
```

### acquire / await

```mumei
acquire db_conn {
    let data = await fetch_data("https://...");
    process(data)
}
```

### Resource Definitions

```mumei
resource db_conn priority: 1 mode: exclusive;
resource cache   priority: 2 mode: shared;
```

## Task Syntax

### task Expression

Spawns a child task. Executes within the parent task's scope,
with structured concurrency guaranteeing the parent does not terminate first.

```mumei
task {
    // child task body
    compute_heavy_work(data)
}

// specify group name
task workers {
    process_item(item)
}
```

### AST Representation

```rust
Expr::Task {
    body: Box<Expr>,
    group: Option<String>,  // task group name (default if omitted)
}
```

## TaskGroup Syntax

### task_group Expression

Groups multiple child tasks and waits for completion according to Join semantics.

```mumei
// Wait for all tasks to complete (default: All)
task_group {
    task { fetch_users() };
    task { fetch_orders() };
    task { fetch_products() }
}

// Continue on first completion (Any)
task_group:any {
    task { primary_server() };
    task { fallback_server() }
}
```

### AST Representation

```rust
Expr::TaskGroup {
    children: Vec<Expr>,
    join_semantics: JoinSemantics,
}

pub enum JoinSemantics {
    All,  // Wait for all tasks to complete (default)
    Any,  // Return the result of the first completed task
}
```

## Z3 Verification Strategy

### Structured Concurrency Guarantees

The Z3 solver verifies the following safety properties at compile time:

#### 1. Parent Task Termination Constraint

**Constraint**: Parent task must not terminate before child tasks.

```
JoinSemantics::All:
  parent_done => ∀i. child_done[i]
  (parent completion requires all child tasks to complete)

JoinSemantics::Any:
  parent_done => ∃i. child_done[i]
  (parent completion requires at least one child task to complete)
```

#### 2. Resource Hold Verification (existing)

Verifies that resources are not held across `await` points:

```
await inside acquire block → deadlock risk → error
```

#### 3. Ownership Consistency (existing)

Verifies that consumed variables before `await` are not accessed after `await`.

#### 4. Structured Concurrency Ownership (Phase 1h-2)

MIR lowering flattens a `task_group` into a *sequential* chain of child bodies,
so MIR move analysis models neither concurrent interleaving of siblings nor the
cancellation of losing children in `task_group:any`. An AST-level pass
(`mumei-core/src/verification/support/task_ownership.rs`, run as verification
phase `Phase 1h-2`) closes that gap and rejects:

| Violation | Pattern |
|---|---|
| `ConcurrentDoubleMove` | the same captured value is consumed by two sibling tasks |
| `MoveWhileSiblingUses` | one sibling consumes a capture a concurrent sibling still reads |
| `ConcurrentDataRace` | a capture is written by one sibling and read/written by another |
| `UseAfterConcurrentMove` | the parent uses a value a child task consumed |
| `CancelDependentRead` | the parent reads a value written by a `task_group:any` child, whose write a cancelled child may never have performed |

Captures of any type are covered (arrays, structs, pointers, `f64`), because
movability is derived from the declared type via `mir::movability_from_type`
rather than from the i64 marshalling path in codegen. Shared *reads* across
siblings and writes to task-local bindings remain legal. (Codegen-side array
element capture in task bodies is still a follow-up; the ownership obligation is
checked regardless of whether codegen can lower the capture.) Struct captures use
the `struct Name { field: T }` declaration form — `type Name = ...` declares a
refinement type over a base type, not an aggregate.

Rejections are also machine-readable: `mumei verify --json` lists one
`diagnostics` entry per rejected atom (`code: "failed"`, `severity: "error"`,
plus the rejection message). See [REPORT_SCHEMA.md](REPORT_SCHEMA.md).

These obligations are decided syntactically: they always produce a hard
verification error and never a Z3 `unknown`, so they never enter the Lean
escalation path (`lean_solver_time_s`, `MumeiLean/Ownership.lean`) and can
never be promoted to `lean_verified`.

#### 5. Cancellation Resource Release

For both join semantics, the group only completes once every child released the
resources it acquired: `parent_done ⇒ resource_released` for each `acquire` in a
child, alongside the existing `cancelled ⇒ resource_released`. Under
`JoinSemantics::All` no child is cancelled, which is asserted as
`parent_done ⇒ ¬cancelled_i`.

### Verification Flow

```
1. Parse task { body }
2. Recursively verify body safety with Z3
3. Verify each child task within TaskGroup
4. Assert termination constraints to Z3 solver based on Join semantics
5. Check constraint satisfaction → compile error on violation
```

## Channel receives during cancellation

An unboxed channel receive can return the same zero slot for a legitimate
payload and for cooperative cancellation. During native code generation,
`warning: [unchecked-cancelled-recv]` identifies uses of a receive value in a
`task_group:any` child that can run without confirming cancellation status.
Guard the use with a fresh `__mumei_task_group_should_cancel_current()` poll
after the receive, using the value only when the poll returns `0`. A
comparison against the payload itself is not a cancellation check. The
implicit loop-header poll guards execution inside the loop, not code after
the loop, which the cancellation edge can also reach.

This is a compile-time warning, not a verification verdict. It does not
analyze boxed payloads, receives inside called helpers, value flow through
memory, or guards that carry a poll beyond an immediately preceding
unconditional jump. It does not change the channel ABI.

### Checked task exits and copy-and-commit

A direct child of `task_group:any` can end in
`task_exit(value, normal_condition, recovery_invariant, cancellation_condition)`.
The verifier checks the recovery invariant and cancellation postcondition
against the local state at the checkpoint. It checks the normal postcondition
separately, with the successful receive value in scope, if there is one.
Only the normal path evaluates and publishes `value`. The other path exits the
child without entering the winner selection. The predicates are proof-only:
they do not run at runtime. As with `ensures`, `--check-i64-overflow` does
not check their arithmetic; it still checks executable bindings and the
result expression. Omit the fourth argument to leave the cancellation
postcondition **unspecified**, not to assert `true`. A child with no
`task_exit` has no explicit exit contracts.

Copy inputs into local bindings, return a candidate from each child, and
commit only the group's winning result in the parent:

```mumei
atom pick(n: i64) -> i64
requires: n >= 0 && n < 100;
ensures: result == n + 1 || result == n + 2;
body: {
    let committed = n;
    let candidate = if true {
        task_group:any {
            task {
                let draft = n + 1;
                task_exit(draft, draft == n + 1, draft >= 0, draft == n + 1)
            };
            task {
                let draft = n + 2;
                let signal = recv(0);
                task_exit(draft, draft == n + 2, draft >= 0, draft == n + 2)
            }
        }
    } else { n + 1 };
    committed = candidate;
    committed
};
```

This form supports scalar local copies and optionally a single scalar
`recv` on a literal channel ID immediately before the checkpoint. Explicit
partial-state predicates describe local work; shared state is unchanged by
the child. The child can also be skipped before entry, before any local work
or shared write. Payloads (including a legitimate zero) are unavailable to
cancellation predicates. This is not a contract for arbitrary loops, writes
through shared references, nested cancellation, asynchronous interruption,
or resource-release liveness. This form uses the default integer model;
bitvector verification is not supported. The existing receive lint still
applies to ordinary task bodies; the checkpoint's poll guards the normal
result.

### Deterministic scheduler and runtime mutation tests

`runtime/mumei_runtime.c` includes a test-only hook and fault-injection layer
guarded by `#ifdef MUMEI_RUNTIME_TEST_HOOKS`. Production builds do not define
that macro and emit none of the test hooks or fault toggles.

`tests/test_runtime_scheduler.rs` and `tests/fixtures/runtime_scheduler_harness.c`
replay representative wait, cancellation, notification, and join schedules
(including waking an already-blocked receiver or sender when cancellation
arrives, nested group cancellation, and seeded `task_group:any` winner races)
and run predefined simulated faults in isolated subprocesses under a bounded
wall-clock protection budget. Each run records its `seed`, ordered `call_path`,
and whether execution was incomplete (`incomplete_execution`), following
`schema/runtime-scheduler-report.schema.json`. Assertions check runtime state
and hook event ordering; the wall-clock budget protects tests against stalled
mutants and is not a liveness proof.

### Wake debt and release liveness

[`mumei_core::wake_debt`](../mumei-core/src/wake_debt.rs) is a read-only
accounting model for one wait invocation. A false exit predicate at the point
of blocking incurs `WakeDebt::Outstanding`. The debt is discharged only when
that invocation exits for an applicable `WakeSource`. A fast-path exit incurs
no debt but still records its `exit_source`. An exit reason is not a claim about
which notification woke the thread. A spurious wake, an unrelated cancellation
broadcast, or another waiter taking the slot can leave the predicate false; record
`RecheckedPending` and keep the same debt. An incomplete event prefix can
end with debt still outstanding.

| Wait point | Normal source and notification | Cooperative cancellation |
|---|---|---|
| Channel receive | A sender fills the slot and broadcasts. A value must still be available on recheck, and the receive must not take the cancellation path. | The current group or an ancestor is cancelled; the runtime broadcasts to initialized channels. |
| Channel send on a full slot | A receiver drains the slot and broadcasts. The slot must still be free on recheck, and the send must not take the cancellation path. | Same group/ancestor check and channel broadcast as receive. |
| Generated `task_group:any` wait | The winning child publishes completion and signals the waiting parent. | The group or an ancestor is cancelled; the runtime broadcasts to initialized groups. |
| Task join | The target thread must actually exit and join must succeed. | No direct broadcast to join. Cooperative cancellation can help the child reach an exit, but is not itself a join exit. |

The report keeps three items independent:

- **Lock order** is an input from the resource-order check, or `not_checked`.
  A pass does not establish that a guard holder will reach its unlock.
- **Finite progress reasons** are conditional rules, not proofs that a source
  occurs. The matching event must occur and reach this waiter in finite steps,
  and the actual exit predicate must hold. The rules reference
  `concurrency.runtime-resources` and `concurrency.waiter-scheduling` in the
  [environment premise ledger specimen](../tests/fixtures/environment-premise-ledger.json);
  both are assumptions, not promoted by a successful schedule replay.
- **Timeout guarantee** is `not_guaranteed`. An external deadline can stop an
  observation but neither satisfies the runtime predicate nor releases a guard.

Inside an `acquire` section the current thread holds a named guard across the
wait: outstanding debt blocks that section, and a successful wait alone does
not demonstrate release. The local obligation is to reach the section's unlock
after the wait (including on a cooperative cancellation path); only a separate
`GuardReleased` event records release. Callers outside an acquire section
have no such named-guard obligation in this report. This is distinct from
cross-thread obligations to fill or drain the channel, publish a winner, or
finish a child. The [receive warning](#channel-receives-during-cancellation) and
[per-exit postconditions](#checked-task-exits-and-copy-and-commit) still cover
how the caller handles an exit; they do not prove that it occurs.

The model also accounts for two waits that cooperative cancellation cannot
wake: `resource_lock` (entering an `acquire` section, discharged by
`resource_unlocked`) and `extern_call` (discharged by `extern_returned`).
Neither records `rechecked_pending`.

#### Runtime wait trace

Set `MUMEI_WAIT_TRACE` to a file path when running a compiled program (including
through `mumei run`) to have the runtime append one `mumei.wait-trace/v1` JSON
line per event: `entered`, `blocked`, `rechecked_pending`, `exited`. It is off
when unset. Lines carry process, invocation and channel or group ids, never
payload values. Only a regular file owned by the running user is accepted, not a
symlink; a new one is created with mode `0600`, and an existing one keeps its
mode. Use a fresh file per run. `blocked` and `rechecked_pending` are written
while the wait's mutex is held, so a slow file system delays other users of that
channel or group. A line that would exceed the process file-size limit is
dropped rather than letting `SIGXFSZ` terminate the program.

`reconcile_trace` accounts for each invocation and rejects the whole trace on a
malformed line or a sequence gap. An invocation without `exited`, including one
whose task thread was cancelled, is reported as observed so far. An invocation whose lines were all lost cannot be detected.
The runtime cannot see `acquire` sections or the lock-order result, so traced
reports say `scope_unobserved` and `not_checked`. Only channel send/receive and
the generated `task_group:any` wait are traced. Join, resource locks and extern
calls are made directly by generated code and are not.

A trace describes the one run that produced it. It is not proof that a wake
source occurs, and it changes no verifier verdict.

#### Extern blocking classification

`classify_extern` lists the `std` Rust backends that are known from their
implementation to block without a cooperative cancellation wakeup:

| Extern | Returns when |
|---|---|
| `http_get`, `http_post`, `http_put`, `http_delete` | The response is read, the request fails, or the client's 30 second timeout takes effect. |
| `http_server_accept` | A client connects and sends a request line or closes and the request table is free, or a socket operation fails. It sets no timeout. |
| `http_server_respond` | The client takes the whole response into socket buffers, or a socket operation fails. It sets no timeout and holds the request table while writing. |

Every other extern is `unclassified`, which is not a claim that it returns
without blocking. The classification matches ABI and name, so it says nothing
about a different implementation linked under one of these names. The return
conditions are not premises the verifier uses.

This model does not cover arbitrary extern blocking, the runtime's internal
initialization and bookkeeping mutexes, the pointer-based group wait helper, or
general scheduler fairness.
Consumers should use the typed fields in `WaitReport` and exact premise IDs,
not match the prose in `WakeRule` or treat the serialized report as a versioned
proof or interchange schema.

## Implementation Status

| Item | Status |
|---|---|
| `Expr::Task` / `Expr::TaskGroup` AST | ✅ Implemented |
| `JoinSemantics` enum (All/Any) | ✅ Implemented |
| `task` / `task_group` parsing | ✅ Implemented (`:all` / `:any` support, invalid token detection) |
| Z3 join constraints (symbolic Bool) | ✅ Implemented (parent_done ⇒ child_done) |
| Full AST walker support | ✅ Implemented (collect_callees, count_self_calls, collect_acquire_resources, collect_from_expr) |
| LLVM codegen — `task` / `task_group` | ✅ Implemented (Plan 21: each `task` lowers to a `__mumei_task_<atom>_<N>` wrapper invoked via `pthread_create` + `pthread_join`; i64 captures marshalled through a stack-allocated args struct; result read back from the struct's tail slot. See [`compile_task_spawn`](../mumei-emit-llvm/src/codegen.rs).) |
| LLVM codegen — `chan` send/recv | ✅ Implemented (Plan 21: `send` / `recv` lower to `__mumei_chan_send` / `__mumei_chan_recv` runtime calls, backed by `pthread_mutex_t` + `pthread_cond_t` in [`runtime/mumei_runtime.c`](../runtime/mumei_runtime.c).) |
| Parser tests | ✅ Implemented (6 tests: task, task_group, :all, :any, unknown panic) |
| Unique ID (Task) | ✅ Implemented (TASK_COUNTER prevents env key collision) |
| Runtime scheduler | ✅ Implemented (Plan 21: pthread-backed; one OS thread per `task`; channel rendezvous via single-slot mutex/condvar in `mumei_runtime.c`) |
| Task cancellation | ✅ Implemented (`task_group:any` winners atomically cancel remaining children; blocked channels are woken via runtime broadcasts) |
| Concurrent capture ownership (`task_group:all` / `:any`) | ✅ Implemented (Phase 1h-2: concurrent double move, move racing a sibling read, unsynchronised shared writes, parent use after a child's move, and cancellation-dependent reads are hard errors) |
| Non-i64 captures in ownership checks | ✅ Implemented (Phase 1h-2 derives movability from the declared type, so array / struct / `f64` / pointer captures are checked) |
| Array *element storage* capture in task bodies | ✅ Implemented (P25: a captured array's fat pointer `(len, data)` is stored into the pthread args struct and reloaded inside the wrapper, so `arr[i]` inside a `task` indexes the parent's element storage with its bounds check. See [`emit_task_spawn_only`](../mumei-emit-llvm/src/codegen/task_runtime.rs).) |
| Channel types | ✅ Implemented (Plan 21: i64 handles + runtime mutex/condvar; P25: polymorphic `chan<T>` payloads — see below) |
| Polymorphic `chan<T>` payload marshalling | ✅ Implemented (P25: the runtime slot stays `int64_t`; `send` bit-preserves the payload into it and `recv` restores the declared `T` — `bitcast` for `f64`, `ptrtoint` / `inttoptr` for `Str` / pointer-backed values. A payload whose type differs from the declared `T` is numerically converted to `T` first, following the same int / float promotion rule as arithmetic, so `send(ch, 3)` on a `chan<f64>` transports `3.0` instead of an integer bit pattern. Aggregates passed by value (struct / array / vector LLVM values) have no bit-preserving i64 encoding, so `send` copies the value into a `malloc`ed box and transports the box address with `ptrtoint`, following the `Str` / pointer pattern; `recv` does `inttoptr`, loads the aggregate, and `free`s the box exactly once, so each box has a single owner (the sender until `send`, the channel until `recv`, then the receiver) and the Phase 1h-2 ownership analysis is unchanged. Boxed sends go through `__mumei_chan_send_owned(i64, i64) -> i64` (same body as `__mumei_chan_send`, but reports whether the slot was filled) so a send dropped by task-group cancellation frees its own box; a boxed `recv` woken by cancellation gets slot `0` and yields a zeroed aggregate instead of dereferencing it. If `malloc` for the box returns null, the generated code branches to `__mumei_payload_box_alloc_failed(i64)` (`noreturn`: `[mumei runtime] fatal: ...` + `abort()`, the runtime's established fatal path) instead of storing through the null pointer. Array payloads (`chan<[i64]>`) are fat pointers into the owner's storage with no by-value encoding and are rejected with a codegen diagnostic, as is an aggregate sent through a scalar channel (e.g. a struct on `chan<i64>`, whose box address would otherwise be read back as data and never freed). Struct payloads are also checked nominally before codegen (Phase 0-nominal, [`nominal_types.rs`](../mumei-core/src/verification/support/nominal_types.rs)): LLVM aggregate types are structural, so a `Pair { a, b }` sent on `chan<Point>`, passed to a `Point` parameter, returned from a `-> Point` atom, or mixed with a `Point` child in `task_group:any` is rejected as a `TypeError` even though both structs share one layout; the check also runs for `trusted` atoms because it is a type check, not a proof obligation. See [`box_payload_to_i64` / `unbox_payload_from_i64`](../mumei-emit-llvm/src/codegen/lowering.rs). Remaining constraints: the box is a shallow copy, so an aggregate containing pointers (e.g. a struct with a `Str` field) transports the pointer, not the pointee; a message still sitting in a channel slot at process exit is owned by the channel and is only reclaimed by exit.) |
| Non-i64 task body results at `join` | ✅ Implemented (P25 follow-up: the pthread result slot stays `i64`, but the wrapper stores the body result with the same `box_payload_to_i64` as `send` — `bitcast` for `f64`, `ptrtoint` for pointers, heap box for aggregates — instead of coercing non-int results to `0`. `PendingTask` records the body's LLVM type and `join` restores it with `unbox_payload_from_i64`. For `task_group:any` only the winner's slot is consumed by the parent, so a losing child `free`s its own boxed result inside the wrapper (`release_boxed_payload`) and no box is leaked or freed twice. See [`emit_task_join_only`](../mumei-emit-llvm/src/codegen/task_runtime.rs).) |
| `task_group:any` (atomic completion flag) | ✅ Implemented (first child to complete wins via `__mumei_task_group_complete`; remaining children are cancelled, woken, and joined for cleanup) |

## Safety Guarantees

| Property | Verification Method | Status |
|---|---|---|
| Named-resource lock ordering | Z3 verification of resource hierarchy (priority), not eventual guard release | ✅ Implemented |
| Resource hold across await | Detect await inside acquire block | ✅ Implemented |
| Async recursion depth | BMC unroll limit check | ✅ Implemented |
| Parent task termination constraint | Z3 verification of TaskGroup join semantics | ✅ Implemented |
| Task cancellation safety | Atomic `task_group:any` completion, cooperative cancellation checks, channel wakeup broadcasts, and final `pthread_join` cleanup | ✅ Implemented |
| Data-race freedom on captured variables | AST-level sibling read/write analysis over `task_group` children (Phase 1h-2) | ✅ Implemented |
| Concurrent ownership (double move / move racing a sibling use) | AST-level move analysis over `task_group` children, movability from declared types | ✅ Implemented |
| Ownership consistency under cancellation | Parent reads of `task_group:any` child writes rejected; Z3 `parent_done ⇒ resource_released` for every child `acquire` | ✅ Implemented |

## Future Extensions

> Details: [`docs/ROADMAP.md`](ROADMAP.md)

### Roadmap P1-D: std.http Integration

Integration demo with `task_group:all` + parallel HTTP requests is planned in P1-D:

```mumei
import "std/http" as http;

// Concurrent API requests — practical task_group usage
task_group:all {
    task { http.get("https://api.example.com/users") };
    task { http.get("https://api.example.com/orders") };
    task { http.get("https://api.example.com/products") }
}
```

### Concurrency Refinements

1. **Runtime scheduler**: Preemptive task scheduling
2. **Channel types**: Type-safe channels for inter-task communication (`chan<T>`)
3. **Task cancellation refinements**: timeout/deadline policies and richer cancellation diagnostics (ownership consistency under cancellation is implemented; see Safety Guarantees)
4. **Timeouts**: Timeout specification for task groups
5. **LLVM codegen**: LLVM coroutine transformation for task scheduling code
6. **TaskGroup unique ID**: Prevent Z3 variable name collision across multiple TaskGroups (TASK_GROUP_COUNTER)
7. **Return type inference**: Auto-infer return type from Task body
8. **Result binding syntax**: Syntax to bind `task_group` results to variables

## Related Files

- `mumei-core/src/parser/` — `Task`, `TaskGroup`, `JoinSemantics` definitions + parsing + tests
- `mumei-core/src/verification/translator/stmt.rs` — Z3 structured concurrency verification (symbolic Bool, join constraints, cancellation/resource-release constraints)
- `mumei-core/src/verification/support/task_ownership.rs` — Phase 1h-2 structured concurrency ownership / data-race analysis
- `mumei-core/src/mir_analysis/move_analysis.rs` — sequential MIR move analysis (Phase 1h)
- `tests/test_concurrency.rs`, `benchmarks/concurrency/task_*.mm` — regression fixtures (success cases and `expected: FAIL` counterexamples)
- `mumei-core/src/ast.rs` — `collect_from_expr` traverses generics within Task/TaskGroup
- `mumei-emit-llvm/src/codegen.rs` — Task/TaskGroup LLVM IR generation (synchronous compilation)
