# Extern memory footprints

The [v1 schema](../schema/extern-memory-footprint.schema.json) records how
external functions use memory reached through their arguments. Unlike a
contract over input and return values alone, a footprint can describe
which part of a buffer is written and whether a reference survives the call.
The [sample declarations](../tests/fixtures/extern-memory-footprint.json)
cover disjoint copies, overlapping moves, short writes, retained callback
contexts, and borrowed views.

| Field | Meaning |
| --- | --- |
| `access` | `read` and `write` describe one direction of access; `update` describes both. `retain` means the reference can outlive the call and does not rule out reads or writes. `unknown` makes no access guarantee. |
| `count` | `fixed` gives a nonnegative integer; `param` names the count argument; `bounded_by_param` names an upper bound; `null_terminated` means the terminator determines the extent; `unknown` gives no bound. The optional unit is `bytes`, `elements`, or `unknown`. |
| `nullability` | `non_null` excludes null, `nullable` permits it, and `unknown` makes no claim. |
| `overlap` and `overlap_pairs` | `disjoint` rules out overlap, `may_alias` permits it, `same_object` identifies shared storage without establishing equal offsets or lengths, and `unknown` makes no claim. Pairs are unordered. |
| `partial_write` | `none` declares no partial write, not absence of all writes. `prefix_by_return` or `prefix_by_out_param` reports the written prefix length through the named result channel. `arbitrary` allows writes outside a contiguous prefix; `unknown` makes no guarantee about which part is written. |
| `return_borrow` | `none` declares no returned reference; `borrows_param` names its source; `owned` describes an independently owned result; `static` describes storage with a static lifetime; `unknown` makes no claim. Optional `lifetime` text describes the lifetime but is not checked as a proof. |

Function names are unique in a document. Parameter names are unique within
a function; references use exact names and target entries in that function,
including count arguments whose memory access is unknown. An out parameter
for the prefix length must be distinct from the buffer and cannot be
declared read-only. A pair cannot claim possible overlap or shared storage
for a parameter declared disjoint.

The only `unannotated_policy` is `conservative`. A missing declaration,
an omitted parameter, or `access: unknown` is not a no-op: consumers
must allow reads, writes, retention, and aliasing. An empty `functions` or
`parameters` array does not assert that external code has no effects.
Extraction should distinguish unknown effects from known effects rather
than filling gaps with a no-effect assumption.

The extern axiom inventory (#2053) records the external assumptions that
verification relies on; a footprint describes a memory effect rather than
establishing that an assumption is justified. The standard handle audit
(#2058) examines where handles come from and what operations preserve their
validity. A footprint can record retention or borrowing but does not certify
handle validity.

The validator checks shape and consistency, not whether an implementation
honors its declarations. This schema does not change verifier verdicts,
migrate all external declarations, or attempt general race detection.

```sh
python3 scripts/validate_extern_memory_footprint.py \
  tests/fixtures/extern-memory-footprint.json
```
