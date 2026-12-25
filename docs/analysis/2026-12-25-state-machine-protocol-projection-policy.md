# State-machine and protocol projection policy

This record answers [issue #2885](https://github.com/mumei-lang/mumei/issues/2885). It fixes what a projection from Mumei to a state-machine or protocol tool must contain before Veil, TLA+ or Quint can be evaluated. It is a design record: it adds no exporter, registers no schema, adopts no tool, and changes no verdict, certificate, Seal Grade or default route.

**Decision: no external tool pilot is justified now.** The properties Mumei can state today concern one finite state variable with at most 32 states, and the existing graph analysis already decides them. An external tool would repeat that answer. The [revisit triggers](#recommendation-and-revisit-triggers) name what would change this.

## What exists today

Mumei has two analyses over the same declarations, and they do not use the same transition relation.

| Surface | Input | What it checks | Bounds and gaps |
| --- | --- | --- | --- |
| Effect declaration (`states`, `initial`, `transition`) | `EffectDef` in the parser AST | Nothing by itself; it is the declared machine | An omitted `initial` means the first listed state |
| Temporal effect verification, [Phase 1j](../../mumei-core/src/mir_analysis/temporal_effects.rs) | The declared machine, the atom's MIR body, `effect_pre` / `effect_post` of the atom and its callees | Each `perform` and contracted call happens in a permitted state; the exit state matches `effect_post` | `MAX_EFFECT_STATES = 8`; a larger machine is skipped with a stderr warning |
| [Session protocol analysis](../../mumei-core/src/cross_spec/session_types.rs) | The declared machine and the `effect_pre` / `effect_post` of atoms in at least two files | Duality, reachable receives, progress | 32 states, 64 roles, 512 traversal steps; the state and role limits are reported in `session_analysis_skips` |
| HTTP witness predicates (`server_bound`, `server_listening`, `request_live`) | Function names matched in the [Z3 translator](../../mumei-core/src/verification/translator/temporal.rs) | Facts about handles along a call path | Written separately from the `HttpServer` effect in `std/http_server.mm`, with no generated link between them |

[Issue #2694](https://github.com/mumei-lang/mumei/issues/2694) lists a skip-reporting field as a candidate. That part now exists as `session_analysis_skips`. Its protocol-extraction and claim-census items remain open.

Four behaviors of these analyses constrain any projection:

1. **Role edges are not declared transitions.** An atom may go from `Created` to `Shipped` through two `perform` operations. The session analysis sees one edge; the declaration has two.
2. **A missing `effect_pre` has two meanings.** Phase 1j starts the body in the declared initial state. The session analysis lets the role run in any state.
3. **Duplicate transitions are not treated as nondeterminism.** If an operation is declared twice from the same state, Phase 1j keeps the last target. A tool that reads both would check a different machine.
4. **An unanalysed machine can still end in success.** In a single file, an effect with nine states and an atom that violates it verifies with exit code 0, because Phase 1j skips the machine. A passing run is therefore not evidence of conformance unless the machine is within the bound.

## Source of truth

Each fact has one owner. Everything else is derived from it.

| Fact or property | Owner | Projection may |
| --- | --- | --- |
| States, initial state, transitions | The `effect` declaration in `.mm` | Copy it mechanically |
| Role pre-state and post-state | `effect_pre` / `effect_post` on the atom | Copy them mechanically |
| Body follows the declared machine | The `.mm` body, checked by Phase 1j | Record that the check passed; never restate it |
| Duality, reachable receives, progress | The definitions in the session analysis | Generate the property from a named rule and compare results |
| Handle witness facts | The Z3 translator | Nothing; excluded until they are derived from the effect declaration |
| Fairness, message loss, number of participants | No owner today | Nothing; `.mm` cannot declare them |

**Duplication-prevention rule.** No state, transition, role, invariant or temporal property may be written by hand in an external model. Every such line must be generated from an owner above, and the projection must record which one. If a tool needs a fact that has no owner, the work stops until `.mm` can declare it. A strengthening invariant that the tool finds while proving a property may stay in the tool's proof artifact, but it is not a Mumei specification and must be regenerated or rechecked after every source change.

External files are read-only outputs. A counterexample is fixed by editing `.mm` and exporting again, never by editing the model. An extracted protocol, as proposed in #2694, stays a declaration candidate until a person accepts it into `.mm`; checking an implementation against a protocol extracted from it shows consistency only.

## Projection contract

The proposed identifier is `mumei.protocol-projection/v1`, with the profile `mumei.single-effect-protocol/v1`. Neither name is registered. An exporter would need its own PR with a schema, a validator and contract-vocabulary coverage.

The example uses the existing `OrderChannel` fixture. Angle brackets mark values computed at export time.

```json
{
  "schema": "mumei.protocol-projection/v1",
  "profile": "mumei.single-effect-protocol/v1",
  "sources": [
    {"path": "order_client.mm", "sha256": "<sha256>"},
    {"path": "order_protocol.mm", "sha256": "<sha256>"},
    {"path": "order_server.mm", "sha256": "<sha256>"}
  ],
  "effect": {
    "name": "OrderChannel",
    "source": "order_protocol.mm",
    "states": ["Idle", "RequestSent", "ResponseSent", "Settled"],
    "initial": "Idle",
    "transitions": [
      {"operation": "send_request", "from": "Idle", "to": "RequestSent"},
      {"operation": "send_response", "from": "RequestSent", "to": "ResponseSent"},
      {"operation": "settle", "from": "ResponseSent", "to": "Settled"}
    ]
  },
  "roles": [
    {"atom": "client_send_request", "source": "order_client.mm", "pre": "Idle", "post": "RequestSent", "conformance": "checked"},
    {"atom": "client_settle", "source": "order_client.mm", "pre": "ResponseSent", "post": "Settled", "conformance": "checked"},
    {"atom": "server_send_response", "source": "order_server.mm", "pre": "RequestSent", "post": "ResponseSent", "conformance": "checked"}
  ],
  "transition_relation": "roles",
  "properties": [
    {"id": "reachable_receives", "rule": "session.reachable_receives/v1", "claim": "consistency"},
    {"id": "progress", "rule": "session.progress/v1", "claim": "consistency"}
  ],
  "assumptions": ["single_protocol_instance", "atomic_role_steps"],
  "producer": {
    "mumei_version": "<version>",
    "verifier_policy_version": "<policy version>",
    "limits": {"effect_states": 8, "protocol_states": 32, "protocol_roles": 64}
  },
  "target": {"language": "<tool language>", "generator": "<name and version>", "model_sha256": "<sha256>"},
  "correspondence": {"relation": "exact_model", "status": "unverified", "validation_report_sha256": null}
}
```

Rules for the fields:

- `transition_relation` is `roles` or `declaration`, and one model uses one of them. The three session properties are defined over `roles`.
- `effect.states` keeps declaration order. `initial` is always written out, even when the source omits it.
- `conformance` is `checked` only when Phase 1j analysed this atom and passed in the same run. Otherwise the export is rejected. A role edge without a conforming body is only a claim by its author.
- `correspondence` reuses the relation and status values of the [verification evidence schema](../../schema/verification-evidence.schema.json). A producer always writes `unverified`. Only an independent validator can support `validated`, by rebuilding the expected model from the source bytes and comparing it with the generated one. The [semantic correspondence design](2026-12-24-semantic-correspondence-validation-integration.md) sets the same separation for solver input.
- Tool results are stored in a separate record that pins the projection digest. The projection never contains its own result.

### Meaning of the generated properties

| Property | Meaning in Mumei | Encoding hazard |
| --- | --- | --- |
| Reachable receives | Every required pre-state is reachable from the initial state over role edges | This is existence of a path. In a safety checker, assert that the state is *not* reached and expect a counterexample |
| Progress | At least one reachable state is required by no role | This is also existence of a path. It is weaker than "the protocol always finishes", so exporting it as an eventuality changes the claim. The analysis reports nothing when only the initial state is reachable, so the generated rule must carry that exception |
| Duality | Each sent state is accepted by another atom, unless the declaration ends there | This is a check over the role list, not over executions. Compute it before export; do not send it to a model checker |

A final state such as `Settled` has no outgoing step. Model checkers that report such states as deadlocks need an explicit stuttering step or that check turned off. The generator must record which one it used.

### Unsupported input

The exporter must reject these cases with a reason. It must not drop the item and continue.

- a role without both `effect_pre` and `effect_post`;
- more than one target for the same operation and source state;
- a state name that is not declared, or an effect with no states;
- a machine or role set over an analysis limit, or any reported analysis skip for the effect; in practice the limit is eight states, because conformance needs Phase 1j;
- roles from fewer than two files, because the session analysis then does not run and reports no skip;
- a trusted, unverified or extern atom as a role;
- parameterized effects, effect hierarchies, and state that depends on data values;
- several instances of one protocol, interleaved effects, async tasks and channels;
- unbounded participants, fairness, timing, message loss or reordering.

### Identity and freshness

A projection is current only when all of these match the present run: every source digest, the resolved effect and atom names, the Mumei version and verifier policy version, the property rule versions, the limits, the generator version and the generated model digest. A tool result additionally depends on the tool version, its configuration, its bounds and any solver it calls.

Any mismatch makes the result stale. Stale results are kept only as history. File names and timestamps are not identity, and import aliases must resolve to the declaring file so that one atom is not exported as two roles.

## What a result may claim

| Claim | Established by | Does not establish |
| --- | --- | --- |
| Consistency | The declarations agree with each other: session analysis today, or a tool run on the projection | That any body follows them |
| Conformance | Phase 1j on each body, within its limits | That the protocol is the right one |
| Model-checking evidence | An exhaustive or bounded run on the generated model, with its bounds recorded | Behavior outside the bounds, or the implementation |
| Proof evidence | A proof about the generated model, rechecked offline | That the model matches the source, unless correspondence is validated |
| Implementation truth | Nothing in this policy | — |

A projection result starts as **design evidence**: useful for review, with no effect on any verdict. It may be recorded as an Evidence record only when all of the following hold:

1. the projection was generated, is current and contains no rejected input;
2. an independent validator reports the correspondence as `validated`;
3. every role has `conformance: checked` from the same source bytes;
4. the result can be rerun or rechecked offline from pinned inputs;
5. the record names the generated model property as its subject, uses `bounded_model_checking` or `deductive_proof` as its method, and lists its bounds and assumptions.

Even then the record describes the protocol model. It does not discharge an atom's contract, and Core acceptance and Seal Grade stay behind the [external proof-backend adoption gate](../VERIFICATION_NATIVE.md#external-proof-backend-adoption-gate). A timeout, unknown result, bound limit or tool failure is recorded as such and never as success. If the tool and the session analysis disagree, neither result is used until the cause is found.

## Tool fit

This comparison covers contract fit only. No tool was run.

| Tool | Fit | Cost or mismatch |
| --- | --- | --- |
| Veil | A transition-system verifier embedded in Lean 4 that supports model checking and proof. It fits best if a protocol needs a proof for any number of participants. | It currently pins Lean 4.36.0 while `mumei-lean` pins 4.15.0, so sharing Lean does not mean sharing a build or a proof environment. A pilot needs its own pinned environment. |
| TLA+ | Mature explicit-state model checking and direct expression of fairness and liveness. It fits best for finite interleaving and "always finishes" questions. | Existence-of-path properties need the inverted encoding above. A TLC run is model-checking evidence, not a proof artifact. |
| Quint | A typed syntax on the same logic as TLA+, with a simulator and model-checking backends. It fits best as a readable generated model. | A simulation run is finite execution, not exhaustive checking. The backend is a separate identity to pin. |

The roadmap says to assess Veil first when a Lean-aligned protocol pilot is demanded. This policy narrows that demand to a protocol that needs an unbounded proof; Lean alignment alone is not a reason to choose it. If the need is finite interleaving or liveness under fairness, evaluate TLA+ or Quint first.

## Pilot admission criteria

The reserved use case is the `OrderChannel` protocol in [`tests/fixtures/session_types`](../../tests/fixtures/session_types), with `PaymentChannel` as the failing counterpart. They already have opposite, tested outcomes: the first is accepted and the second reports `deadlock_no_progress`.

`OrderChannel` alone can only test the export path. A pilot is admitted when all of these are true:

1. a named user or issue asks a protocol question that the current analyses cannot answer, and `.mm` can declare every fact it needs;
2. the exporter and an independent correspondence validator exist and pass the controls below;
3. the exported `OrderChannel` and `PaymentChannel` models reproduce the current session results before the new question is tried;
4. tool, configuration, bounds, time and memory limits and expected results are fixed before the run;
5. the tool runs offline from pinned versions, and its license and maintenance cost have been reviewed;
6. success and stop conditions are written down, including that a pass does not lead to adoption.

### Negative controls

| Change | Required result |
| --- | --- |
| Use `PaymentChannel`, where no role performs `finish` | Progress fails, matching `deadlock_no_progress` |
| Remove `server_send_response`, with the two client atoms in separate files so that session analysis still runs | `client_send_request` has no dual receiver and `client_settle` is an unreachable receive |
| Change one transition or role in the generated model only | Correspondence validation fails, even if the tool passes |
| Change a source file after export | The projection and its results are stale |
| Omit `effect_pre`, or declare one operation twice from the same state | Export is rejected |
| Use a nine-state effect, or the 33-state `BulkChannel` fixture | Export is rejected; the skip is not read as a pass |
| Make a body violate its declared post-state | Conformance fails and the export is rejected |
| Encode progress as an eventuality | The validator rejects the property rule |
| Lower the search bound, or stop the tool early | The result is bounded or unknown, not established |

## Recommendation and revisit triggers

Do not start a pilot, and do not build the exporter ahead of demand. Reopen the decision when one of these happens:

- a protocol needs several concurrent instances, interleaved effects or an unbounded number of participants, and `.mm` gains a way to declare them;
- a user needs a liveness guarantee under a stated fairness assumption, and `.mm` can declare that assumption;
- a real protocol exceeds the current state or role limits and raising the limits is not enough.

Two gaps in the current checks matter more than any external tool, because they affect results today. Each needs its own Core change:

1. Phase 1j should report a skipped machine as inconclusive, as the session analysis already does, instead of allowing success.
2. A duplicate operation from the same state should be rejected, or given a defined meaning.

If demand appears, the order is: close those two gaps, add the exporter and schema, add the independent validator, then run the pilot.
