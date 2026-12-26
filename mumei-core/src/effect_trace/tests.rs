use super::*;
use serde_json::{json, Value};

fn profile_json() -> Value {
    json!({
        "schema_version": PROFILE_SCHEMA,
        "profile_id": "line-read-minimal",
        "effect_domain": LINE_READ_DOMAIN,
        "operation": LINE_READ_OPERATION,
        "event_vocabulary": {
            "request": "file_line_read_request",
            "response": "file_line_read_response",
            "internal": "internal_state_transition"
        },
        "always_invariants": [
            "request_precedes_response",
            "response_requires_request",
            "at_most_one_response_per_request",
            "no_request_after_eof"
        ],
        "terminal_postconditions": [
            "normal_termination",
            "eof_observed",
            "no_unresolved_requests"
        ],
        "assumptions": {
            "os": ["paths are opaque labels; filesystem authorization and contents are not modeled"],
            "runtime": ["the producer preserves order within the single traced execution thread"],
            "loader": ["the consumer separately establishes which artifact the runtime loaded"]
        },
        "consumer_recheck": {
            "state": "available",
            "procedure": "mumei evidence check-effect-trace <trace> --profile <profile> --json",
            "reason": "the deterministic checker can recheck schema, ordering and profile rules"
        },
        "boundary": FINITE_OBSERVATION_BOUNDARY
    })
}

fn request(sequence: u64, request_id: &str) -> Value {
    json!({
        "sequence": sequence,
        "visibility": "observable",
        "kind": "file_line_read_request",
        "effect": "file_line_read",
        "request_id": request_id,
        "arguments": {"path": "input.txt"},
        "result": null
    })
}

fn response(sequence: u64, request_id: &str, result: Value) -> Value {
    json!({
        "sequence": sequence,
        "visibility": "observable",
        "kind": "file_line_read_response",
        "effect": "file_line_read",
        "request_id": request_id,
        "arguments": null,
        "result": result
    })
}

fn valid_trace_json() -> Value {
    json!({
        "schema_version": TRACE_SCHEMA,
        "trace_id": "trace-valid",
        "subject": {"kind": "fixture", "identity": "line-read-fixture"},
        "capture": {
            "observation_kind": "finite_runtime_observation",
            "runtime_observed": true,
            "capture_complete": true,
            "producer": "unit-test-fixture"
        },
        "events": [
            request(1, "r1"),
            {
                "sequence": 2,
                "visibility": "internal",
                "kind": "internal_state_transition",
                "effect": "internal",
                "request_id": null,
                "arguments": {"note": "buffer cache update"},
                "result": null
            },
            response(3, "r1", json!({"status": "ok", "line": "first"})),
            request(4, "r2"),
            response(5, "r2", json!({"status": "eof"}))
        ],
        "termination": {"kind": "normal", "detail": null},
        "boundary": FINITE_OBSERVATION_BOUNDARY
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("test JSON serializes")
}

fn check(profile: &Value, trace: &Value) -> TraceCheckReport {
    check_trace_bytes(&bytes(profile), &bytes(trace)).expect("valid representations")
}

fn failure_kinds(report: &TraceCheckReport) -> Vec<&str> {
    report
        .failures
        .iter()
        .map(|failure| failure.kind.as_str())
        .collect()
}

fn mutate_events(trace: &Value, mutate: impl FnOnce(&mut Vec<Value>)) -> Value {
    let mut trace = trace.clone();
    mutate(
        trace
            .pointer_mut("/events")
            .and_then(Value::as_array_mut)
            .expect("events array"),
    );
    trace
}

fn set_path(value: &Value, pointer: &str, replacement: Value) -> Value {
    let mut value = value.clone();
    *value.pointer_mut(pointer).expect("path exists") = replacement;
    value
}

#[test]
fn valid_line_read_trace_is_checked_as_finite_observation() {
    let report = check(&profile_json(), &valid_trace_json());
    assert_eq!(report.status, TraceStatus::Checked);
    assert!(report.failures.is_empty());
    assert_eq!(report.proof_relationship, PROOF_RELATIONSHIP);
    assert_eq!(report.observable_event_count, 4);
    assert_eq!(report.internal_event_count, 1);
    assert!(report.boundary.contains("not that all executions"));
}

#[test]
fn nullable_correlation_fields_are_required_even_when_null() {
    let mut trace = valid_trace_json();
    trace["events"][1]
        .as_object_mut()
        .unwrap()
        .remove("request_id");
    assert_eq!(
        decode_trace(&bytes(&trace)).expect_err("missing request_id field"),
        TraceInputError::InvalidShape
    );

    let mut profile = profile_json();
    profile["consumer_recheck"]
        .as_object_mut()
        .unwrap()
        .remove("procedure");
    assert_eq!(
        decode_profile(&bytes(&profile)).expect_err("missing procedure field"),
        TraceInputError::InvalidShape
    );
}

#[test]
fn duplicate_profile_rules_fail_closed() {
    for pointer in ["/always_invariants", "/terminal_postconditions"] {
        let mut profile = profile_json();
        let rules = profile
            .pointer_mut(pointer)
            .unwrap()
            .as_array_mut()
            .unwrap();
        let duplicated = rules[0].clone();
        rules.push(duplicated);
        assert_eq!(
            decode_profile(&bytes(&profile)).expect_err("duplicate profile rule"),
            TraceInputError::InvalidValue
        );
    }
}

#[test]
fn inconsistent_consumer_recheck_and_empty_assumptions_fail_closed() {
    let available_without_procedure =
        set_path(&profile_json(), "/consumer_recheck/procedure", Value::Null);
    assert_eq!(
        decode_profile(&bytes(&available_without_procedure))
            .expect_err("available recheck needs a procedure"),
        TraceInputError::InvalidValue
    );

    let unavailable_with_procedure = set_path(
        &set_path(
            &profile_json(),
            "/consumer_recheck/state",
            json!("unavailable"),
        ),
        "/consumer_recheck/procedure",
        json!("consumer can magically recheck"),
    );
    assert_eq!(
        decode_profile(&bytes(&unavailable_with_procedure))
            .expect_err("unavailable recheck cannot name a procedure"),
        TraceInputError::InvalidValue
    );

    for pointer in [
        "/assumptions/os",
        "/assumptions/runtime",
        "/assumptions/loader",
    ] {
        let profile = set_path(&profile_json(), pointer, json!([]));
        assert_eq!(
            decode_profile(&bytes(&profile)).expect_err("empty assumptions fail closed"),
            TraceInputError::InvalidValue
        );
    }
}

#[test]
fn empty_trace_satisfaction_is_profile_relative_not_operation_evidence() {
    let mut profile = profile_json();
    profile["terminal_postconditions"] = json!([]);
    let mut trace = valid_trace_json();
    trace["events"] = json!([]);
    let report = check(&profile, &trace);
    assert_eq!(report.status, TraceStatus::Checked);
    assert!(report.failures.is_empty());

    profile["terminal_postconditions"] = json!(["eof_observed"]);
    let report = check(&profile, &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"terminal_postcondition_violated"));
}

#[test]
fn input_size_limit_fails_closed_before_parsing() {
    let oversized = vec![b' '; super::MAX_INPUT_BYTES + 1];
    assert_eq!(
        decode_trace(&oversized).expect_err("oversized input fails closed"),
        super::TraceInputError::InputTooLarge
    );
}

#[test]
fn rejects_duplicate_json_keys_before_checking() {
    let mut duplicate = bytes(&valid_trace_json());
    duplicate.pop();
    duplicate.extend_from_slice(br#", "schema_version":"mumei.effect-trace/v1"}"#);
    assert_eq!(
        decode_trace(&duplicate).expect_err("duplicate keys fail closed"),
        TraceInputError::InvalidShape
    );
}

#[test]
fn world_report_rejects_inconsistent_failure_classes_and_unknown_premises() {
    let profile = include_bytes!("../../../tests/fixtures/effect_trace/world_kill_profile.json");
    let trace = include_bytes!("../../../tests/fixtures/effect_trace/world_kill_trace.json");
    let report = check_trace_bytes(profile, trace).unwrap();
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(
        serde_json::from_value::<TraceCheckReport>(json.clone()).unwrap(),
        report
    );
    for classification in ["model_unsupported", "unmappable"] {
        let mut malformed = json.clone();
        malformed["world"]["uncovered_responses"][0]["classification"] = json!(classification);
        assert!(serde_json::from_value::<TraceCheckReport>(malformed).is_err());
    }
    for premises in [json!([]), json!(["io.fixed-input-stream"])] {
        let mut malformed = json.clone();
        malformed["world"]["environment_premise_ids"] = premises;
        assert!(serde_json::from_value::<TraceCheckReport>(malformed).is_err());
    }
}

#[test]
fn world_report_object_fields_reject_positional_arrays() {
    let profile = include_bytes!("../../../tests/fixtures/effect_trace/world_kill_profile.json");
    let trace = include_bytes!("../../../tests/fixtures/effect_trace/world_kill_trace.json");
    let report = serde_json::to_value(check_trace_bytes(profile, trace).unwrap()).unwrap();
    let world = &report["world"];
    for (pointer, positional) in [
        (
            "/world/parameters",
            json!(["external_kill", "available", "success_only"]),
        ),
        ("/world/observed_effects/0", json!([1, "request"])),
        (
            "/world/uncovered_responses/0",
            json!([4, "aborted", "incomplete_execution"]),
        ),
        (
            "/world",
            json!([
                world["parameters"],
                world["environment_premise_ids"],
                world["projection_available"],
                world["observed_effects"],
                world["uncovered_responses"],
                world["terminal_postconditions_evaluated"],
            ]),
        ),
    ] {
        let mut malformed = report.clone();
        *malformed.pointer_mut(pointer).unwrap() = positional;
        assert!(
            serde_json::from_value::<TraceCheckReport>(malformed).is_err(),
            "{pointer}"
        );
    }
}

#[test]
fn unsupported_observable_effect_is_fail_closed() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[0]["effect"] = json!("network_send");
        events[0]["kind"] = json!("network_send_request");
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unsupported);
    assert!(failure_kinds(&report).contains(&"unsupported_effect_event"));
    assert!(report
        .failures
        .iter()
        .all(|failure| !failure.detail.contains("network_send")));
}

#[test]
fn unsupported_effect_cannot_be_hidden_as_internal() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[1]["effect"] = json!("network_send");
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unsupported);
    assert!(failure_kinds(&report).contains(&"unsupported_effect_event"));
}

#[test]
fn internal_event_outside_declared_vocabulary_is_fail_closed() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[1]["kind"] = json!("implementation_detail");
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unsupported);
    assert!(failure_kinds(&report).contains(&"unsupported_effect_event"));
}

#[test]
fn unsupported_takes_precedence_over_inconsistent_and_unchecked() {
    let mut trace = mutate_events(&valid_trace_json(), |events| {
        events[0]["effect"] = json!("network_send");
        events[0]["kind"] = json!("network_send_request");
        events.retain(|event| {
            event["request_id"] != "r2" || event["kind"] == "file_line_read_request"
        });
    });
    trace["capture"]["runtime_observed"] = json!(false);
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unsupported);
    assert!(failure_kinds(&report).contains(&"unsupported_effect_event"));
    assert!(failure_kinds(&report).contains(&"unresolved_request"));
    assert!(failure_kinds(&report).contains(&"runtime_observation_absent"));
}

#[test]
fn inconsistency_takes_precedence_over_absent_runtime_observation() {
    let mut trace = mutate_events(&valid_trace_json(), |events| {
        events.retain(|event| {
            event["request_id"] != "r2" || event["kind"] == "file_line_read_request"
        });
    });
    trace["capture"]["runtime_observed"] = json!(false);
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"unresolved_request"));
    assert!(failure_kinds(&report).contains(&"runtime_observation_absent"));
}

#[test]
fn multiple_file_paths_leave_the_single_file_profile() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[3]["arguments"]["path"] = json!("/tmp/other.txt");
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"multiple_file_paths"));
}

#[test]
fn unresolved_request_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.retain(|event| {
            event["request_id"] != "r2" || event["kind"] == "file_line_read_request"
        });
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"unresolved_request"));
}

#[test]
fn response_before_request_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.swap(0, 2);
        events[0]["sequence"] = json!(1);
        events[2]["sequence"] = json!(3);
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"response_before_request"));
}

#[test]
fn response_without_request_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.insert(0, response(0, "orphan", json!({"status": "eof"})));
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"response_without_request"));
}

#[test]
fn duplicate_response_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.insert(
            3,
            response(3, "r1", json!({"status": "ok", "line": "again"})),
        );
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"duplicate_response"));
}

#[test]
fn duplicate_request_id_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[3]["request_id"] = json!("r1");
        events[4]["request_id"] = json!("r1");
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"duplicate_request_id"));
}

#[test]
fn out_of_order_sequence_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[2]["sequence"] = json!(1);
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"event_order_violation"));
}

#[test]
fn request_after_eof_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.push(request(6, "r3"));
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"request_after_eof"));
}

#[test]
fn abnormal_termination_is_inconsistent() {
    let trace = set_path(&valid_trace_json(), "/termination/kind", json!("abnormal"));
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"abnormal_termination"));
}

#[test]
fn external_intervention_is_unchecked_not_checked() {
    let trace = set_path(
        &valid_trace_json(),
        "/termination/kind",
        json!("external_intervention"),
    );
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    assert!(failure_kinds(&report).contains(&"external_intervention"));
}

#[test]
fn external_intervention_preserves_positive_ordering_contradictions() {
    let mut trace = mutate_events(&valid_trace_json(), |events| {
        events.swap(0, 2);
        events[0]["sequence"] = json!(1);
        events[2]["sequence"] = json!(3);
    });
    trace["termination"]["kind"] = json!("external_intervention");
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"response_before_request"));
    assert!(failure_kinds(&report).contains(&"external_intervention"));
}

#[test]
fn missing_runtime_observation_never_promotes_to_checked() {
    let trace = set_path(
        &valid_trace_json(),
        "/capture/runtime_observed",
        json!(false),
    );
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    assert!(!report.runtime_observation_present);
    assert!(failure_kinds(&report).contains(&"runtime_observation_absent"));
}

#[test]
fn static_inference_and_agent_claims_are_not_runtime_observation() {
    for observation_kind in ["static_inference", "agent_generated_claim"] {
        let trace = set_path(
            &valid_trace_json(),
            "/capture/observation_kind",
            json!(observation_kind),
        );
        let report = check(&profile_json(), &trace);
        assert_eq!(report.status, TraceStatus::Unchecked);
        assert!(failure_kinds(&report).contains(&"runtime_observation_absent"));
    }
}

#[test]
fn incomplete_capture_is_unchecked() {
    let trace = set_path(
        &valid_trace_json(),
        "/capture/capture_complete",
        json!(false),
    );
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    assert!(failure_kinds(&report).contains(&"capture_incomplete"));
}

#[test]
fn multiple_unresolved_requests_are_reported_in_deterministic_order() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.retain(|event| event["kind"] != "file_line_read_response");
    });
    let report = check(&profile_json(), &trace);
    let unresolved_details: Vec<&str> = report
        .failures
        .iter()
        .filter(|failure| failure.kind == "unresolved_request")
        .map(|failure| failure.detail.as_str())
        .collect();
    assert_eq!(
        unresolved_details,
        [
            "request at sequence 1 has no response",
            "request at sequence 4 has no response"
        ]
    );
}

#[test]
fn incomplete_capture_does_not_turn_missing_terminal_evidence_into_inconsistency() {
    let mut trace = valid_trace_json();
    trace["events"] = json!([]);
    trace["capture"]["capture_complete"] = json!(false);
    trace["termination"]["kind"] = json!("incomplete_capture");
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    assert!(failure_kinds(&report).contains(&"capture_incomplete"));
    assert!(!failure_kinds(&report).contains(&"terminal_postcondition_violated"));
}

#[test]
fn incomplete_capture_does_not_turn_missing_prior_request_into_inconsistency() {
    let mut trace = mutate_events(&valid_trace_json(), |events| {
        events.retain(|event| event["kind"] != "file_line_read_request");
    });
    trace["capture"]["capture_complete"] = json!(false);
    trace["termination"]["kind"] = json!("incomplete_capture");
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    assert!(!failure_kinds(&report).contains(&"response_without_request"));
}

#[test]
fn external_intervention_does_not_create_unresolved_request_inconsistency() {
    let mut trace = mutate_events(&valid_trace_json(), |events| {
        events.retain(|event| {
            event["request_id"] != "r2" || event["kind"] == "file_line_read_request"
        });
    });
    trace["termination"]["kind"] = json!("external_intervention");
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    assert!(failure_kinds(&report).contains(&"external_intervention"));
    assert!(!failure_kinds(&report).contains(&"unresolved_request"));
}

#[test]
fn absent_eof_terminal_postcondition_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[4]["result"] = json!({"status": "ok", "line": "last"});
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"terminal_postcondition_violated"));
}

#[test]
fn observable_internal_transition_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[1]["visibility"] = json!("observable");
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"observability_mismatch"));
}

#[test]
fn malformed_domain_request_arguments_are_inconsistent() {
    for mutate in [0usize, 1] {
        let trace = mutate_events(&valid_trace_json(), |events| {
            if mutate == 0 {
                events[0]["arguments"]["path"] = json!("");
            } else {
                events[0]["arguments"]["extra"] = json!(true);
            }
        });
        let report = check(&profile_json(), &trace);
        assert_eq!(report.status, TraceStatus::Inconsistent);
        assert!(failure_kinds(&report).contains(&"malformed_domain_event"));
    }
}

#[test]
fn malformed_domain_result_is_inconsistent() {
    let trace = mutate_events(&valid_trace_json(), |events| {
        events[2]["result"] = json!({"status": "ok"});
    });
    let report = check(&profile_json(), &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"malformed_domain_event"));
}

#[test]
fn profile_version_mismatch_fails_closed() {
    let mut profile = profile_json();
    profile["schema_version"] = json!("mumei.effect-trace-profile/v2");
    assert_eq!(
        decode_profile(&bytes(&profile)).expect_err("wrong profile version"),
        TraceInputError::InvalidValue
    );
}

#[test]
fn boundary_text_is_pinned_in_profile_and_trace() {
    let mut profile = profile_json();
    profile["boundary"] = json!("all executions are deductively proved");
    assert_eq!(
        decode_profile(&bytes(&profile)).expect_err("misleading profile boundary"),
        TraceInputError::InvalidValue
    );

    let mut trace = valid_trace_json();
    trace["boundary"] = json!("all executions are deductively proved");
    assert_eq!(
        decode_trace(&bytes(&trace)).expect_err("misleading trace boundary"),
        TraceInputError::InvalidValue
    );
}

#[test]
fn unsupported_profile_domain_fails_closed_before_evaluation() {
    let mut profile = profile_json();
    profile["effect_domain"] = json!("network_send.v1");
    assert_eq!(
        decode_profile(&bytes(&profile)).expect_err("unsupported domain"),
        TraceInputError::InvalidValue
    );
}

#[test]
fn trace_version_mismatch_fails_closed() {
    let mut trace = valid_trace_json();
    trace["schema_version"] = json!("mumei.effect-trace/v2");
    assert_eq!(
        decode_trace(&bytes(&trace)).expect_err("wrong trace version"),
        TraceInputError::InvalidValue
    );
}

#[test]
fn profile_without_rule_does_not_invent_that_rule() {
    let mut profile = profile_json();
    profile["always_invariants"] = json!([
        "request_precedes_response",
        "response_requires_request",
        "at_most_one_response_per_request"
    ]);
    let trace = mutate_events(&valid_trace_json(), |events| {
        events.push(request(6, "r3"));
    });
    let report = check(&profile, &trace);
    assert!(!failure_kinds(&report).contains(&"request_after_eof"));
}

fn write_profile() -> Value {
    serde_json::from_str(include_str!(
        "../../../tests/fixtures/effect_trace/world_write_ideal_profile.json"
    ))
    .unwrap()
}

fn write_trace() -> Value {
    serde_json::from_str(include_str!(
        "../../../tests/fixtures/effect_trace/world_write_valid_trace.json"
    ))
    .unwrap()
}

#[test]
fn write_world_response_coverage_matrix() {
    use crate::transformation_edge::FailureClassification::ModelUnsupported;
    use ObservedEffectKind::{ErrorResponse, PartialCommit, ResourceExhausted, StateCommit};
    for (result, observed_kind, uncovered_kind) in [
        (
            json!({"status": "committed", "bytes_written": u64::MAX}),
            StateCommit,
            None,
        ),
        (
            json!({"status": "partial", "bytes_written": 0, "error": "short write"}),
            PartialCommit,
            Some(UncoveredResponseKind::PartialWrite),
        ),
        (
            json!({"status": "error", "error": "write rejected"}),
            ErrorResponse,
            Some(UncoveredResponseKind::ErrorResponse),
        ),
        (
            json!({"status": "resource_exhausted", "resource": "storage", "error": "quota"}),
            ResourceExhausted,
            Some(UncoveredResponseKind::ResourceExhausted),
        ),
    ] {
        for service in [
            "success_only",
            "success_or_error",
            "success_error_or_partial",
        ] {
            for resource in ["available", "exhaustible", "unspecified"] {
                let mut profile = write_profile();
                profile["terminal_postconditions"] = json!([]);
                profile["world"]["service_response"] = json!(service);
                profile["world"]["resources"] = json!(resource);
                let trace = set_path(&write_trace(), "/events/3/result", result.clone());
                let report = check(&profile, &trace);
                let world = report.world.as_ref().unwrap();
                let uncovered = match observed_kind {
                    ErrorResponse => service == "success_only",
                    PartialCommit => service != "success_error_or_partial",
                    ResourceExhausted => resource == "available",
                    _ => false,
                };
                let mut failures = Vec::new();
                if resource == "unspecified" {
                    failures.push("world_resources_unspecified");
                }
                if uncovered {
                    failures.push("world_uncovered_responses");
                }
                assert_eq!(
                    failure_kinds(&report),
                    failures,
                    "{result} / {service} / {resource}"
                );
                assert_eq!(
                    report.status,
                    if failures.is_empty() {
                        TraceStatus::Checked
                    } else {
                        TraceStatus::Unchecked
                    }
                );
                assert!(world.projection_available);
                assert_eq!(world.observed_effects.last().unwrap().kind, observed_kind);
                assert_eq!(world.uncovered_responses.len(), usize::from(uncovered));
                if let Some(response) = world.uncovered_responses.first() {
                    assert_eq!(response.request_sequence, 3);
                    assert_eq!(response.kind, uncovered_kind.unwrap());
                    assert_eq!(response.kind.classification(), ModelUnsupported);
                    let mut malformed = serde_json::to_value(&report).unwrap();
                    malformed["world"]["uncovered_responses"][0]["classification"] =
                        json!("incomplete_execution");
                    assert!(serde_json::from_value::<TraceCheckReport>(malformed).is_err());
                }
                let mut premises = vec![
                    WorldPremiseId::TraceCaptureFidelity,
                    WorldPremiseId::WriteCommitObservability,
                ];
                if resource == "exhaustible" {
                    premises.push(WorldPremiseId::ResourceExhaustionReporting);
                }
                assert_eq!(world.environment_premise_ids, premises);
                assert_eq!(
                    serde_json::from_value::<TraceCheckReport>(
                        serde_json::to_value(&report).unwrap()
                    )
                    .unwrap(),
                    report
                );
            }
        }
    }
}

#[test]
fn write_pending_acknowledgement_is_incomplete_not_an_observed_outcome() {
    let mut profile = write_profile();
    let trace = mutate_events(&write_trace(), |events| {
        events.pop();
    });
    let report = check(&profile, &trace);
    assert_eq!(failure_kinds(&report), ["world_uncovered_responses"]);
    let world = report.world.unwrap();
    assert!(!world.terminal_postconditions_evaluated);
    assert_eq!(
        world.uncovered_responses[0].kind,
        UncoveredResponseKind::NoResponse
    );
    assert_eq!(
        world.observed_effects.last().unwrap().kind,
        ObservedEffectKind::Request
    );
    assert_eq!(
        world.observed_effects[1].kind,
        ObservedEffectKind::StateCommit
    );

    profile["world"]["scheduler"] = json!("external_kill");
    let trace = set_path(&trace, "/termination/kind", json!("external_intervention"));
    let report = check(&profile, &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"kill_prefix_terminal_postconditions"));
    profile["terminal_postconditions"] = json!([]);
    let report = check(&profile, &trace);
    assert_eq!(report.status, TraceStatus::Unchecked);
    let world = report.world.unwrap();
    assert_eq!(
        world.uncovered_responses[0].kind,
        UncoveredResponseKind::Aborted
    );
    assert_eq!(world.uncovered_responses[0].request_sequence, 3);
    assert_eq!(
        world.observed_effects.last().unwrap().kind,
        ObservedEffectKind::Request
    );
}

#[test]
fn all_writes_committed_checks_completion_not_world_coverage() {
    let mut profile = write_profile();
    profile["world"]["service_response"] = json!("success_error_or_partial");
    profile["world"]["resources"] = json!("exhaustible");
    let report = check(&profile, &write_trace());
    assert_eq!(report.status, TraceStatus::Checked);
    assert!(report.world.unwrap().terminal_postconditions_evaluated);
    for result in [
        json!({"status": "partial", "bytes_written": 0, "error": "short write"}),
        json!({"status": "error", "error": "write rejected"}),
        json!({"status": "resource_exhausted", "resource": "storage", "error": "quota"}),
    ] {
        let trace = set_path(&write_trace(), "/events/3/result", result);
        let report = check(&profile, &trace);
        assert_eq!(report.status, TraceStatus::Inconsistent);
        assert_eq!(failure_kinds(&report), ["terminal_postcondition_violated"]);
        let world = report.world.unwrap();
        assert!(world.terminal_postconditions_evaluated);
        assert!(world.uncovered_responses.is_empty());
    }

    profile.as_object_mut().unwrap().remove("world");
    let pending = mutate_events(&write_trace(), |events| {
        events.pop();
    });
    let report = check(&profile, &pending);
    assert_eq!(failure_kinds(&report), ["terminal_postcondition_violated"]);
    let incomplete = set_path(&pending, "/capture/capture_complete", json!(false));
    assert_eq!(
        failure_kinds(&check(&profile, &incomplete)),
        ["capture_incomplete"]
    );
    let empty = mutate_events(&write_trace(), Vec::clear);
    assert_eq!(check(&profile, &empty).status, TraceStatus::Checked);
}

#[test]
fn no_request_after_partial_write_is_an_optional_always_invariant() {
    let mut profile = write_profile();
    profile["terminal_postconditions"] = json!([]);
    profile["world"]["service_response"] = json!("success_error_or_partial");
    let trace = set_path(
        &write_trace(),
        "/events/1/result",
        json!({"status": "partial", "bytes_written": 1, "error": "short write"}),
    );
    let report = check(&profile, &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert_eq!(failure_kinds(&report), ["request_after_partial_write"]);
    assert!(!report.world.unwrap().projection_available);
    let incomplete = set_path(&trace, "/capture/capture_complete", json!(false));
    assert_eq!(
        check(&profile, &incomplete).status,
        TraceStatus::Inconsistent
    );
    profile["always_invariants"] = json!([]);
    assert_eq!(check(&profile, &trace).status, TraceStatus::Checked);
}

#[test]
fn profile_domain_operation_vocabulary_and_rules_are_coupled() {
    for (profile, mixed) in [
        (write_profile(), profile_json()),
        (profile_json(), write_profile()),
    ] {
        for pointer in [
            "/effect_domain",
            "/operation",
            "/event_vocabulary/request",
            "/event_vocabulary/response",
            "/always_invariants",
            "/terminal_postconditions",
        ] {
            let malformed = set_path(&profile, pointer, mixed.pointer(pointer).unwrap().clone());
            assert_eq!(
                decode_profile(&bytes(&malformed)),
                Err(TraceInputError::InvalidValue),
                "{pointer}"
            );
        }
    }
    for (profile, trace) in [
        (write_profile(), valid_trace_json()),
        (profile_json(), write_trace()),
    ] {
        assert_eq!(check(&profile, &trace).status, TraceStatus::Unsupported);
    }
}

#[test]
fn malformed_line_write_payloads_fail_closed() {
    for (pointer, values) in [
        (
            "/events/0/arguments",
            vec![
                json!(null),
                json!({"path": "output.txt"}),
                json!({"path": "", "line": "text"}),
                json!({"path": " output.txt", "line": "text"}),
                json!({"path": "output.txt", "line": 1}),
                json!({"path": "output.txt", "line": "", "extra": true}),
            ],
        ),
        ("/events/0/result", vec![json!({})]),
        ("/events/1/arguments", vec![json!({})]),
        (
            "/events/1/result",
            vec![
                json!(null),
                json!({"status": "ok", "line": "text"}),
                json!({"status": "eof"}),
                json!({"status": "committed"}),
                json!({"status": "committed", "bytes_written": -1}),
                json!({"status": "committed", "bytes_written": 1.5}),
                json!({"status": "committed", "bytes_written": "1"}),
                serde_json::from_str(
                    r#"{"status":"committed","bytes_written":18446744073709551616}"#,
                )
                .unwrap(),
                json!({"status": "committed", "bytes_written": 3, "error": "unexpected"}),
                json!({"status": "partial", "bytes_written": 1}),
                json!({"status": "partial", "bytes_written": 1, "error": " "}),
                json!({"status": "error", "error": ""}),
                json!({"status": "error", "error": "fail", "bytes_written": 0}),
                json!({"status": "resource_exhausted", "error": "quota"}),
                json!({"status": "resource_exhausted", "error": "quota", "resource": "storage "}),
            ],
        ),
    ] {
        for value in values {
            let trace = set_path(&write_trace(), pointer, value.clone());
            let report = check(&write_profile(), &trace);
            assert_eq!(
                report.status,
                TraceStatus::Inconsistent,
                "{pointer}: {value}"
            );
            assert!(
                failure_kinds(&report).contains(&"malformed_domain_event"),
                "{pointer}: {value}"
            );
            assert!(!report.world.unwrap().projection_available);
        }
    }
    let empty_line = set_path(&write_trace(), "/events/0/arguments/line", json!(""));
    let trace = set_path(&empty_line, "/events/1/result/bytes_written", json!(0));
    assert_eq!(check(&write_profile(), &trace).status, TraceStatus::Checked);
    let other_path = set_path(&trace, "/events/2/arguments/path", json!("other.txt"));
    assert_eq!(
        failure_kinds(&check(&write_profile(), &other_path)),
        ["multiple_file_paths"]
    );
}

#[test]
fn exhaustible_read_world_has_no_write_commit_premise() {
    let mut profile = profile_json();
    profile["world"] = json!({
        "scheduler": "uninterrupted",
        "resources": "exhaustible",
        "service_response": "success_error_or_partial",
    });
    let report = check(&profile, &valid_trace_json());
    assert_eq!(report.status, TraceStatus::Checked);
    let world = report.world.unwrap();
    assert_eq!(world.observed_effects[1].kind, ObservedEffectKind::Commit);
    assert_eq!(
        world.environment_premise_ids,
        [
            WorldPremiseId::TraceCaptureFidelity,
            WorldPremiseId::ResourceExhaustionReporting,
        ]
    );
}

#[test]
fn all_writes_committed_rejects_acknowledgement_before_request_without_a_world() {
    let mut profile = write_profile();
    profile.as_object_mut().unwrap().remove("world");
    profile["always_invariants"] = json!([]);
    let trace = mutate_events(&write_trace(), |events| {
        events.swap(0, 1);
        events[0]["sequence"] = json!(1);
        events[1]["sequence"] = json!(2);
    });
    let report = check(&profile, &trace);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert_eq!(failure_kinds(&report), ["terminal_postcondition_violated"]);
}

#[test]
fn partial_write_invariant_does_not_hide_duplicate_or_out_of_order_requests() {
    let mut profile = write_profile();
    profile["terminal_postconditions"] = json!([]);
    profile["world"]["service_response"] = json!("success_error_or_partial");
    let trace = set_path(
        &write_trace(),
        "/events/1/result",
        json!({"status": "partial", "bytes_written": 1, "error": "short write"}),
    );
    let duplicate = set_path(&trace, "/events/2/request_id", json!("w1"));
    let duplicate = mutate_events(&duplicate, |events| {
        events.pop();
    });
    let report = check(&profile, &duplicate);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"duplicate_request_id"));
    assert!(failure_kinds(&report).contains(&"request_after_partial_write"));

    let out_of_order = set_path(&trace, "/events/2/sequence", json!(2));
    let report = check(&profile, &out_of_order);
    assert_eq!(report.status, TraceStatus::Inconsistent);
    assert!(failure_kinds(&report).contains(&"event_order_violation"));
    assert!(!report.world.unwrap().projection_available);
}

#[test]
fn write_profiles_reject_positional_objects_and_untrimmed_metadata() {
    let profile = write_profile();
    for keys in [
        &["event_vocabulary", "request", "response", "internal"][..],
        &["assumptions", "os", "runtime", "loader"][..],
        &["consumer_recheck", "state", "procedure", "reason"][..],
    ] {
        let (field, members) = keys.split_first().unwrap();
        let values: Vec<_> = members
            .iter()
            .map(|member| &profile[*field][*member])
            .collect();
        let mut positional = profile.clone();
        positional[*field] = json!(values);
        assert_eq!(
            decode_profile(&bytes(&positional)),
            Err(TraceInputError::InvalidShape),
            "{field}"
        );
    }
    let positional = json!([
        profile["schema_version"],
        profile["profile_id"],
        profile["effect_domain"],
        profile["operation"],
        profile["event_vocabulary"],
        profile["always_invariants"],
        profile["terminal_postconditions"],
        profile["assumptions"],
        profile["consumer_recheck"],
        profile["boundary"],
        profile["world"]
    ]);
    assert_eq!(
        decode_profile(&bytes(&positional)),
        Err(TraceInputError::InvalidShape)
    );
    for pointer in [
        "/profile_id",
        "/consumer_recheck/procedure",
        "/consumer_recheck/reason",
        "/assumptions/os/0",
        "/assumptions/runtime/0",
        "/assumptions/loader/0",
    ] {
        for invalid in ["", "\u{85}text", "text\n", "text\u{3000}"] {
            let malformed = set_path(&profile, pointer, json!(invalid));
            assert_eq!(
                decode_profile(&bytes(&malformed)),
                Err(TraceInputError::InvalidValue),
                "{pointer}"
            );
        }
    }
    let valid = set_path(&profile, "/profile_id", json!("\u{feff}text\ncontinued"));
    assert!(decode_profile(&bytes(&valid)).is_ok());
}

#[test]
fn report_envelope_and_premise_ids_match_the_closed_wire_shape() {
    let mut diagnostic = check(&write_profile(), &write_trace());
    diagnostic
        .failures
        .push(failure("sample_failure", "detail"));
    let report = serde_json::to_value(&diagnostic).unwrap();
    assert_eq!(
        serde_json::from_value::<TraceCheckReport>(report.clone()).unwrap(),
        diagnostic
    );
    for (pointer, invalid) in [
        ("/schema_version", json!("mumei.effect-trace-check/v2")),
        ("/proof_relationship", json!("deductive_proof")),
        ("/boundary", json!("not the boundary")),
        ("/profile_id", json!("")),
        ("/trace_id", json!("")),
        ("/failures/0/kind", json!("")),
        ("/failures/0", json!(["sample_failure", "detail"])),
        (
            "/world/environment_premise_ids",
            json!(["io.write-commit-observability"]),
        ),
        (
            "/world/environment_premise_ids",
            json!(["io.trace-capture-fidelity", "io.trace-capture-fidelity"]),
        ),
    ] {
        let invalid = set_path(&report, pointer, invalid);
        assert!(
            serde_json::from_value::<TraceCheckReport>(invalid).is_err(),
            "{pointer}"
        );
    }
    let positional = json!([
        report["schema_version"],
        report["profile_id"],
        report["trace_id"],
        report["status"],
        report["runtime_observation_present"],
        report["proof_relationship"],
        report["total_event_count"],
        report["observable_event_count"],
        report["internal_event_count"],
        report["failures"],
        report["boundary"],
        report["world"],
    ]);
    assert!(serde_json::from_value::<TraceCheckReport>(positional).is_err());
}

#[test]
fn uncovered_response_serializes_classification_from_its_current_kind() {
    let mut response: UncoveredResponse = serde_json::from_value(json!({
        "request_sequence": 1, "kind": "partial_write", "classification": "model_unsupported",
    }))
    .unwrap();
    response.kind = UncoveredResponseKind::Aborted;
    let wire = serde_json::to_value(&response).unwrap();
    assert_eq!(wire["classification"], "incomplete_execution");
    assert_eq!(
        serde_json::from_value::<UncoveredResponse>(wire).unwrap(),
        response
    );
}
