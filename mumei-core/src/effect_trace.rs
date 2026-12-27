//! Minimal schema-versioned effect-event trace profile and deterministic checker.
//!
//! This module checks finite runtime observations only. A `checked` result means
//! the supplied finite trace satisfies the declared narrow profile; it is not a
//! deductive proof, proof-certificate promotion, or a claim about unobserved
//! executions.

use crate::strict_json;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

mod world;
pub use world::{
    ObservedEffect, ObservedEffectKind, ResourceWorld, SchedulerWorld, ServiceResponseWorld,
    UncoveredResponse, UncoveredResponseKind, WorldObservation, WorldParameters, WorldPremiseId,
};

pub const PROFILE_SCHEMA: &str = "mumei.effect-trace-profile/v1";
pub const TRACE_SCHEMA: &str = "mumei.effect-trace/v1";
pub const REPORT_SCHEMA: &str = "mumei.effect-trace-check/v1";
pub const LINE_READ_DOMAIN: &str = "single_file_line_read.v1";
pub const LINE_READ_OPERATION: &str = "read_all_lines";
pub const LINE_WRITE_DOMAIN: &str = "single_file_line_write.v1";
pub const LINE_WRITE_OPERATION: &str = "write_all_lines";
pub const MAX_INPUT_BYTES: usize = 65_536;
pub const FINITE_OBSERVATION_BOUNDARY: &str = "finite runtime observation only: checked means this trace satisfies the declared narrow profile, not that all executions satisfy it deductively; profile-external behavior, OS/filesystem semantics, runtime capture completeness, loader behavior and producer authenticity remain outside the check unless separately evidenced";
pub const PROOF_RELATIONSHIP: &str = "finite_runtime_observation_not_deductive_proof";

const REQUEST_KIND: &str = "file_line_read_request";
const RESPONSE_KIND: &str = "file_line_read_response";
const WRITE_REQUEST_KIND: &str = "file_line_write_request";
const WRITE_RESPONSE_KIND: &str = "file_line_write_response";
const INTERNAL_KIND: &str = "internal_state_transition";
const EFFECT: &str = "file_line_read";
const WRITE_EFFECT: &str = "file_line_write";
const INTERNAL_EFFECT: &str = "internal";

#[derive(Clone, Copy, PartialEq, Eq)]
enum EffectFamily {
    LineRead,
    LineWrite,
}

impl EffectFamily {
    fn from_profile(profile: &TraceProfile) -> Result<Self, TraceInputError> {
        let family = match (profile.effect_domain.as_str(), profile.operation.as_str()) {
            (LINE_READ_DOMAIN, LINE_READ_OPERATION) => Self::LineRead,
            (LINE_WRITE_DOMAIN, LINE_WRITE_OPERATION) => Self::LineWrite,
            _ => return Err(TraceInputError::InvalidValue),
        };
        let (request, response, _) = family.event_kinds();
        let (wrong_invariant, wrong_postcondition) = match family {
            Self::LineRead => (
                AlwaysInvariant::NoRequestAfterPartialWrite,
                TerminalPostcondition::AllWritesCommitted,
            ),
            Self::LineWrite => (
                AlwaysInvariant::NoRequestAfterEof,
                TerminalPostcondition::EofObserved,
            ),
        };
        if profile.event_vocabulary.request != request
            || profile.event_vocabulary.response != response
            || profile.event_vocabulary.internal != INTERNAL_KIND
            || profile.always_invariants.contains(&wrong_invariant)
            || profile
                .terminal_postconditions
                .contains(&wrong_postcondition)
        {
            return Err(TraceInputError::InvalidValue);
        }
        Ok(family)
    }

    fn event_kinds(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::LineRead => (REQUEST_KIND, RESPONSE_KIND, EFFECT),
            Self::LineWrite => (WRITE_REQUEST_KIND, WRITE_RESPONSE_KIND, WRITE_EFFECT),
        }
    }

    fn valid_request_arguments(self, value: &Value) -> bool {
        value.as_object().is_some_and(|arguments| {
            arguments
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(non_empty)
                && match self {
                    Self::LineRead => arguments.len() == 1,
                    Self::LineWrite => {
                        arguments.len() == 2 && arguments.get("line").is_some_and(Value::is_string)
                    }
                }
        })
    }

    fn response_kind(self, value: &Value) -> Option<ObservedEffectKind> {
        let result = value.as_object()?;
        let status = result.get("status")?.as_str()?;
        let has_string = |key| {
            result
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(non_empty)
        };
        let has_bytes = || {
            result
                .get("bytes_written")
                .and_then(Value::as_u64)
                .is_some()
        };
        match (self, status) {
            // A successful read response is not evidence of an external state change.
            (Self::LineRead, "ok")
                if result.len() == 2 && result.get("line").is_some_and(Value::is_string) =>
            {
                Some(ObservedEffectKind::Commit)
            }
            (Self::LineRead, "eof") if result.len() == 1 => Some(ObservedEffectKind::Commit),
            (Self::LineWrite, "committed") if result.len() == 2 && has_bytes() => {
                Some(ObservedEffectKind::StateCommit)
            }
            (Self::LineWrite, "partial")
                if result.len() == 3 && has_bytes() && has_string("error") =>
            {
                Some(ObservedEffectKind::PartialCommit)
            }
            (Self::LineWrite, "resource_exhausted")
                if result.len() == 3 && has_string("resource") && has_string("error") =>
            {
                Some(ObservedEffectKind::ResourceExhausted)
            }
            (_, "error") if result.len() == 2 && has_string("error") => {
                Some(ObservedEffectKind::ErrorResponse)
            }
            _ => None,
        }
    }
}

fn required_nullable_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TraceStatus {
    Checked,
    Assumed,
    Unchecked,
    Unsupported,
    Inconsistent,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AlwaysInvariant {
    RequestPrecedesResponse,
    ResponseRequiresRequest,
    AtMostOneResponsePerRequest,
    NoRequestAfterEof,
    NoRequestAfterPartialWrite,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPostcondition {
    NormalTermination,
    EofObserved,
    NoUnresolvedRequests,
    AllWritesCommitted,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecheckState {
    Available,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Observable,
    Internal,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminationKind {
    Normal,
    Abnormal,
    ExternalIntervention,
    IncompleteCapture,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObservationKind {
    FiniteRuntimeObservation,
    StaticInference,
    AgentGeneratedClaim,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EventVocabulary {
    pub request: String,
    pub response: String,
    pub internal: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProfileAssumptions {
    pub os: Vec<String>,
    pub runtime: Vec<String>,
    pub loader: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConsumerRecheck {
    pub state: RecheckState,
    #[serde(deserialize_with = "required_nullable_string")]
    pub procedure: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TraceProfile {
    pub schema_version: String,
    pub profile_id: String,
    pub effect_domain: String,
    pub operation: String,
    #[serde(deserialize_with = "world::deserialize_object")]
    pub event_vocabulary: EventVocabulary,
    pub always_invariants: Vec<AlwaysInvariant>,
    pub terminal_postconditions: Vec<TerminalPostcondition>,
    #[serde(deserialize_with = "world::deserialize_object")]
    pub assumptions: ProfileAssumptions,
    #[serde(deserialize_with = "world::deserialize_object")]
    pub consumer_recheck: ConsumerRecheck,
    pub boundary: String,
    #[serde(
        default,
        deserialize_with = "world::parameters_when_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub world: Option<WorldParameters>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TraceSubject {
    pub kind: String,
    pub identity: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TraceCapture {
    pub observation_kind: ObservationKind,
    pub runtime_observed: bool,
    pub capture_complete: bool,
    pub producer: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TraceEvent {
    pub sequence: u64,
    pub visibility: Visibility,
    pub kind: String,
    pub effect: String,
    #[serde(deserialize_with = "required_nullable_string")]
    pub request_id: Option<String>,
    pub arguments: Value,
    pub result: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TraceTermination {
    pub kind: TerminationKind,
    #[serde(deserialize_with = "required_nullable_string")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EffectTrace {
    pub schema_version: String,
    pub trace_id: String,
    pub subject: TraceSubject,
    pub capture: TraceCapture,
    pub events: Vec<TraceEvent>,
    pub termination: TraceTermination,
    pub boundary: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TraceFailure {
    pub kind: String,
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct TraceCheckReport {
    pub schema_version: String,
    pub profile_id: String,
    pub trace_id: String,
    pub status: TraceStatus,
    pub runtime_observation_present: bool,
    pub proof_relationship: String,
    pub total_event_count: u64,
    pub observable_event_count: u64,
    pub internal_event_count: u64,
    #[serde(deserialize_with = "world::deserialize_objects")]
    pub failures: Vec<TraceFailure>,
    pub boundary: String,
    #[serde(
        default,
        deserialize_with = "world::observation_when_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub world: Option<WorldObservation>,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct ReportWire(#[serde(with = "TraceCheckReport")] TraceCheckReport);

impl Serialize for TraceCheckReport {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for TraceCheckReport {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ReportWire(report) = world::deserialize_object(deserializer)?;
        if report.schema_version != REPORT_SCHEMA
            || report.boundary != FINITE_OBSERVATION_BOUNDARY
            || report.proof_relationship != PROOF_RELATIONSHIP
            || report.profile_id.is_empty()
            || report.trace_id.is_empty()
            || report
                .failures
                .iter()
                .any(|failure| failure.kind.is_empty())
        {
            return Err(serde::de::Error::custom(
                "invalid effect trace report field value",
            ));
        }
        Ok(report)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceInputError {
    InputTooLarge,
    InvalidShape,
    InvalidValue,
}

impl fmt::Display for TraceInputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InputTooLarge => "effect trace input exceeds size limit",
            Self::InvalidShape => "invalid effect trace JSON shape",
            Self::InvalidValue => "invalid effect trace field value",
        })
    }
}

impl std::error::Error for TraceInputError {}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, TraceInputError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(TraceInputError::InputTooLarge);
    }
    strict_json::parse(bytes).map_err(|_| TraceInputError::InvalidShape)?;
    serde_json::from_slice(bytes).map_err(|_| TraceInputError::InvalidShape)
}

fn non_empty(value: &str) -> bool {
    !value.is_empty() && value.trim() == value
}

fn unique_strings(values: impl IntoIterator<Item = String>) -> bool {
    let mut seen = BTreeSet::new();
    values.into_iter().all(|value| seen.insert(value))
}

fn validate_profile(profile: &TraceProfile) -> Result<(), TraceInputError> {
    if profile.schema_version != PROFILE_SCHEMA
        || !non_empty(&profile.profile_id)
        || profile.boundary != FINITE_OBSERVATION_BOUNDARY
    {
        return Err(TraceInputError::InvalidValue);
    }
    EffectFamily::from_profile(profile)?;
    let invariant_names: Vec<String> = profile
        .always_invariants
        .iter()
        .map(|invariant| format!("{invariant:?}"))
        .collect();
    let postcondition_names: Vec<String> = profile
        .terminal_postconditions
        .iter()
        .map(|postcondition| format!("{postcondition:?}"))
        .collect();
    if !unique_strings(invariant_names) || !unique_strings(postcondition_names) {
        return Err(TraceInputError::InvalidValue);
    }
    let assumptions_nonempty = profile
        .assumptions
        .os
        .iter()
        .chain(&profile.assumptions.runtime)
        .chain(&profile.assumptions.loader)
        .all(|assumption| non_empty(assumption));
    if !assumptions_nonempty
        || profile.assumptions.os.is_empty()
        || profile.assumptions.runtime.is_empty()
        || profile.assumptions.loader.is_empty()
    {
        return Err(TraceInputError::InvalidValue);
    }
    match profile.consumer_recheck.state {
        RecheckState::Available
            if profile
                .consumer_recheck
                .procedure
                .as_ref()
                .is_some_and(|procedure| non_empty(procedure))
                && non_empty(&profile.consumer_recheck.reason) => {}
        RecheckState::Unavailable
            if profile.consumer_recheck.procedure.is_none()
                && non_empty(&profile.consumer_recheck.reason) => {}
        _ => return Err(TraceInputError::InvalidValue),
    }
    Ok(())
}

fn validate_trace(trace: &EffectTrace) -> Result<(), TraceInputError> {
    if trace.schema_version != TRACE_SCHEMA
        || !non_empty(&trace.trace_id)
        || !non_empty(&trace.subject.kind)
        || !non_empty(&trace.subject.identity)
        || !non_empty(&trace.capture.producer)
        || trace.boundary != FINITE_OBSERVATION_BOUNDARY
    {
        return Err(TraceInputError::InvalidValue);
    }
    if trace.events.len() > 1_024 {
        return Err(TraceInputError::InvalidValue);
    }
    if let Some(detail) = &trace.termination.detail {
        if !non_empty(detail) {
            return Err(TraceInputError::InvalidValue);
        }
    }
    for event in &trace.events {
        if !non_empty(&event.kind) || !non_empty(&event.effect) {
            return Err(TraceInputError::InvalidValue);
        }
        if let Some(request_id) = &event.request_id {
            if !non_empty(request_id) {
                return Err(TraceInputError::InvalidValue);
            }
        }
    }
    Ok(())
}

pub fn decode_profile(bytes: &[u8]) -> Result<TraceProfile, TraceInputError> {
    let world::ObjectOnly(profile) = decode(bytes)?;
    validate_profile(&profile)?;
    Ok(profile)
}

pub fn decode_trace(bytes: &[u8]) -> Result<EffectTrace, TraceInputError> {
    let trace: EffectTrace = decode(bytes)?;
    validate_trace(&trace)?;
    Ok(trace)
}

fn failure(kind: &str, detail: impl Into<String>) -> TraceFailure {
    TraceFailure {
        kind: kind.to_owned(),
        detail: detail.into(),
    }
}

fn has_invariant(profile: &TraceProfile, invariant: AlwaysInvariant) -> bool {
    profile.always_invariants.contains(&invariant)
        || (profile.world.is_some()
            && matches!(
                invariant,
                AlwaysInvariant::RequestPrecedesResponse
                    | AlwaysInvariant::ResponseRequiresRequest
                    | AlwaysInvariant::AtMostOneResponsePerRequest
            ))
}

fn has_postcondition(profile: &TraceProfile, postcondition: TerminalPostcondition) -> bool {
    profile.terminal_postconditions.contains(&postcondition)
}

fn add_failure(failures: &mut Vec<TraceFailure>, kind: &'static str, detail: impl Into<String>) {
    failures.push(failure(kind, detail));
}

fn request_response_failures(
    family: EffectFamily,
    profile: &TraceProfile,
    trace: &EffectTrace,
) -> (Vec<TraceFailure>, Option<WorldObservation>) {
    let capture_incomplete = !trace.capture.capture_complete
        || trace.termination.kind == TerminationKind::IncompleteCapture;
    let mut failures = Vec::new();
    let mut last_sequence = None;
    let mut request_positions: BTreeMap<String, u64> = BTreeMap::new();
    let mut response_positions: BTreeMap<String, u64> = BTreeMap::new();
    let mut eof_sequence: Option<u64> = None;
    let mut partial_write_sequence: Option<u64> = None;
    let mut noncommitted_write_observed = false;
    let mut single_file_path: Option<&str> = None;
    let (request_kind, response_kind, effect) = family.event_kinds();
    let declared_request_positions: BTreeMap<String, u64> = trace
        .events
        .iter()
        .filter(|event| event.kind == request_kind)
        .filter_map(|event| {
            event
                .request_id
                .as_ref()
                .map(|request_id| (request_id.clone(), event.sequence))
        })
        .collect();

    for event in &trace.events {
        if let Some(previous) = last_sequence {
            if event.sequence <= previous {
                add_failure(
                    &mut failures,
                    "event_order_violation",
                    format!(
                        "event sequence {} does not increase after {}",
                        event.sequence, previous
                    ),
                );
            }
        }
        last_sequence = Some(event.sequence);

        if event.visibility == Visibility::Internal {
            if event.kind == request_kind || event.kind == response_kind {
                add_failure(
                    &mut failures,
                    "observability_mismatch",
                    format!(
                        "domain request/response at sequence {} is marked internal",
                        event.sequence
                    ),
                );
            } else if event.kind != INTERNAL_KIND || event.effect != INTERNAL_EFFECT {
                add_failure(
                    &mut failures,
                    "unsupported_effect_event",
                    format!(
                        "internal event at sequence {} uses unsupported kind/effect",
                        event.sequence
                    ),
                );
            }
            continue;
        }
        if event.effect == INTERNAL_EFFECT || event.kind == INTERNAL_KIND {
            add_failure(
                &mut failures,
                "observability_mismatch",
                format!(
                    "internal event at sequence {} is marked observable",
                    event.sequence
                ),
            );
            continue;
        }
        if event.effect != effect || (event.kind != request_kind && event.kind != response_kind) {
            add_failure(
                &mut failures,
                "unsupported_effect_event",
                format!(
                    "observable event at sequence {} uses unsupported kind/effect",
                    event.sequence
                ),
            );
            continue;
        }

        let Some(request_id) = event.request_id.as_deref() else {
            add_failure(
                &mut failures,
                "malformed_domain_event",
                format!(
                    "domain event at sequence {} has no request id",
                    event.sequence
                ),
            );
            continue;
        };
        if event.kind == request_kind {
            if !family.valid_request_arguments(&event.arguments) || !event.result.is_null() {
                add_failure(
                    &mut failures,
                    "malformed_domain_event",
                    format!(
                        "request at sequence {} has invalid arguments or result",
                        event.sequence
                    ),
                );
            }
            if let Some(path) = event
                .arguments
                .as_object()
                .and_then(|arguments| arguments.get("path"))
                .and_then(Value::as_str)
            {
                if let Some(first_path) = single_file_path {
                    if first_path != path {
                        add_failure(
                            &mut failures,
                            "multiple_file_paths",
                            format!(
                                "request at sequence {} leaves the single-file profile",
                                event.sequence
                            ),
                        );
                    }
                } else {
                    single_file_path = Some(path);
                }
            }
            if request_positions
                .insert(request_id.to_owned(), event.sequence)
                .is_some()
            {
                add_failure(
                    &mut failures,
                    "duplicate_request_id",
                    format!("request id is reused at sequence {}", event.sequence),
                );
            }
            if has_invariant(profile, AlwaysInvariant::NoRequestAfterEof)
                && eof_sequence.is_some_and(|eof| event.sequence > eof)
            {
                add_failure(
                    &mut failures,
                    "request_after_eof",
                    format!("request at sequence {} occurs after EOF", event.sequence),
                );
            }
            if has_invariant(profile, AlwaysInvariant::NoRequestAfterPartialWrite)
                && partial_write_sequence.is_some_and(|partial| event.sequence > partial)
            {
                add_failure(
                    &mut failures,
                    "request_after_partial_write",
                    format!(
                        "request at sequence {} occurs after a partial write",
                        event.sequence
                    ),
                );
            }
        } else if event.kind == response_kind {
            let observed_kind = family.response_kind(&event.result);
            if observed_kind.is_none() || !event.arguments.is_null() {
                add_failure(
                    &mut failures,
                    "malformed_domain_event",
                    format!(
                        "response at sequence {} has invalid result or arguments",
                        event.sequence
                    ),
                );
            }
            match declared_request_positions.get(request_id).copied() {
                None if has_invariant(profile, AlwaysInvariant::ResponseRequiresRequest)
                    && !capture_incomplete =>
                {
                    add_failure(
                        &mut failures,
                        "response_without_request",
                        format!(
                            "response at sequence {} has no matching request",
                            event.sequence
                        ),
                    );
                }
                Some(request_sequence)
                    if has_invariant(profile, AlwaysInvariant::RequestPrecedesResponse)
                        && event.sequence <= request_sequence =>
                {
                    add_failure(
                        &mut failures,
                        "response_before_request",
                        format!(
                            "response at sequence {} does not follow its request",
                            event.sequence
                        ),
                    );
                }
                _ => {}
            }
            if has_invariant(profile, AlwaysInvariant::AtMostOneResponsePerRequest)
                && response_positions
                    .insert(request_id.to_owned(), event.sequence)
                    .is_some()
            {
                add_failure(
                    &mut failures,
                    "duplicate_response",
                    format!(
                        "multiple responses share a request id at sequence {}",
                        event.sequence
                    ),
                );
            } else if !has_invariant(profile, AlwaysInvariant::AtMostOneResponsePerRequest) {
                response_positions.insert(request_id.to_owned(), event.sequence);
            }
            if family == EffectFamily::LineRead
                && event.result.get("status").and_then(Value::as_str) == Some("eof")
            {
                eof_sequence.get_or_insert(event.sequence);
            }
            if family == EffectFamily::LineWrite {
                noncommitted_write_observed |=
                    observed_kind != Some(ObservedEffectKind::StateCommit);
                if observed_kind == Some(ObservedEffectKind::PartialCommit) {
                    partial_write_sequence.get_or_insert(event.sequence);
                }
            }
        }
    }

    let world = profile.world.map(|parameters| {
        world::observe(
            family,
            parameters,
            trace,
            &request_positions,
            &response_positions,
            &profile.terminal_postconditions,
            &mut failures,
        )
    });
    let terminal_evaluation_complete = world.as_ref().map_or(
        trace.capture.capture_complete
            && matches!(
                trace.termination.kind,
                TerminationKind::Normal | TerminationKind::Abnormal
            ),
        |observation| observation.terminal_postconditions_evaluated,
    );
    if terminal_evaluation_complete
        && has_postcondition(profile, TerminalPostcondition::NoUnresolvedRequests)
    {
        for (request_id, request_sequence) in &request_positions {
            if !response_positions.contains_key(request_id) {
                add_failure(
                    &mut failures,
                    "unresolved_request",
                    format!("request at sequence {request_sequence} has no response"),
                );
            }
        }
    }
    if terminal_evaluation_complete
        && has_postcondition(profile, TerminalPostcondition::EofObserved)
        && eof_sequence.is_none()
    {
        add_failure(
            &mut failures,
            "terminal_postcondition_violated",
            "no EOF response observed before termination",
        );
    }
    if terminal_evaluation_complete
        && has_postcondition(profile, TerminalPostcondition::AllWritesCommitted)
        && (noncommitted_write_observed
            || request_positions.iter().any(|(id, request)| {
                response_positions
                    .get(id)
                    .is_none_or(|response| response <= request)
            }))
    {
        add_failure(
            &mut failures,
            "terminal_postcondition_violated",
            "not every observed write received a committed response",
        );
    }
    (failures, world)
}

fn runtime_observation_present(trace: &EffectTrace) -> bool {
    trace.capture.runtime_observed
        && trace.capture.observation_kind == ObservationKind::FiniteRuntimeObservation
}

pub fn check_trace(profile: &TraceProfile, trace: &EffectTrace) -> TraceCheckReport {
    let (mut failures, world) = match EffectFamily::from_profile(profile) {
        Ok(family) => request_response_failures(family, profile, trace),
        Err(_) => (
            vec![failure(
                "unsupported_effect_event",
                "profile uses an unsupported effect family or rules",
            )],
            None,
        ),
    };

    if !runtime_observation_present(trace) {
        failures.push(failure(
            "runtime_observation_absent",
            "trace does not contain a finite runtime observation",
        ));
    }
    if !trace.capture.capture_complete
        || trace.termination.kind == TerminationKind::IncompleteCapture
    {
        failures.push(failure("capture_incomplete", "trace capture is incomplete"));
    }
    if trace.termination.kind == TerminationKind::ExternalIntervention {
        failures.push(failure(
            "external_intervention",
            "external intervention prevents treating the finite observation as a clean completed run",
        ));
    }
    if trace.termination.kind == TerminationKind::Abnormal
        && has_postcondition(profile, TerminalPostcondition::NormalTermination)
    {
        failures.push(failure(
            "abnormal_termination",
            "trace terminated abnormally before the terminal postcondition could hold",
        ));
    }

    let has_kind = |kind: &str| failures.iter().any(|failure| failure.kind == kind);
    let status = if has_kind("unsupported_effect_event") {
        TraceStatus::Unsupported
    } else if failures.iter().any(|failure| {
        matches!(
            failure.kind.as_str(),
            "event_order_violation"
                | "observability_mismatch"
                | "malformed_domain_event"
                | "duplicate_request_id"
                | "multiple_file_paths"
                | "request_after_eof"
                | "request_after_partial_write"
                | "response_without_request"
                | "response_before_request"
                | "duplicate_response"
                | "unresolved_request"
                | "terminal_postcondition_violated"
                | "abnormal_termination"
                | "kill_prefix_terminal_postconditions"
                | "world_scheduler_mismatch"
        )
    }) {
        TraceStatus::Inconsistent
    } else if !failures.is_empty() {
        TraceStatus::Unchecked
    } else {
        TraceStatus::Checked
    };

    let observable_event_count = trace
        .events
        .iter()
        .filter(|event| event.visibility == Visibility::Observable)
        .count();
    TraceCheckReport {
        schema_version: REPORT_SCHEMA.to_owned(),
        profile_id: profile.profile_id.clone(),
        trace_id: trace.trace_id.clone(),
        status,
        runtime_observation_present: runtime_observation_present(trace),
        proof_relationship: PROOF_RELATIONSHIP.to_owned(),
        total_event_count: trace.events.len() as u64,
        observable_event_count: observable_event_count as u64,
        internal_event_count: (trace.events.len() - observable_event_count) as u64,
        failures,
        boundary: FINITE_OBSERVATION_BOUNDARY.to_owned(),
        world,
    }
}

pub fn check_trace_bytes(
    profile_bytes: &[u8],
    trace_bytes: &[u8],
) -> Result<TraceCheckReport, TraceInputError> {
    let profile = decode_profile(profile_bytes)?;
    let trace = decode_trace(trace_bytes)?;
    Ok(check_trace(&profile, &trace))
}

#[cfg(test)]
mod tests;
