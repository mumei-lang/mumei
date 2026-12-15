# Machine-TV: all-path store-entry evidence on the pinned F0 callee

**Verdict:** `verified` for the domain and artifacts below. This addresses
the callee-side comparison in [#1746](https://github.com/mumei-lang/mumei/issues/1746).
It does not validate the caller or change the no-go decision in
[the Stage 4 record](2026-12-13-machine-tv-stage4-go-no-go-record.md).

## Digest pins

This test uses the original controlled-adapter artifacts from
[#1744](https://github.com/mumei-lang/mumei/pull/1744), not a rebuild.
Both cases have byte-identical `program.ll` and `program.o`; both source
files and all eight config/result pairs are checked before use.

| Artifact | SHA-256 |
| --- | --- |
| Both `program.o` files | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| Both `program.ll` files | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| PY03-D01 `case.mm` | `3c68c8855b91556f483f4fa6e0f3a54f220977a2752f54588c5c6b5cb3e44241` |
| PY03-D06 `case.mm` | `d6592204bb0b4237b41c2f63f9b054c36f06410cad4f40010c872304faf8076f` |
| [Controlled-adapter manifest](../evidence/machine-tv/2026-12-10-sret-controlled-adapter/MANIFEST.md) (individual `positive-*-config.bin` and `positive-*-result.bin` digests) | `7738b38cd6f55700020ac4f4438582f50602dfa3b68178645810246868de12fb` |

## Domain and comparisons

The reference starts at the `transfer` entry in `program.o`, with
the SysV hidden result pointer in RDI, five scalar words in registers,
and the sixth in the incoming qword at `8(%rsp)`. The argument
values are symbolic, not supplied by the source expression or inferred
from a post-state capture. The object base is symbolic, qword-aligned,
and has room for the result and both guard extents without wrap. The
live initialized object and the incoming stack-slot value are entry
assumptions, not facts proved about the adapter.

The covered scalar domain has `src >= 0` and Boolean carriers in
`{0,1}`. To compare with the source's signed arithmetic without
assuming that Int and wrapping BV64 agree, the domain requires
`amount + 25` to fit signed i64 when that expression is reached, and
`dst + amount` and `house + 25` to fit on the success path. The
success guard and positive amount also keep `src - amount - 25`
nonnegative, with both subtractions in range. Overflowing executions
are not classified here; this is not proof that the original source
precondition implies no overflow.

The test uses the shared disassembler only for instruction boundaries
and does not call the lifter. The machine entry uses the source encoder's
ordered input symbols as shared variables, not any encoded result, path
predicate, or store-block value.
It independently executes a closed subset of raw encodings, forks on
each conditional branch, and requires a satisfiability decision for
each successor. Exactly five feasible paths reach the store block:
nonpositive amount, missing destination, non-distinct accounts,
insufficient funds, and success. Each path guard matches a separate
case predicate. The guards are satisfiable, non-overlapping and cover
the entire stated domain. The fallthroughs to `0x2a`, `0x59` from
`0x57`, and `0x76` from `0x74` are infeasible on their incoming
paths because earlier instructions fix the tested values. The latter
two destinations can still be reached along other edges.

On each feasible path, the four store live-ins match the encoded
source result. The raw block must write exactly four little-endian
qwords in the specified order at displacements 0, 8, 16 and 24
from the original result pointer, and return that pointer. The
stored words match the source leaves and every feasible return edge
of the pinned IR; the test checks IR definedness and return-edge
coverage. Source and IR return aggregates, not instruction traces:
the byte layout follows from the ordered, disjoint qword writes of
those leaves, with memory outside the result untouched by the callee.
On the eight saved captures, independently derived live-ins drive the
existing byte-map replay; its ordered trace is compared to the expected
trace, and all 96 object/guard bytes and the returned pointer agree
with the capture. The captures are not dynamic instruction traces.

Controls reject missing, duplicated and infeasible paths, modified
live-ins, reordered stores, changed payloads, and a wrong IR result.
Raw-byte controls independently change the entry conditional branch,
the success-path subtraction, and the order of two disjoint stores;
the last preserves the final bytes but must still fail the trace check.
Unsupported reachable instructions, misdirected branches and cycles
fail closed, as does a solver `unknown`; the oracle makes no claim
about calls, SSE, indirect branches, arbitrary incoming stack reads,
or alternate store shapes. Validation of the adapter's own machine
semantics (including verification of its executed sret call),
actual caller ownership/lifetime, frame disjointness and
physical outside preservation remains [separate work](https://github.com/mumei-lang/mumei/issues/1746).
The default verifier and policy are unchanged.

```sh
cargo test -p mumei-emit-llvm --lib pinned_f0_all_feasible_paths
```
