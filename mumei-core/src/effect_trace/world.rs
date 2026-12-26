use super::{
    add_failure, runtime_observation_present, EffectFamily, EffectTrace, TerminalPostcondition,
    TerminationKind, TraceFailure, Visibility,
};
use crate::transformation_edge::FailureClassification;
use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::{fmt, marker::PhantomData};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SchedulerWorld {
    Uninterrupted,
    ExternalKill,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResourceWorld {
    Available,
    Exhaustible,
    Unspecified,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceResponseWorld {
    SuccessOnly,
    SuccessOrError,
    SuccessErrorOrPartial,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorldParameters {
    pub scheduler: SchedulerWorld,
    pub resources: ResourceWorld,
    pub service_response: ServiceResponseWorld,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObservedEffectKind {
    Request,
    Commit,
    StateCommit,
    PartialCommit,
    ErrorResponse,
    ResourceExhausted,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ObservedEffect {
    pub sequence: u64,
    pub kind: ObservedEffectKind,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UncoveredResponseKind {
    ErrorResponse,
    PartialWrite,
    ResourceExhausted,
    NoResponse,
    Aborted,
}

impl UncoveredResponseKind {
    pub fn classification(self) -> FailureClassification {
        match self {
            Self::ErrorResponse | Self::PartialWrite | Self::ResourceExhausted => {
                FailureClassification::ModelUnsupported
            }
            Self::NoResponse | Self::Aborted => FailureClassification::IncompleteExecution,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "UncoveredResponseWire")]
pub struct UncoveredResponse {
    pub request_sequence: u64,
    pub kind: UncoveredResponseKind,
}

impl UncoveredResponse {
    fn new(request_sequence: u64, kind: UncoveredResponseKind) -> Self {
        Self {
            request_sequence,
            kind,
        }
    }
}

impl Serialize for UncoveredResponse {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        UncoveredResponseWire {
            request_sequence: self.request_sequence,
            kind: self.kind,
            classification: self.kind.classification(),
        }
        .serialize(serializer)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UncoveredResponseWire {
    request_sequence: u64,
    kind: UncoveredResponseKind,
    classification: FailureClassification,
}

impl TryFrom<UncoveredResponseWire> for UncoveredResponse {
    type Error = &'static str;

    fn try_from(wire: UncoveredResponseWire) -> Result<Self, Self::Error> {
        if wire.kind.classification() != wire.classification {
            return Err("failure classification does not match the uncovered response");
        }
        Ok(Self::new(wire.request_sequence, wire.kind))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum WorldPremiseId {
    #[serde(rename = "io.trace-capture-fidelity")]
    TraceCaptureFidelity,
    #[serde(rename = "io.write-commit-observability")]
    WriteCommitObservability,
    #[serde(rename = "io.resource-exhaustion-reporting")]
    ResourceExhaustionReporting,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorldObservation {
    #[serde(deserialize_with = "deserialize_object")]
    pub parameters: WorldParameters,
    #[serde(deserialize_with = "deserialize_premise_ids")]
    pub environment_premise_ids: Vec<WorldPremiseId>,
    pub projection_available: bool,
    #[serde(deserialize_with = "deserialize_objects")]
    pub observed_effects: Vec<ObservedEffect>,
    #[serde(deserialize_with = "deserialize_objects")]
    pub uncovered_responses: Vec<UncoveredResponse>,
    pub terminal_postconditions_evaluated: bool,
}

pub(super) fn parameters_when_present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WorldParameters>, D::Error> {
    deserialize_object(deserializer).map(Some)
}

pub(super) fn observation_when_present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WorldObservation>, D::Error> {
    deserialize_object(deserializer).map(Some)
}

fn deserialize_premise_ids<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<WorldPremiseId>, D::Error> {
    let ids = Vec::<WorldPremiseId>::deserialize(deserializer)?;
    if !ids.contains(&WorldPremiseId::TraceCaptureFidelity)
        || ids
            .iter()
            .enumerate()
            .any(|(index, id)| ids[..index].contains(id))
    {
        return Err(serde::de::Error::custom(
            "environment premises must be unique and include trace capture fidelity",
        ));
    }
    Ok(ids)
}

pub(super) fn deserialize_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}

#[derive(Deserialize)]
#[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
pub(super) struct ObjectOnly<T>(#[serde(deserialize_with = "deserialize_object")] pub(super) T);

pub(super) fn deserialize_objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    Vec::<ObjectOnly<T>>::deserialize(deserializer).map(|objects| {
        objects
            .into_iter()
            .map(|ObjectOnly(object)| object)
            .collect()
    })
}

pub(super) fn observe(
    family: EffectFamily,
    parameters: WorldParameters,
    trace: &EffectTrace,
    requests: &BTreeMap<String, u64>,
    responses: &BTreeMap<String, u64>,
    postconditions: &[TerminalPostcondition],
    failures: &mut Vec<TraceFailure>,
) -> WorldObservation {
    let interrupted = trace.termination.kind == TerminationKind::ExternalIntervention;
    let expects_kill = parameters.scheduler == SchedulerWorld::ExternalKill;
    let complete = trace.capture.capture_complete
        && trace.termination.kind != TerminationKind::IncompleteCapture;
    let can_project = failures.is_empty() && complete && runtime_observation_present(trace);
    // A success-only world does not identify a fixed-input replay.
    let mut environment_premise_ids = vec![WorldPremiseId::TraceCaptureFidelity];
    if family == EffectFamily::LineWrite {
        environment_premise_ids.push(WorldPremiseId::WriteCommitObservability);
    }
    if parameters.resources == ResourceWorld::Exhaustible {
        environment_premise_ids.push(WorldPremiseId::ResourceExhaustionReporting);
    }
    let mut observation = WorldObservation {
        parameters,
        environment_premise_ids,
        projection_available: can_project,
        observed_effects: Vec::new(),
        uncovered_responses: Vec::new(),
        terminal_postconditions_evaluated: false,
    };

    if !postconditions.is_empty() && (interrupted || expects_kill) {
        add_failure(
            failures,
            "kill_prefix_terminal_postconditions",
            "terminal postconditions are incompatible with a kill world or an interrupted trace",
        );
    }
    if can_project && interrupted != expects_kill {
        add_failure(
            failures,
            "world_scheduler_mismatch",
            "observed termination does not match the declared scheduler world",
        );
    }
    if parameters.resources == ResourceWorld::Unspecified {
        add_failure(
            failures,
            "world_resources_unspecified",
            "the declared world does not assume resource availability",
        );
    }
    if !can_project {
        return observation;
    }

    let (request_kind, response_kind, _) = family.event_kinds();
    for event in trace
        .events
        .iter()
        .filter(|e| e.visibility == Visibility::Observable)
    {
        let kind = if event.kind == request_kind {
            ObservedEffectKind::Request
        } else if event.kind == response_kind {
            let Some(kind) = family.response_kind(&event.result) else {
                continue;
            };
            kind
        } else {
            continue;
        };
        let uncovered = match kind {
            ObservedEffectKind::ErrorResponse
                if parameters.service_response == ServiceResponseWorld::SuccessOnly =>
            {
                Some(UncoveredResponseKind::ErrorResponse)
            }
            ObservedEffectKind::PartialCommit
                if parameters.service_response != ServiceResponseWorld::SuccessErrorOrPartial =>
            {
                Some(UncoveredResponseKind::PartialWrite)
            }
            ObservedEffectKind::ResourceExhausted
                if parameters.resources == ResourceWorld::Available =>
            {
                Some(UncoveredResponseKind::ResourceExhausted)
            }
            _ => None,
        };
        // Use sequence numbers rather than echoing request IDs or service payloads.
        if let (Some(kind), Some(sequence)) = (
            uncovered,
            event.request_id.as_ref().and_then(|id| requests.get(id)),
        ) {
            observation
                .uncovered_responses
                .push(UncoveredResponse::new(*sequence, kind));
        }
        observation.observed_effects.push(ObservedEffect {
            sequence: event.sequence,
            kind,
        });
    }
    for (id, sequence) in requests {
        if !responses.contains_key(id) {
            // At the trace boundary, a lost acknowledgement is indistinguishable
            // from an unreceived request; neither is an observed service abort.
            let kind = if interrupted {
                UncoveredResponseKind::Aborted
            } else {
                UncoveredResponseKind::NoResponse
            };
            observation
                .uncovered_responses
                .push(UncoveredResponse::new(*sequence, kind));
        }
    }
    observation
        .uncovered_responses
        .sort_unstable_by_key(|response| response.request_sequence);
    if !observation.uncovered_responses.is_empty() {
        add_failure(
            failures,
            "world_uncovered_responses",
            "the declared world does not account for every observed or pending response",
        );
    }
    let terminal_kind_allowed = match trace.termination.kind {
        TerminationKind::Normal => true,
        TerminationKind::Abnormal => {
            !postconditions.contains(&TerminalPostcondition::NormalTermination)
        }
        TerminationKind::ExternalIntervention | TerminationKind::IncompleteCapture => false,
    };
    observation.terminal_postconditions_evaluated =
        !postconditions.is_empty() && terminal_kind_allowed && failures.is_empty();
    observation
}
