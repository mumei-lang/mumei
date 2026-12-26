use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const PROFILE: &str = include_str!("fixtures/effect_trace/line_read_profile.json");
const TRACE: &str = include_str!("fixtures/effect_trace/line_read_valid_trace.json");
const EXPECTED_REPORT: &str = include_str!("fixtures/effect_trace/line_read_check_report.json");
const IDEAL_PROFILE: &str = include_str!("fixtures/effect_trace/world_ideal_profile.json");
const ERROR_PROFILE: &str = include_str!("fixtures/effect_trace/world_error_profile.json");
const ERROR_TRACE: &str = include_str!("fixtures/effect_trace/world_error_trace.json");
const KILL_PROFILE: &str = include_str!("fixtures/effect_trace/world_kill_profile.json");
const KILL_TRACE: &str = include_str!("fixtures/effect_trace/world_kill_trace.json");
// Byte-identical to mumei-lean's tests/fixtures/effect_trace_world/corpus.json,
// which its independent Lean model replays (#2117).
const LEAN_CORPUS: &str = include_str!("fixtures/effect_trace/world_lean_corpus.json");

fn profile_value() -> Value {
    serde_json::from_str(PROFILE).unwrap()
}

fn trace_value() -> Value {
    serde_json::from_str(TRACE).unwrap()
}

fn write_fixture(dir: &tempfile::TempDir, name: &str, value: &Value) -> std::path::PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    path
}

fn run(trace: &Path, profile: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("evidence")
        .arg("check-effect-trace")
        .arg(trace)
        .arg("--profile")
        .arg(profile)
        .arg("--json")
        .output()
        .unwrap()
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("JSON diagnostic on stdout")
}

fn check(trace: Value) -> (Output, Value) {
    check_with_profile(trace, profile_value())
}

fn check_with_profile(trace: Value, profile: Value) -> (Output, Value) {
    let dir = tempfile::tempdir().unwrap();
    let trace_path = write_fixture(&dir, "trace.json", &trace);
    let profile_path = write_fixture(&dir, "profile.json", &profile);
    let output = run(&trace_path, &profile_path);
    let report = report(&output);
    (output, report)
}

fn parse_fixture(fixture: &str) -> Value {
    serde_json::from_str(fixture).unwrap()
}

fn overlay(base: &Value, overrides: &Value) -> Value {
    let mut value = base.clone();
    for (key, replacement) in overrides.as_object().unwrap() {
        value[key] = replacement.clone();
    }
    value
}

#[test]
fn lean_conformance_corpus_matches_the_checker() {
    let corpus = parse_fixture(LEAN_CORPUS);
    let cases = corpus["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let traces = &corpus["traces"][case["trace"].as_str().unwrap()];
        let (_, report) = check_with_profile(
            overlay(&corpus["base_trace"], traces),
            overlay(&corpus["base_profile"], &case["profile"]),
        );
        let failures: Vec<&Value> = report["failures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|failure| &failure["kind"])
            .collect();
        let actual = json!({
            "status": report["status"],
            "failures": failures,
            "runtime_observation_present": report["runtime_observation_present"],
            "total_event_count": report["total_event_count"],
            "observable_event_count": report["observable_event_count"],
            "internal_event_count": report["internal_event_count"],
            "world": report["world"],
        });
        assert_eq!(actual, case["expected"], "{name}");
    }
}

#[test]
fn line_read_worlds_distinguish_observations_from_uncovered_responses() {
    for (profile, trace, code, effect, uncovered, terminal) in [
        (IDEAL_PROFILE, TRACE, 0, "commit", json!([]), true),
        (
            ERROR_PROFILE,
            ERROR_TRACE,
            0,
            "error_response",
            json!([]),
            false,
        ),
        (
            KILL_PROFILE,
            KILL_TRACE,
            3,
            "request",
            json!([{"request_sequence": 4, "kind": "aborted", "classification": "incomplete_execution"}]),
            false,
        ),
    ] {
        let profile = parse_fixture(profile);
        let (output, report) = check_with_profile(parse_fixture(trace), profile.clone());
        assert_eq!(output.status.code(), Some(code));
        let world = &report["world"];
        assert_eq!(world["parameters"], profile["world"]);
        assert_eq!(world["projection_available"], true);
        let effects = world["observed_effects"].as_array().unwrap();
        assert_eq!(effects[0], json!({"sequence": 1, "kind": "request"}));
        assert_eq!(effects[1], json!({"sequence": 3, "kind": "commit"}));
        assert_eq!(effects.last().unwrap()["kind"], effect);
        assert_eq!(world["uncovered_responses"], uncovered);
        assert_eq!(world["terminal_postconditions_evaluated"], terminal);
        assert_eq!(
            world["environment_premise_ids"],
            json!(["io.trace-capture-fidelity"])
        );
    }
}

#[test]
fn line_write_fixture_worlds_project_state_changes_and_pending_acknowledgement() {
    for (profile, trace, code, effects, uncovered, terminal) in [
        (
            "world_write_ideal_profile.json",
            "world_write_valid_trace.json",
            0,
            &["request", "state_commit", "request", "state_commit"][..],
            json!([]),
            true,
        ),
        (
            "world_write_partial_profile.json",
            "world_write_partial_trace.json",
            0,
            &["request", "state_commit", "request", "partial_commit"][..],
            json!([]),
            false,
        ),
        (
            "world_write_exhaustion_profile.json",
            "world_write_exhaustion_trace.json",
            0,
            &["request", "state_commit", "request", "resource_exhausted"][..],
            json!([]),
            false,
        ),
        (
            "world_write_kill_profile.json",
            "world_write_kill_trace.json",
            3,
            &["request", "state_commit", "request"][..],
            json!([{"request_sequence": 3, "kind": "aborted", "classification": "incomplete_execution"}]),
            false,
        ),
    ] {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/effect_trace");
        let profile_path = fixtures.join(profile);
        let expected_profile = parse_fixture(&fs::read_to_string(&profile_path).unwrap());
        let output = run(&fixtures.join(trace), &profile_path);
        assert_eq!(output.status.code(), Some(code), "{profile}");
        let diagnostic = report(&output);
        if code == 0 {
            assert!(output.stderr.is_empty(), "{profile}");
            assert_eq!(diagnostic["status"], "checked", "{profile}");
        } else {
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("Effect trace unchecked"),
                "{profile}"
            );
            assert_eq!(diagnostic["status"], "unchecked", "{profile}");
        }
        let world = &diagnostic["world"];
        assert_eq!(world["parameters"], expected_profile["world"], "{profile}");
        assert_eq!(world["projection_available"], true, "{profile}");
        assert_eq!(
            world["terminal_postconditions_evaluated"], terminal,
            "{profile}"
        );
        let expected_effects: Vec<_> = effects
            .iter()
            .enumerate()
            .map(|(index, kind)| json!({"sequence": index + 1, "kind": kind}))
            .collect();
        assert_eq!(
            world["observed_effects"],
            json!(expected_effects),
            "{profile}"
        );
        assert_eq!(world["uncovered_responses"], uncovered, "{profile}");
        let mut premises = vec!["io.trace-capture-fidelity", "io.write-commit-observability"];
        if expected_profile["world"]["resources"] == "exhaustible" {
            premises.push("io.resource-exhaustion-reporting");
        }
        assert_eq!(
            world["environment_premise_ids"],
            json!(premises),
            "{profile}"
        );
    }
}

#[test]
fn write_partial_response_is_unchecked_when_not_modeled() {
    let trace = parse_fixture(include_str!(
        "fixtures/effect_trace/world_write_partial_trace.json"
    ));
    let profile = parse_fixture(include_str!(
        "fixtures/effect_trace/world_write_ideal_profile.json"
    ));
    let (output, report) = check_with_profile(trace, profile);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(report["status"], "unchecked");
    assert_eq!(
        report["world"]["uncovered_responses"],
        json!([
            {"request_sequence": 3, "kind": "partial_write", "classification": "model_unsupported"}
        ])
    );
    assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
}

#[test]
fn same_error_is_observable_but_uncovered_when_world_only_models_success() {
    let mut profile = parse_fixture(ERROR_PROFILE);
    profile["world"]["service_response"] = json!("success_only");
    let (output, report) = check_with_profile(parse_fixture(ERROR_TRACE), profile);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(
        report["world"]["observed_effects"][3],
        json!({"sequence": 5, "kind": "error_response"})
    );
    assert_eq!(
        report["world"]["uncovered_responses"],
        json!([
            {"request_sequence": 4, "kind": "error_response", "classification": "model_unsupported"}
        ])
    );
}

#[test]
fn covered_error_termination_checks_only_the_declared_postconditions() {
    for (postcondition, expected_status, evaluated, failure) in [
        ("no_unresolved_requests", 0, true, None),
        (
            "eof_observed",
            1,
            true,
            Some("terminal_postcondition_violated"),
        ),
        ("normal_termination", 1, false, Some("abnormal_termination")),
    ] {
        let mut profile = parse_fixture(ERROR_PROFILE);
        profile["terminal_postconditions"] = json!([postcondition]);
        let (output, report) = check_with_profile(parse_fixture(ERROR_TRACE), profile);
        assert_eq!(
            output.status.code(),
            Some(expected_status),
            "{postcondition}"
        );
        assert_eq!(
            report["world"]["terminal_postconditions_evaluated"],
            evaluated
        );
        assert_eq!(
            report["failures"]
                .as_array()
                .unwrap()
                .iter()
                .map(|failure| failure["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            failure.into_iter().collect::<Vec<_>>()
        );
    }
}

#[test]
fn no_response_at_a_complete_boundary_is_not_a_commit_or_an_abort() {
    let mut trace = trace_value();
    trace["events"].as_array_mut().unwrap().pop();
    let (output, report) = check_with_profile(trace, parse_fixture(IDEAL_PROFILE));
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(
        report["world"]["observed_effects"][2],
        json!({"sequence": 4, "kind": "request"})
    );
    assert_eq!(
        report["world"]["uncovered_responses"],
        json!([
            {"request_sequence": 4, "kind": "no_response", "classification": "incomplete_execution"}
        ])
    );
    assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
}

#[test]
fn terminal_postconditions_are_rejected_for_a_kill_prefix_under_either_scheduler() {
    for fixture in [IDEAL_PROFILE, KILL_PROFILE] {
        for postcondition in profile_value()["terminal_postconditions"]
            .as_array()
            .unwrap()
        {
            let mut profile = parse_fixture(fixture);
            profile["terminal_postconditions"] = json!([postcondition]);
            let (output, report) = check_with_profile(parse_fixture(KILL_TRACE), profile);
            assert_eq!(output.status.code(), Some(1));
            assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
            assert!(report["failures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|failure| failure["kind"] == "kill_prefix_terminal_postconditions"));
        }
    }
}

#[test]
fn a_kill_after_eof_still_cannot_carry_terminal_postconditions() {
    let mut trace = trace_value();
    let mut profile = parse_fixture(KILL_PROFILE);
    profile["terminal_postconditions"] = json!(["eof_observed"]);
    for termination in ["normal", "external_intervention"] {
        trace["termination"]["kind"] = json!(termination);
        let (output, report) = check_with_profile(trace.clone(), profile.clone());
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(report["world"]["observed_effects"][3]["kind"], "commit");
        assert_eq!(report["world"]["uncovered_responses"], json!([]));
        assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
        assert!(report["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|failure| failure["kind"] == "kill_prefix_terminal_postconditions"));
    }
}

#[test]
fn resource_availability_is_independent_of_observed_commits() {
    let mut profile = parse_fixture(IDEAL_PROFILE);
    profile["world"]["resources"] = json!("unspecified");
    let (output, report) = check_with_profile(trace_value(), profile);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(report["world"]["observed_effects"][1]["kind"], "commit");
    assert_eq!(report["world"]["uncovered_responses"], json!([]));
    assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
}

#[test]
fn scheduler_expectation_cannot_override_observed_termination() {
    let (output, report) = check_with_profile(trace_value(), parse_fixture(KILL_PROFILE));
    assert_eq!(output.status.code(), Some(1));
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| failure["kind"] == "world_scheduler_mismatch"));
    assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
}

#[test]
fn insufficient_or_invalid_capture_does_not_project_world_evidence() {
    for (capture_key, expected) in [("runtime_observed", 3), ("capture_complete", 3)] {
        let mut trace = parse_fixture(KILL_TRACE);
        trace["capture"][capture_key] = json!(false);
        let (output, report) = check_with_profile(trace, parse_fixture(KILL_PROFILE));
        assert_eq!(output.status.code(), Some(expected));
        assert_eq!(report["world"]["projection_available"], false);
        assert_eq!(report["world"]["observed_effects"], json!([]));
        assert_eq!(report["world"]["uncovered_responses"], json!([]));
    }
    let mut profile = parse_fixture(IDEAL_PROFILE);
    profile["always_invariants"] = json!([]);
    let mut trace = trace_value();
    trace["events"][2]["request_id"] = json!("unmatched");
    let (output, report) = check_with_profile(trace, profile);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["world"]["projection_available"], false);
    assert_eq!(report["world"]["observed_effects"], json!([]));
    assert_eq!(report["world"]["terminal_postconditions_evaluated"], false);
}

#[test]
fn invalid_world_parameters_are_rejected_before_diagnostics() {
    for world in [
        json!(null),
        json!(["uninterrupted", "available", "success_only"]),
        json!({"scheduler": "uninterrupted", "service_response": "success_only"}),
        json!({"scheduler": "unknown", "resources": "available", "service_response": "success_only"}),
        json!({"scheduler": "uninterrupted", "resources": "available", "service_response": "success_only", "proof_verdict": "verified"}),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = parse_fixture(IDEAL_PROFILE);
        profile["world"] = world;
        let trace_path = write_fixture(&dir, "trace.json", &trace_value());
        let profile_path = write_fixture(&dir, "profile.json", &profile);
        let output = run(&trace_path, &profile_path);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn duplicate_world_axis_is_rejected_before_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let trace_path = write_fixture(&dir, "trace.json", &trace_value());
    let profile_path = dir.path().join("profile.json");
    let duplicate = IDEAL_PROFILE.replace(
        r#""scheduler": "uninterrupted""#,
        r#""scheduler": "uninterrupted", "scheduler": "external_kill""#,
    );
    assert_ne!(duplicate, IDEAL_PROFILE);
    fs::write(&profile_path, duplicate).unwrap();
    let output = run(&trace_path, &profile_path);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn world_projection_preserves_the_maximum_sequence_number() {
    let mut trace = parse_fixture(KILL_TRACE);
    trace["events"][3]["sequence"] = json!(u64::MAX);
    let (output, report) = check_with_profile(trace, parse_fixture(KILL_PROFILE));
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(report["world"]["observed_effects"][2]["sequence"], u64::MAX);
    assert_eq!(
        report["world"]["uncovered_responses"][0]["request_sequence"],
        u64::MAX
    );
}

#[test]
fn valid_fixture_is_checked_but_not_deductive_proof() {
    let (output, report) = check(trace_value());
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["schema_version"], "mumei.effect-trace-check/v1");
    assert_eq!(report["status"], "checked");
    assert_eq!(
        report["proof_relationship"],
        "finite_runtime_observation_not_deductive_proof"
    );
    assert!(report["boundary"]
        .as_str()
        .unwrap()
        .contains("not that all executions"));
}

#[test]
fn valid_fixture_report_matches_the_committed_schema_fixture() {
    let (output, report) = check(trace_value());
    assert!(output.status.success());
    let expected: Value = serde_json::from_str(EXPECTED_REPORT).unwrap();
    assert_eq!(report, expected);
}

#[test]
fn no_runtime_observation_does_not_promote_to_checked() {
    let mut trace = trace_value();
    trace["capture"]["runtime_observed"] = json!(false);
    let (output, report) = check(trace);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(report["status"], "unchecked");
    assert_eq!(report["runtime_observation_present"], false);
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| { failure["kind"] == "runtime_observation_absent" }));
}

#[test]
fn unresolved_request_is_inconsistent() {
    let mut trace = trace_value();
    trace["events"]
        .as_array_mut()
        .unwrap()
        .retain(|event| event["request_id"] != "r2" || event["kind"] == "file_line_read_request");
    let (output, report) = check(trace);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["status"], "inconsistent");
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| { failure["kind"] == "unresolved_request" }));
}

#[test]
fn response_before_request_is_an_ordering_violation() {
    let mut trace = trace_value();
    let events = trace["events"].as_array_mut().unwrap();
    events.swap(0, 2);
    events[0]["sequence"] = json!(1);
    events[2]["sequence"] = json!(3);
    let (output, report) = check(trace);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["status"], "inconsistent");
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| { failure["kind"] == "response_before_request" }));
}

#[test]
fn abnormal_termination_is_inconsistent() {
    let mut trace = trace_value();
    trace["termination"]["kind"] = json!("abnormal");
    let (output, report) = check(trace);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["status"], "inconsistent");
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| { failure["kind"] == "abnormal_termination" }));
}

#[test]
fn external_intervention_is_unchecked() {
    let mut trace = trace_value();
    trace["termination"]["kind"] = json!("external_intervention");
    let (output, report) = check(trace);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(report["status"], "unchecked");
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| { failure["kind"] == "external_intervention" }));
}

#[test]
fn unsupported_effect_fails_closed() {
    let mut trace = trace_value();
    trace["events"][0]["kind"] = json!("network_send_request");
    trace["events"][0]["effect"] = json!("network_send");
    let (output, report) = check(trace);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(report["status"], "unsupported");
    assert!(report["failures"]
        .as_array()
        .unwrap()
        .iter()
        .any(|failure| { failure["kind"] == "unsupported_effect_event" }));
}

#[test]
fn representation_rejection_is_fail_closed_without_a_diagnostic() {
    let mut trace = trace_value();
    trace["schema_version"] = json!("mumei.effect-trace/v2");
    let dir = tempfile::tempdir().unwrap();
    let trace_path = write_fixture(&dir, "trace.json", &trace);
    let profile_path = write_fixture(&dir, "profile.json", &profile_value());
    let output = run(&trace_path, &profile_path);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("invalid effect trace or profile representation"));
}

#[test]
fn human_output_does_not_echo_producer_controlled_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mut trace = trace_value();
    let mut profile = profile_value();
    trace["trace_id"] = json!("trace-controlled-marker");
    profile["profile_id"] = json!("profile-controlled-marker");
    let trace_path = write_fixture(&dir, "trace.json", &trace);
    let profile_path = write_fixture(&dir, "profile.json", &profile);
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("evidence")
        .arg("check-effect-trace")
        .arg(&trace_path)
        .arg("--profile")
        .arg(&profile_path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("trace-controlled-marker"));
    assert!(!stdout.contains("profile-controlled-marker"));
}

#[test]
fn human_output_distinguishes_observed_effects_and_uncovered_responses() {
    let dir = tempfile::tempdir().unwrap();
    let trace_path = write_fixture(&dir, "trace.json", &parse_fixture(KILL_TRACE));
    let profile_path = write_fixture(&dir, "profile.json", &parse_fixture(KILL_PROFILE));
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["evidence", "check-effect-trace"])
        .arg(trace_path)
        .arg("--profile")
        .arg(profile_path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("world projection available: true"));
    assert!(stdout.contains("world observed effects: 3"));
    assert!(stdout.contains("world uncovered responses: 1"));
    assert!(stdout.contains("terminal postconditions evaluated: false"));
}

#[test]
fn schema_files_pin_versions_and_closed_representations() {
    for (path, expected) in [
        (
            "schema/effect-trace-profile.schema.json",
            "mumei.effect-trace-profile/v1",
        ),
        ("schema/effect-trace.schema.json", "mumei.effect-trace/v1"),
        (
            "schema/effect-trace-check.schema.json",
            "mumei.effect-trace-check/v1",
        ),
    ] {
        let schema: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["schema_version"]["const"], expected);
    }
    let profile = profile_value();
    let trace = trace_value();
    assert_eq!(profile["schema_version"], "mumei.effect-trace-profile/v1");
    assert_eq!(trace["schema_version"], "mumei.effect-trace/v1");
}
