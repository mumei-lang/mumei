use super::{
    add_failure, runtime_observation_present, EffectTrace, TerminationKind, TraceFailure,
    Visibility, REQUEST_KIND, RESPONSE_KIND,
};
use crate::transformation_edge::FailureClassification;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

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
    Unspecified,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceResponseWorld {
    SuccessOnly,
    SuccessOrError,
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
    ErrorResponse,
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
    NoResponse,
    Aborted,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UncoveredResponse {
    pub request_sequence: u64,
    pub kind: UncoveredResponseKind,
    pub classification: FailureClassification,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorldObservation {
    pub parameters: WorldParameters,
    pub environment_premise_ids: Vec<String>,
    pub observed_effects: Vec<ObservedEffect>,
    pub uncovered_responses: Vec<UncoveredResponse>,
    pub terminal_postconditions_evaluated: bool,
}

pub(super) fn parameters_when_present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WorldParameters>, D::Error> {
    WorldParameters::deserialize(deserializer).map(Some)
}

pub(super) fn observation_when_present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WorldObservation>, D::Error> {
    WorldObservation::deserialize(deserializer).map(Some)
}

pub(super) fn observe(
    parameters: WorldParameters,
    trace: &EffectTrace,
    requests: &BTreeMap<String, u64>,
    responses: &BTreeMap<String, u64>,
    has_terminal_postconditions: bool,
    failures: &mut Vec<TraceFailure>,
) -> WorldObservation {
    let interrupted = trace.termination.kind == TerminationKind::ExternalIntervention;
    let expects_kill = parameters.scheduler == SchedulerWorld::ExternalKill;
    let normal = trace.termination.kind == TerminationKind::Normal;
    let complete = trace.capture.capture_complete
        && trace.termination.kind != TerminationKind::IncompleteCapture;
    let can_project = failures.is_empty() && complete && runtime_observation_present(trace);
    // These are references to existing ledger assumptions, not new evidence that they hold.
    let mut environment_premise_ids = vec!["io.trace-capture-fidelity".to_owned()];
    if parameters.service_response == ServiceResponseWorld::SuccessOnly && normal {
        environment_premise_ids.push("io.fixed-input-stream".to_owned());
    }
    let mut observation = WorldObservation {
        parameters,
        environment_premise_ids,
        observed_effects: Vec::new(),
        uncovered_responses: Vec::new(),
        terminal_postconditions_evaluated: false,
    };

    if has_terminal_postconditions {
        if interrupted || expects_kill {
            add_failure(
                failures,
                "kill_prefix_terminal_postconditions",
                "a kill prefix cannot carry normal-completion postconditions",
            );
        } else if trace.termination.kind == TerminationKind::Abnormal {
            add_failure(
                failures,
                "abnormal_termination",
                "normal-completion postconditions do not apply to abnormal termination",
            );
        }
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

    for event in trace
        .events
        .iter()
        .filter(|e| e.visibility == Visibility::Observable)
    {
        let kind = match event.kind.as_str() {
            REQUEST_KIND => ObservedEffectKind::Request,
            RESPONSE_KIND
                if event
                    .result
                    .get("status")
                    .and_then(serde_json::Value::as_str)
                    == Some("error") =>
            {
                if parameters.service_response == ServiceResponseWorld::SuccessOnly {
                    // The correlation has already been checked; use sequence numbers rather
                    // than echoing caller-supplied request IDs or service payloads.
                    if let Some(sequence) =
                        event.request_id.as_ref().and_then(|id| requests.get(id))
                    {
                        observation.uncovered_responses.push(UncoveredResponse {
                            request_sequence: *sequence,
                            kind: UncoveredResponseKind::ErrorResponse,
                            classification: FailureClassification::ModelUnsupported,
                        });
                    }
                }
                ObservedEffectKind::ErrorResponse
            }
            RESPONSE_KIND => ObservedEffectKind::Commit,
            _ => continue,
        };
        observation.observed_effects.push(ObservedEffect {
            sequence: event.sequence,
            kind,
        });
    }
    for (id, sequence) in requests {
        if !responses.contains_key(id) {
            // Missing confirmation at the boundary is not an observed service abort.
            observation.uncovered_responses.push(UncoveredResponse {
                request_sequence: *sequence,
                kind: if interrupted {
                    UncoveredResponseKind::Aborted
                } else {
                    UncoveredResponseKind::NoResponse
                },
                classification: FailureClassification::IncompleteExecution,
            });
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
    observation.terminal_postconditions_evaluated =
        has_terminal_postconditions && normal && failures.is_empty();
    observation
}
