# Loaded and regenerated evidence

A freshness key names the inputs used to find evidence. It does not compare the
evidence that was found with the result of a new run. Compare the full loaded
identity to an independently generated reference when checking regeneration.
These checks do not rerun the solver on cache hits, authenticate artifacts, or
replace verification of a certificate against its source.

| Artifact | Where the comparison lives | What is compared |
| --- | --- | --- |
| Certificate | `mumei-core/src/proof_cert/bundle_io.rs`: `compare_loaded_certificate` | A normalized JSON value of the complete typed `ProofCertificate`. Obligation fields include each atom's name, clauses, body, quantifiers, encoding and translator IR. Dependencies, dependency hashes, effects and assumed clauses are included, as are proof and content hashes, effective settings, verifier policy version, solver version, outcomes and the atom list. Both certificates must pass their integrity check before the derived certificate hashes are excluded. |
| Proof-store entry | `mumei-core/src/resolver/proof_store.rs`: `ProofStore::compare_fresh_entry` | The loaded entry first passes the existing path, schema, policy/key-input and content-digest checks. The comparison then checks the atom name and key inputs and a normalized JSON value of the full `VerificationCacheEntry`, including dependencies, type dependencies, result, skipped clauses, invariants, cover results and assurance data. The existing proof hash binds the obligation, dependency inputs and verifier policy; the entry has no standalone obligation program. |
| Lean request bundle | `mumei-core/src/proof_cert/bundle_io.rs`: `compare_loaded_escalation_bundle` | A normalized JSON value of the complete typed `EscalationBundle`, including the ordered candidate list, obligation kind and terms, translator IR and binder mapping, effects, dependency names, proof/content hashes, translation version and lemma hash, and the bundle schema and summary. The current wire format has no standalone assumption list, dependency hashes or verifier policy field; inputs committed to by the existing proof hash are not recovered from it. |
| Native descriptor | `mumei-core/src/native_bundle.rs`: `load_pinned_*_record`, `check_*_identity` and `check_file_identities` | Descriptor bytes are pinned by Build ID. The source binding is re-derived from the supplied source, including specification, implementation, dependency and translation pins; the admitted profile and toolchain/settings are checked separately. The complete role-to-`ContentIdentity { sha256, bytes }` map binds the LLVM IR, object, certificate and executable bytes. Multifile records also pin the source-member bytes and import graph. |

The certificate comparison excludes the generation timestamp, solver process
start/end timestamps, counterexample validation timestamp and the derived
certificate hash. After validating the persisted digest, the store excludes only
the payload timestamp and sorts the direct dependency list: those names come
from a set, not a sequence. The Lean request bundle excludes only its envelope
timestamp. Before normalization, the regeneration gates reject duplicate JSON
keys and representations that would gain or lose fields during typed decoding
and re-encoding. Ordinary certificate and store loaders retain their existing
compatibility behavior. The gates do not compare raw JSON formatting or object
member order. All other arrays remain ordered.

`scripts/check_proof_bundle_drift.py --certs-dir` independently rebuilds the
package from the newly generated std certificates and compares the complete JSON
values, including the module and path sets, certificate fields, summary and
translation provenance. Only the package-generation timestamp and the
caller-supplied distribution label are excluded from equality, but both must
still be present as nonempty strings. Compiler versions and
timestamps **inside** the packaged certificates must match their input files.
The packaging comparison preserves exact decimal values without requiring
identical spelling (for example, `1e-1` and `0.1` match). The Rust comparisons
use values in their typed schema, including its floating-point fields; neither
is a raw JSON byte comparison. Running without `--certs-dir` checks the metrics
and verdict baseline only.

The native reproducibility test compares descriptor and member files directly
as bytes and checks a loaded bundle against the Build ID of a separate build.
There are no member-byte exclusions: the certificate timestamp for current
native descriptors is a fixed value. Wall-clock build time and raw linker
arguments are reported outside the descriptor and are not pinned.

The regeneration checks use the existing certificate, store and escalation
formats. The [obligation ID prototype](OBLIGATION_ID_POC.md) covers only a
subset of declaration preconditions; it is not used as an equality key for
complete artifacts. The [acceptance-path inventory](analysis/2026-12-20-acceptance-path-inventory.md)
describes which checks take place during ordinary verification and reuse.

- [#2073](https://github.com/mumei-lang/mumei/issues/2073): Use the acceptance-path
  inventory to locate construction and reuse gates; the certificate comparison
  checks regeneration, not permission to construct or reuse evidence.
- [#2074](https://github.com/mumei-lang/mumei/issues/2074): Use
  `ProofStore::compare_fresh_entry` to compare a persisted payload with a fresh
  reference independently of whether its key permits reuse.
- [#2075](https://github.com/mumei-lang/mumei/issues/2075): Keep translator, source,
  toolchain and settings pins separate from the result of a rerun. A matching
  freshness key does not establish that a check ran again.
