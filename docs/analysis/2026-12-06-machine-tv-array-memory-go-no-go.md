# Machine-TV array memory: Phase 4 go/no-go

**Decision for v0.7.4 readiness ([#1651](https://github.com/mumei-lang/mumei/issues/1651)): no-go for expanding admission; go only for caller-memory design research.**
Keep PY02-D05 (`overtime_minutes`) as principled non-acceptance. This
assessment changes neither the validator nor its admission, evidence
schema, or benchmark results.

## What the evidence establishes

| Evidence | What it establishes | What it does not establish |
| --- | --- | --- |
| [#1644](https://github.com/mumei-lang/mumei/pull/1644) | Adds scaled-index read-only input operands to the lifter. | A general caller-memory model. |
| [#1653](https://github.com/mumei-lang/mumei/pull/1653) | Independent scale-8 element reference, wraparound scaling identity, selected rejection and base-binding controls. A copied pointer term can bind; a merely value-equal recomputed term can fall back. | The scaling identity is not an injectivity proof. It neither rules out wrapped aliases nor establishes valid caller addresses or exact fallback for every scale. |
| [#1655](https://github.com/mumei-lang/mumei/pull/1655) | Pins selected admitted read-only fixtures, rejects input-memory stores and mixed-width loads, and shows that tested mutation and `sum` fixtures can pass source verification yet fail closed at bundle admission. | Source-level value rebinding is not a caller-visible store specification, and successful source verification is not Machine-TV acceptance. |
| [#1688](https://github.com/mumei-lang/mumei/pull/1688) | Extends independent symbolic evidence for admitted scalar forms, with a coverage inventory separating proofs, finite observations, unmodeled behavior, and rejections. | Does not close caller-memory, bounded-loop, or aggregate admission gaps. |
| [#1689](https://github.com/mumei-lang/mumei/pull/1689) (open at this evidence snapshot) | Nine symbolic fixtures check exact fallback reads at `base + index * scale + displacement` modulo 2^64. Four non-array-base fixtures have 14 SAT wrong-reference controls in total; 37 fixtures pin rejection boundaries. | Synthetic instruction records test the lifter, not the decoder on real bytes. The memory is an array of qword values keyed by byte address, not an overlapping byte store. SAT means the two reads can differ, not that they always differ or are physically disjoint. |

The scale-8 array-bound case and the fallback case answer different
questions: the first selects an element of the modeled source array;
the second reads free input memory. Improving the reference for the
second case does not connect it to the source array or validate a write.
Unencodable explicit RSP-as-index and scales 0/3/16 are synthetic
rejection controls, not real-byte decoder tests. Do not generalize the
RSP index rejection to R12 or to the separate stack model for RSP as
base.

## Conditions for reconsidering admission

Require independent evidence for all applicable conditions before
reconsidering PY02-D05. A narrower pilot must state its supported slice
and reject inputs outside it rather than discarding obligations.
The existing rejection tests exercise two separate gates: machine-side
memory lifting and source-side bundle admission. Closing either one
cannot stand in for evidence at the other.

1. **Caller bounds and FFI.** State which side supplies and validates
   buffer length, pointer validity, alignment and readable/writable
   extent. Discharge the applicable in-bounds obligations for each
   access. Treat `array_param_len_nonnegative` as an in-language
   assumption, not an FFI check. Include boundary cases for empty
   buffers, first/last valid cells, and invalid length or range.
2. **Byte-address wrap, aliasing and overlap.** Compare address
   calculations and load semantics against an independent byte-level
   reference. Cover wrapping arithmetic, equal addresses from distinct
   expressions, partial overlap and mixed widths. For instance, scale
   8 makes indices that differ by 2^61 share the same scaled byte offset
   modulo 2^64; distinct source indices alone do not imply distinct
   byte addresses. Prove excluded
   overlaps or wrap cases unreachable under the stated caller contract,
   or reject them explicitly.
3. **Write effect frame.** Specify observable caller memory before and
   after execution: the allowed byte ranges that can change, preservation
   elsewhere, and behavior when accessible regions alias. Independently
   check read-after-write, overlapping writes, and rejection of writes
   outside the frame before admitting mutation.
4. **Bounded loop and bounded aggregate.** Independently check lifted
   loops against bounded source execution, including zero, last and
   too-many iterations. For `sum(k, ...)`, use only a finite slice with
   an explicit, justified cap and guards; compare empty, boundary and
   overflow behavior with the source contract, including any Int/BV
   differences. If the bound or equivalence cannot be established, keep
   the form explicitly unsupported. Do not add unbounded/recursive
   encoding or erase the aggregate obligation.
5. **Real-byte decoding.** Exercise the production decode-to-lift path
   on actual x86-64 bytes and check independently expected operand
   fields and results. Include no-index/no-base encodings, RSP versus
   R12, displacement sign/width, and supported scales. Keep synthetic
   rejection sentinels separate from encodable negative cases.

The next step is a design and evidence plan for caller-owned memory:
specify bounds and frame assumptions, choose a rejectable pilot slice,
and define the independent reference and falsification cases. No change
to admission is proposed. After #1689 merges, update the SIB fallback
section of [the coverage inventory](../MACHINE_TV_INDEPENDENT_SEMANTICS.md)
in a separate PR to distinguish the exact-address fixtures from the
older disconnect controls. Do not attribute unmerged coverage to
`develop`.

## Evidence pins

For each merged PR, `patch_digest_input = git diff --binary --full-index <merge>^1 <merge>`.
SHA-256, byte count and Git blob SHA below refer to those exact raw diff
bytes, not to the commit or a rendered diff.

| PR | Squash merge commit | SHA-256 | Bytes | Git blob SHA |
| --- | --- | --- | ---: | --- |
| #1644 | `b28b8e4ba7e618a1585c36074d44c94cbaa313a1` | `c172f1299f2398f8449857f56d5cbbddb20b0f0f3e6824166137e68828e3e62e` | 20871 | `df5f91a837fb5a1359c7c28d9564d74f8dae0713` |
| #1653 | `6411d4d2916b4e8319b62fe3f1bcf733a3070e41` | `0ae0c56f49361ee16bc391317ab3986db596ed60cb759ffab4c27a86f6c26994` | 18010 | `01f301404f4b5545e11c1970e6d44322c5784b8f` |
| #1655 | `20eb7e64f0a6d97e51cdb2f0ca559bad44f1bc39` | `4a74e724745643ca8f9b063a5d81eb74829926d05223354ad9837d0f5af6798b` | 13961 | `4464d44ba9e63836ee251b07fdcf84e8c0a3f0cf` |
| #1688 | `e59064fb5bb4cc0a09db29314856698fec06b42f` | `fdab8ef3d1f085b3aa924b78c63f065fe015536c29422a2c1ea8a3c70216b3b9` | 34015 | `2b5e227096054f37ef8bb9817633c4fcdb5c1426` |

#1689 head pin (unmerged snapshot, not a merge pin):

```sh
git diff --binary --full-index fb5b4652fe9f80d6159bcbdb1fe71e654f8c31b3 adc48b76c015fd43baafadfc685f5fa84f8fa81a
```

SHA-256 `c569fd7347e95093607942dc800057cb62b3fabe7af5b138b58229c4ced8fef6`;
13,486 bytes; Git blob SHA `2a1d0214164244b3e0984c90b0b8cd41bb2e307b`.
The [producer analysis at that head](https://github.com/mumei-lang/mumei/blob/adc48b76c015fd43baafadfc685f5fa84f8fa81a/docs/analysis/2026-12-06-machine-tv-sib-addressing-negative-control.md)
records the x86-64 Machine-TV test output SHA-256
`338a1a8579538dcec2a2ca31eed5f17dd8f51ff8dc76b3b4868d89b61c2121f7`
(`261 passed; 0 failed`). This report recomputed patch pins; it does not
report a new test run or pool the producer results.
