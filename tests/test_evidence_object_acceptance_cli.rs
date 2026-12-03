use mumei_core::object_acceptance::MAX_INPUT_BYTES;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Output, Stdio};

const FIXTURE: &str =
    include_str!("fixtures/verification-evidence/native_object_acceptance_shape.json");

fn run(args: &[&str], stdin_bytes: Option<&[u8]>) -> Output {
    run_with_z3_override(args, stdin_bytes, None)
}

fn run_with_z3_override(
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
    override_value: Option<&str>,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("MUMEI_ALLOW_UNTESTED_Z3");
    if let Some(value) = override_value {
        command.env("MUMEI_ALLOW_UNTESTED_Z3", value);
    }
    if stdin_bytes.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    let mut child = command.spawn().expect("spawn mumei");
    if let Some(bytes) = stdin_bytes {
        let mut stdin = child.stdin.take().expect("stdin pipe");
        stdin.write_all(bytes).expect("write stdin");
    }
    child.wait_with_output().expect("wait mumei")
}

fn legacy_fixture() -> Vec<u8> {
    let mut value: Value = serde_json::from_str(FIXTURE).unwrap();
    value["schema_version"] = json!("mumei.native-evidence-acceptance/v1");
    value.as_object_mut().unwrap().remove("z3_version");
    serde_json::to_vec(&value).unwrap()
}

#[test]
fn check_object_acceptance_valid_text_and_json_from_file_and_stdin() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("descriptor.json");
    std::fs::write(&path, FIXTURE).unwrap();

    let text = run(
        &[
            "evidence",
            "check-object-acceptance",
            path.to_str().unwrap(),
        ],
        None,
    );
    assert!(
        text.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text.stderr)
    );
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("Native object acceptance descriptor representation valid"));
    assert!(stdout.contains("producer Z3: 4.14.1.0"));
    assert!(stdout.contains("no producer authenticity or grade promotion"));

    let diag = run(
        &["evidence", "check-object-acceptance", "--stdin", "--json"],
        Some(FIXTURE.as_bytes()),
    );
    assert!(
        diag.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&diag.stderr)
    );
    let value: Value = serde_json::from_slice(&diag.stdout).unwrap();
    assert_eq!(
        value["schema_version"],
        "mumei.native-object-acceptance-check/v1"
    );
    assert_eq!(
        value["descriptor_schema_version"],
        "mumei.native-evidence-acceptance/v2"
    );
    assert_eq!(value["producer_z3_version"], "4.14.1.0");
    assert_eq!(value["producer_z3_tested"], true);
    assert_eq!(value["representation"], "valid");
    assert_eq!(value["recheck"], "not_performed");
    assert_eq!(
        value["scope"],
        "native_bundle_object_translation_correspondence"
    );
    assert_eq!(value["checked_correspondence_items"], 10);
    assert_eq!(value["checked_functions"], 2);
}

#[test]
fn check_object_acceptance_json_reports_v1_and_v2_producer_provenance() {
    let v2 = run(
        &["evidence", "check-object-acceptance", "--stdin", "--json"],
        Some(FIXTURE.as_bytes()),
    );
    assert!(v2.status.success());
    let v2: Value = serde_json::from_slice(&v2.stdout).unwrap();
    assert_eq!(
        v2["descriptor_schema_version"],
        "mumei.native-evidence-acceptance/v2"
    );
    assert_eq!(v2["producer_z3_version"], "4.14.1.0");
    assert_eq!(v2["producer_z3_tested"], true);

    let mut untested: Value = serde_json::from_str(FIXTURE).unwrap();
    untested["z3_version"] = json!("4.12.1.0");
    let untested = serde_json::to_vec(&untested).unwrap();
    let untested = run_with_z3_override(
        &["evidence", "check-object-acceptance", "--stdin", "--json"],
        Some(&untested),
        Some("1"),
    );
    assert!(untested.status.success());
    let untested: Value = serde_json::from_slice(&untested.stdout).unwrap();
    assert_eq!(untested["producer_z3_version"], "4.12.1.0");
    assert_eq!(untested["producer_z3_tested"], false);

    let v1_bytes = legacy_fixture();
    let v1 = run(
        &["evidence", "check-object-acceptance", "--stdin", "--json"],
        Some(&v1_bytes),
    );
    assert!(v1.status.success());
    let v1: Value = serde_json::from_slice(&v1.stdout).unwrap();
    assert_eq!(
        v1["descriptor_schema_version"],
        "mumei.native-evidence-acceptance/v1"
    );
    assert!(v1["producer_z3_version"].is_null());
    assert_eq!(v1["producer_z3_tested"], false);
}

#[test]
fn check_object_acceptance_emit_evidence_round_trips_through_evidence_check() {
    let emitted = run(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(FIXTURE.as_bytes()),
    );
    assert!(
        emitted.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&emitted.stderr)
    );

    let evidence: Value = serde_json::from_slice(&emitted.stdout).unwrap();
    assert_eq!(evidence["schema_version"], "mumei.verification-evidence/v1");
    assert_eq!(evidence["subject"]["kind"], "native_artifact");
    assert_eq!(evidence["method"], "bounded_model_checking");
    assert_eq!(evidence["scope"]["kind"], "bounded");
    assert_eq!(evidence["semantics"]["integer_model"], "wrapping_i64");
    assert_eq!(
        evidence["provenance"]["configuration_fingerprint"],
        "0000000000000000000000000000000000000000000000000000000000000004"
    );

    let checked = run(
        &["evidence", "check", "--stdin", "--json"],
        Some(&emitted.stdout),
    );
    assert!(
        checked.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let check_json: Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(check_json["representation"], "valid");
}

#[test]
fn check_object_acceptance_emit_evidence_gates_untested_or_unknown_producer_z3() {
    let mut untested: Value = serde_json::from_str(FIXTURE).unwrap();
    untested["z3_version"] = json!("4.12.1.0");
    let untested = serde_json::to_vec(&untested).unwrap();
    let untested_reason = "object acceptance descriptor was produced with untested Z3 4.12.1.0 (machine-code TV requires 4.14.x); set MUMEI_ALLOW_UNTESTED_Z3=1 to accept anyway";

    let rejected = run(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(&untested),
    );
    assert_eq!(rejected.status.code(), Some(1));
    assert!(rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains(untested_reason));

    let allowed = run_with_z3_override(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(&untested),
        Some("1"),
    );
    assert!(allowed.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&allowed.stdout).unwrap()["schema_version"],
        "mumei.verification-evidence/v1"
    );
    let warning = String::from_utf8_lossy(&allowed.stderr);
    assert!(warning.contains("warning: MUMEI_ALLOW_UNTESTED_Z3"));
    assert!(warning.contains("4.12.1.0"));

    let legacy = legacy_fixture();
    let legacy_reason = "object acceptance descriptor has no producer Z3 provenance (schema v1); re-run accept-object to produce a v2 descriptor, or set MUMEI_ALLOW_UNTESTED_Z3=1";
    let rejected_legacy = run(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(&legacy),
    );
    assert_eq!(rejected_legacy.status.code(), Some(1));
    assert!(rejected_legacy.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected_legacy.stderr).contains(legacy_reason));

    let allowed_legacy = run_with_z3_override(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(&legacy),
        Some("1"),
    );
    assert!(allowed_legacy.status.success());
    let warning = String::from_utf8_lossy(&allowed_legacy.stderr);
    assert!(warning.contains("warning: MUMEI_ALLOW_UNTESTED_Z3"));
    assert!(warning.contains("unknown"));
}

#[test]
fn check_object_acceptance_rejects_tampered_and_oversized_inputs() {
    let mut bad: Value = serde_json::from_str(FIXTURE).unwrap();
    bad["checks_performed"]
        .as_array_mut()
        .unwrap()
        .push(json!("object_translation_correspondence"));
    let bad_bytes = serde_json::to_vec(&bad).unwrap();
    let res = run(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(&bad_bytes),
    );
    assert!(!res.status.success());
    assert!(res.stdout.is_empty());

    let mut bad_scope: Value = serde_json::from_str(FIXTURE).unwrap();
    bad_scope["source_machine_tv"]["object_link_correspondence"] =
        json!("unchecked_not_translation_validated");
    let bad_scope_bytes = serde_json::to_vec(&bad_scope).unwrap();
    let res2 = run(
        &["evidence", "check-object-acceptance", "--stdin", "--json"],
        Some(&bad_scope_bytes),
    );
    assert!(!res2.status.success());
    assert!(res2.stdout.is_empty());

    let oversized = vec![b' '; MAX_INPUT_BYTES + 1];
    let res3 = run(
        &["evidence", "check-object-acceptance", "--stdin"],
        Some(&oversized),
    );
    assert!(!res3.status.success());
    assert!(res3.stdout.is_empty());

    // A valid descriptor under the 256 KiB descriptor cap whose projected
    // Common Evidence v1 record exceeds 64 KiB must fail closed on --emit-evidence.
    let mut huge_fields: Value = serde_json::from_str(FIXTURE).unwrap();
    huge_fields["register_convention_assumed"] = json!("r".repeat(40_000));
    let huge_bytes = serde_json::to_vec(&huge_fields).unwrap();
    assert!(huge_bytes.len() <= MAX_INPUT_BYTES);
    let res4 = run(
        &[
            "evidence",
            "check-object-acceptance",
            "--stdin",
            "--emit-evidence",
        ],
        Some(&huge_bytes),
    );
    assert!(!res4.status.success());
    assert!(res4.stdout.is_empty());
}

/// Pin the artifact semantics the evidence-chain completeness map depends on
/// (docs/analysis/2026-12-03-evidence-chain-semantic-completeness-map.md): the
/// negative-space honesty surface must stay mandatory, and the proof-cert
/// family intentionally keeps additive extension tolerance. If either drifts,
/// the semantic map's classification is stale and must be re-reviewed.
#[test]
fn semantic_map_schema_assumptions_are_pinned() {
    let acceptance_schema: serde_json::Value = serde_json::from_str(include_str!(
        "../schema/native-object-acceptance.schema.json"
    ))
    .expect("schema parses");
    let required = acceptance_schema["required"]
        .as_array()
        .expect("required list");
    assert!(
        required.iter().any(|v| v == "checks_not_performed"),
        "checks_not_performed must stay required: it is the negative-space honesty surface"
    );
    assert!(
        required.iter().any(|v| v == "checks_performed"),
        "checks_performed must stay required"
    );
    assert_eq!(
        acceptance_schema["additionalProperties"],
        serde_json::Value::Bool(false),
        "object-acceptance must keep failing closed on unknown fields"
    );

    let cert_schema: serde_json::Value =
        serde_json::from_str(include_str!("../schema/proof-cert.schema.json"))
            .expect("schema parses");
    assert_eq!(
        cert_schema["additionalProperties"],
        serde_json::Value::Bool(true),
        "the completeness map records proof-cert extension tolerance; if this changes, re-review the map"
    );
}
