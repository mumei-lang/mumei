# Machine-TV sret store-classification evidence

These artifacts support the [memory-class/sret byte-content pre-registration](../../../analysis/2026-12-10-machine-tv-sret-byte-content-preregistration.md). They classify existing unchecked instructions only. They do not establish production store semantics, prove ownership or aliasing safety, change admission, or reduce any `store_lift_prohibited` count.

The classification input bytes come from the retained `machine_tv_incoming_stack` measurement bundles measured at mumei implementation commit `8c4f3f9e25b0f090c83f154ae4341edee372e29a` and harness commit `f4430d90093cd38d6a3db7f8f5f85b4cec71521f`. The published source artifacts are pinned in `mumei-demo/proofs/machine_tv_incoming_stack/`:

| Input artifact | SHA-256 |
| --- | --- |
| `machine_tv_bench.json` | `e7f3b9d1d5d621537f5174d75829588ce36f01807cc42d68f7e0e1d72d555b51` |
| `independent_semantics.json` | `f9ca6fbd33dae60a429a09ea0fe074df728695898dd85f4feadc411dd3f06d1e` |
| measured `target/debug/mumei` | `42065c84ab23de407d2814aee1ec0499ef1e836c9f0e3ed45e72a74505143cd6` |

The classification JSON embeds the complete fixed `program.o` bytes and extracted `.text` bytes as lowercase hexadecimal, so byte-level checks do not require producer cooperation. Local `.gitattributes` disables checkout line-ending conversion.

| File | Status | Raw SHA-256 | Raw bytes | Generation recipe |
| --- | --- | --- | ---: | --- |
| [`sret-store-classification.json`](sret-store-classification.json) | `original` | `18a7b2072a413fd05064559f9f6b9b7e1ff60268c567a29c7098c9561eefdff1` | 7662 | Extract `.text` with `objcopy`, decode the exact instruction-start bytes for the eight pinned `store_lift_prohibited` offsets, and classify ownership-relevant structure. |

No log was redacted or edited. This evidence does not reopen caller-memory store lift or `PY02-D05` admission.
