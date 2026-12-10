# Machine-TV sret runtime-evidence sufficiency inputs

These artifacts support the [runtime/FFI evidence sufficiency assessment](../../../analysis/2026-12-10-machine-tv-sret-runtime-evidence-sufficiency.md). They are inputs to an absence/insufficiency assessment only. They do not establish `sret` object ownership, disjointness, lifetime, post-return observability, byte-content semantic equivalence, production store semantics, admission widening, or any `store_lift_prohibited` reduction.

The object/observation descriptors were generated with the pinned measured `target/debug/mumei` binary:

| Input identity | SHA-256 / commit |
| --- | --- |
| measured `target/debug/mumei` | `42065c84ab23de407d2814aee1ec0499ef1e836c9f0e3ed45e72a74505143cd6` |
| measured implementation commit | `8c4f3f9e25b0f090c83f154ae4341edee372e29a` |
| assessment base commit | `4eba27623d1e3ce647507db8089af33013dd27e6` |
| fixed `program.o` shared by both cases | `ee8d15af4f5dc7fa1c4a5540dbf7f69973018836b74118c3b9dde249829b1855` |
| fixed linked `program` shared by both cases | `75bbaa378f9bb9ca598ba025f1e3d79bb63bee05ff811032addde8688d02197e` |
| shared fixed `program.ll` | `3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824` |
| `machine_tv_bench.json` input | `e7f3b9d1d5d621537f5174d75829588ce36f01807cc42d68f7e0e1d72d555b51` |
| `independent_semantics.json` input | `f9ca6fbd33dae60a429a09ea0fe074df728695898dd85f4feadc411dd3f06d1e` |

The acceptance descriptors are the exact stdout JSON emitted by `mumei native-bundle accept-object --json` and `mumei native-bundle accept-observations --json` for the retained fixed bundles. The control-flow artifact is derived from the pinned linked executable bytes and records the exact entry-path bytes relevant to whether the runtime observation invokes `transfer`.

| File | Status | Raw SHA-256 | Raw bytes | Generation recipe |
| --- | --- | --- | ---: | --- |
| [`py03-d01-accept-object.json`](py03-d01-accept-object.json) | `original` | `a0aed81622512c445c1a7d350d55f7c3bf702d14ad68030d78f4864395d70989` | 8735 | Run `native-bundle accept-object` for the fixed `PY03-D01` bundle with build id `8df984f219e1ee7923bb96c5c9d57d1800072dad0d063bbda5a65039386830b0`. |
| [`py03-d06-accept-object.json`](py03-d06-accept-object.json) | `original` | `4a140ef04cfe930e025c0db56e26dab85a6c69d555ba7a059e09a7c52607fd36` | 8735 | Run `native-bundle accept-object` for the fixed `PY03-D06` bundle with build id `c5eb1be24dcbaafffdaa7a12ed8f07a9e8a7c9d3686ef165bf033debb307b4c5`. |
| [`py03-d01-accept-observations.json`](py03-d01-accept-observations.json) | `original` | `3c7663020ebce62afa25c1a13e63ff67caef308c23d01a3fd6a9544350ed73df` | 1120 | Run `native-bundle accept-observations` for the fixed `PY03-D01` bundle with the same build id. |
| [`py03-d06-accept-observations.json`](py03-d06-accept-observations.json) | `original` | `3c7663020ebce62afa25c1a13e63ff67caef308c23d01a3fd6a9544350ed73df` | 1120 | Run `native-bundle accept-observations` for the fixed `PY03-D06` bundle with the same build id. |
| [`linked-executable-entry-control-flow.json`](linked-executable-entry-control-flow.json) | `derived` | `fc53013f3935f6b432a52f14495e6a4bc7b8a1113ca87d41c1a1e84c0ce06132` | 34282 | Embed the complete pinned linked executable bytes as hexadecimal, decode the entry-path bytes with `objdump -D`, and recompute the rel32 direct-call target. |

No log was redacted or edited. The two observation descriptors are byte-identical because the observation schema does not include the case-specific object acceptance fingerprint; this identity is itself part of the assessment, not a copying error.
