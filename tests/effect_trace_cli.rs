use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const PROFILE: &str = include_str!("fixtures/effect_trace/line_read_profile.json");
const TRACE: &str = include_str!("fixtures/effect_trace/line_read_valid_trace.json");
const EXPECTED_REPORT: &str = include_str!("fixtures/effect_trace/line_read_check_report.json");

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
    let dir = tempfile::tempdir().unwrap();
    let trace_path = write_fixture(&dir, "trace.json", &trace);
    let profile_path = write_fixture(&dir, "profile.json", &profile_value());
    let output = run(&trace_path, &profile_path);
    let report = report(&output);
    (output, report)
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
