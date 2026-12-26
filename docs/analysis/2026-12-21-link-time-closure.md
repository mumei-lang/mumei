# What the native link closure check establishes

[Issue #2081](https://github.com/mumei-lang/mumei/issues/2081), part of the [Horizon 3 plan](https://github.com/mumei-lang/mumei/issues/2052#issuecomment-7887364757), asks what a verified module tells us about the program it is linked into. Matching symbols and relocations is necessary, but it does not show that the build used today's dependencies, that the link provides the effects the program requires, or that contracts agree across module boundaries.

## Acceptance criteria and evidence

- **Accept a fresh multifile example.** The positive fixture links a root module with an imported helper. Both the source recheck and the restricted link check succeed.
- **Reject a stale dependency.** The negative fixture changes a live imported helper without changing the pinned bundle or its build ID. The report rejects the link with `stale_dependency`; replaying only the archived inputs would not detect that change.
- **Reject an unprovided effect in a separate fixture.** The dependency tree is fresh, but the program requires an effect the profile does not provide. The report rejects it with `unprovided_effect`.
- **Show what was not checked.** The positive case and both negative cases report `contract_coherence` and `runtime_region_isolation` as `unchecked`. Even acceptance is not evidence that either property holds.

The producer and its regression tests are in [mumei#2122](https://github.com/mumei-lang/mumei/pull/2122). The separate fixture lane in [mumei-demo#977](https://github.com/mumei-lang/mumei-demo/pull/977) checks these results against the built binary. It checks that the JSON and process exit status agree, leaves the acceptance decision to the producer, and does not replace the existing v4 evidence chain.

## Prior work reused

| Earlier work | How it informed this slice |
| --- | --- |
| [#2053: Extern axiom inventory](https://github.com/mumei-lang/mumei/issues/2053) | Reused the distinction between a declaration and evidence for it. An effect declaration or generated stub does not establish a provider. The command does not consume the inventory. |
| [#2057: Environment premise ledger](https://github.com/mumei-lang/mumei/issues/2057) | Followed the ledger's practice of making the status and scope of a claim explicit. Existing artifact replay also retains the solver process-metadata normalization added in #2094. The report does not introduce a new premise ledger. |
| [#2059: Obligation identity](https://github.com/mumei-lang/mumei/issues/2059) | Preserved the distinction between identifying a proof obligation and identifying the archived inputs to a build. This slice uses the bundle identity and dependency digests, not obligation IDs, to establish freshness. |
| [#2069: Failure mapping](https://github.com/mumei-lang/mumei/issues/2069) | Carried over the distinction between a known mismatch and a check that could not establish a result. A changed dependency is rejected; a missing live import whose freshness cannot be established is inconclusive when the root still matches. |
| [#2072: Artifact identity gate](https://github.com/mumei-lang/mumei/issues/2072) | Directly reused the multifile identity gate and the existing source, artifact, and object recheck pipeline. The link command additionally compares the live dependency tree with the pinned inputs and requires checked object-to-executable correspondence. |
| [#2079: Effect trace world parameters](https://github.com/mumei-lang/mumei/issues/2079) | Preserved the boundary between observed runtime behavior and the provider assumptions needed for a static link claim. The link check does not use a trace as evidence of provision. |
| [#2080: Profile monotonicity and subset sufficiency](https://github.com/mumei-lang/mumei/issues/2080) | Applied the same rule against widening a claim without evidence: a result in the no-external-effects profile does not establish closure for a broader profile. This slice does not invoke the profile theorem. |

## Why this was the smallest useful change

`mumei native-bundle accept-link` is opt-in and covers pinned multifile bundles in `mumei.native-multifile-no-external-effects/v1`. The build merges the source modules and compiles them into one object. This gives the check a real import graph and a reproducible artifact without claiming to model independent compilation or every loader.

The command compares the live dependency tree with the archived inputs and passes the same inputs to the existing replay path. It rejects external effect or capability requirements rather than treating declarations or stubs as providers. It also checks the reproduced object's undefined-symbol surface and requires checked object-to-executable correspondence: accepting an object alone is not enough to accept the link. Keeping this as a separate command leaves verifier verdicts, certificate formats, proof hashes, and default object acceptance unchanged.

## Vocabulary for #2082

For [#2082's stage trust table and dual-checker release mode](https://github.com/mumei-lang/mumei/issues/2082), the producer defines the vocabulary in [`mumei-core/src/native_bundle/link_closure.rs`](../../mumei-core/src/native_bundle/link_closure.rs) (`LinkClosureReport`, `LinkCheck`, and `LinkOutcome`). The versioned wire format is [`schema/native-link-closure.schema.json`](../../schema/native-link-closure.schema.json) (`mumei.native-link-closure/v1`).

| Field | Meaning in v1 |
| --- | --- |
| `module_verified` | The source recheck completed within the profile. It does not imply that the link was accepted. |
| `linked_verified` | The link was accepted within the named profile, including checked object-to-executable correspondence. It is not a general guarantee about the linked program. |
| `dependency_freshness` | Whether the current root, dependency inputs, and import graph match the pinned build. |
| `effect_closure` | Whether the checked link stays within the profile's no-external-effects boundary, including the reproduced object's symbol surface. |
| `contract_coherence` | `unchecked` for merged multifile bundles, which have no link edges. For independently built units it is `checked` or `inconsistent` once the edges are evaluated. |
| `runtime_region_isolation` | `unchecked`: the report does not establish isolation between runtime regions. |

The per-check values are `checked`, `inconsistent`, and `unchecked`; the overall outcomes are `accepted`, `rejected`, and `inconclusive`. Consumers should preserve those distinctions rather than counting an unchecked property as a pass.

## Follow-up work

- [#2123: Host/runtime effect provision and runtime region isolation](https://github.com/mumei-lang/mumei/issues/2123). The current restriction rules out ordinary I/O, but accepting it on the strength of a declaration would substitute an assumption for a check. Revisit when provider contracts bind effects to concrete host implementations, the acceptance step can recheck a region model, and positive and negative fixtures exist for both.
- [#2124: Contract coherence and loader semantics for independently built objects](https://github.com/mumei-lang/mumei/issues/2124). Implemented as `build-unit`, `link-units` and the `mumei.native-independent-units/v1` profile; see [VERIFICATION_NATIVE](../VERIFICATION_NATIVE.md#independently-built-units). The unit record pins each interface instead of recovering it from a merged build, and acceptance rebuilds every unit, so pinned text is never taken on trust. Contracts are compared for equality rather than subsumption. The loader model is static binding; dynamic loading stays out of scope. Reports for merged bundles are unchanged.
