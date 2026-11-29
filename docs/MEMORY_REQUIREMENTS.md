# Memory requirements in sandboxed deployments

The `mumei` CLI runs its whole command dispatch on a worker thread with a
large stack reservation (default **256 MiB**) because verification and
compilation recurse over nested expressions on the caller's stack. The
reservation is virtual memory: it is committed lazily, but it **counts
against address-space limits** (`ulimit -v` / `RLIMIT_AS`), which memory-
bound sandboxes typically use.

## Minimum sandbox limits

The process baseline (binary, LLVM/Z3 libraries, heap) needs roughly
**100-130 MiB** of address space on a typical Linux x86-64 build, on top of
the stack reservation:

| RLIMIT_AS / `ulimit -v` | Result with the default 256 MiB reservation |
|---|---|
| 256 MiB | the worker thread fails to spawn |
| 320 MiB | the worker thread fails to spawn |
| 384 MiB and above | runs |

Since v0.7.1 (post-#1557 hardening) a failed spawn prints an explicit
diagnostic naming the reservation and the limit instead of exiting
silently:

```
error: cannot start the verification worker thread: Resource temporarily unavailable (os error 11)
  the 256 MiB stack reservation counts against the process memory limit (ulimit -v / RLIMIT_AS);
  raise the memory limit above the reservation, or lower the reservation with MUMEI_WORKER_STACK_SIZE (bytes).
```

## Lowering the reservation

`MUMEI_WORKER_STACK_SIZE` sets the reservation in bytes. Measured nesting
capacity (Linux x86-64, depth-first expression recursion):

| Reservation | deep arithmetic nesting (~500) | deep branch nesting (~24) |
|---|---|---|
| 8 MiB | stack overflow abort | stack overflow abort |
| 16-128 MiB | stack overflow abort | verifies |
| 160 MiB | verifies to a verdict | verifies |
| 256 MiB (default) | verifies to a verdict | verifies |

Depths beyond what the constraint budget can discharge degrade to the
clean `constraint_budget_exceeded` diagnostic rather than needing more
stack, so 256 MiB covers every input the verifier can still answer — with
headroom. Lowering the reservation trades away exactly the deep-nesting
region: inputs in it end in a **stack-overflow abort**, not a wrong
verdict, so the failure stays loud.

Practical guidance for memory-capped consumers (MCP orchestration caps
child processes at 1 GiB, typical CI sandboxes at 256-512 MiB):

- At a 1 GiB cap the default works unchanged.
- At a 384-512 MiB cap the default works.
- Below that, set `MUMEI_WORKER_STACK_SIZE=16777216` (16 MiB) or more and
  accept the nesting-depth ceiling from the table above, or raise the
  cap — verification of everyday shallow atoms is unaffected either way.
