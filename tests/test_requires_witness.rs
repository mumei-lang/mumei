//! Tests for the requires-region SAT witness surface emitted on the
//! `ensures_unsat` spec-contradiction path.
//!
//! The witness is scaffolding evidence for requires-region non-emptiness
//! only — never correctness, adequacy, detection, separation, or
//! semantic-equivalence evidence. UNSAT, unknown, and timeout outcomes carry
//! no witness, and witness absence is never a success signal.

use std::path::PathBuf;
use std::process::{Command, Output};

fn verify_source(name: &str, source: &str) -> (PathBuf, Output, serde_json::Value, String) {
    let dir = std::env::temp_dir().join(format!(
        "mumei_requires_witness_{}_{}_{}",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&dir).expect("create fixture directory");
    let fixture = dir.join(format!("{name}.mm"));
    let report_dir = dir.join("reports");
    std::fs::create_dir_all(&report_dir).expect("create report directory");
    std::fs::write(&fixture, source).expect("write fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--report-dir")
        .arg(&report_dir)
        .arg("--disable-spurious-detection")
        .arg(&fixture)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify");
    let report: serde_json::Value = serde_json::from_slice(
        &std::fs::read(report_dir.join("report.json")).expect("read report.json"),
    )
    .expect("parse report.json");
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (dir, output, report, text)
}

fn as_i64(value: &serde_json::Value) -> Option<i64> {
    value.as_str()?.parse::<i64>().ok()
}

#[test]
fn ensures_unsat_emits_replayable_requires_witness() {
    let (_dir, output, report, text) = verify_source(
        "control_witness",
        r#"
atom control_witness(x: i64)
requires: x > 0;
ensures: false;
body: x;
"#,
    );
    assert!(!output.status.success(), "{text}");
    assert_eq!(report["failure_type"], "ensures_unsat", "{text}");
    let witness = report["requires_witness"]
        .as_object()
        .expect("witness object");
    let x = as_i64(&witness["x"]).expect("integer x witness");
    // replay check: the witness must actually satisfy the requires clause
    assert!(x > 0, "witness must satisfy requires x > 0, got {x}");
    assert_eq!(
        report["requires_witness_provenance"]["values"]["x"]["status"],
        "raised"
    );
    assert_eq!(
        report["requires_witness_provenance"]["values"]["x"]["source_type"],
        "i64"
    );
    assert!(
        report["requires_witness_boundary"]
            .as_str()
            .is_some_and(|b| b.contains("scaffolding only")),
        "boundary wording must fix the non-claim"
    );
    // the witness vocabulary never conflates with counterexample vocabulary:
    // a spec contradiction carries no postcondition counterexample
    assert!(
        report.get("counterexample").is_none(),
        "spec contradiction must not emit a counterexample"
    );
}

#[test]
fn ensures_unsat_witness_satisfies_multi_param_requires() {
    let (_dir, output, report, text) = verify_source(
        "control_multi",
        r#"
atom control_multi(x: i64, y: i64)
requires: x > 5 && y < 100;
ensures: false;
body: x + y;
"#,
    );
    assert!(!output.status.success(), "{text}");
    assert_eq!(report["failure_type"], "ensures_unsat", "{text}");
    let witness = report["requires_witness"]
        .as_object()
        .expect("witness object");
    let x = as_i64(&witness["x"]).expect("integer x witness");
    let y = as_i64(&witness["y"]).expect("integer y witness");
    assert!(x > 5, "witness must satisfy requires x > 5, got {x}");
    assert!(y < 100, "witness must satisfy requires y < 100, got {y}");
}

#[test]
fn requires_unsat_emits_no_witness() {
    // an empty requires region can never have a witness; the error kind is
    // requires_unsat and no requires_witness key may appear
    let (_dir, output, report, text) = verify_source(
        "control_empty",
        r#"
atom control_empty(x: i64)
requires: x > 0 && x < 0;
ensures: false;
body: x;
"#,
    );
    assert!(!output.status.success(), "{text}");
    assert_eq!(report["failure_type"], "requires_unsat", "{text}");
    assert!(
        report.get("requires_witness").is_none(),
        "empty requires region must not produce a witness"
    );
    assert!(report.get("requires_witness_provenance").is_none());
}

#[test]
fn verified_atom_has_no_requires_witness() {
    // witness absence on the success path — absence is never a success
    // signal, and success never carries the failure-path surface
    let (_dir, output, report, text) = verify_source(
        "healthy_atom",
        r#"
atom healthy_atom(x: i64) -> i64
requires: x > 0;
ensures: result > 0;
body: x;
"#,
    );
    assert!(output.status.success(), "{text}");
    assert_eq!(report["status"], "success", "{text}");
    assert!(report.get("requires_witness").is_none());
}

#[test]
fn postcondition_violation_has_no_requires_witness() {
    // a normal postcondition violation already carries a counterexample; the
    // requires witness surface must not leak into it — the vocabularies stay
    // distinct
    let (_dir, output, report, text) = verify_source(
        "violation_atom",
        r#"
atom violation_atom(x: i64) -> i64
requires: x > 0;
ensures: result > 10;
body: x;
"#,
    );
    assert!(!output.status.success(), "{text}");
    assert_eq!(report["failure_type"], "postcondition_violated", "{text}");
    assert!(report.get("counterexample").is_some(), "{text}");
    assert!(report.get("requires_witness").is_none());
}

#[test]
fn witness_shape_is_flat_string_map() {
    let (_dir, _output, report, _text) = verify_source(
        "control_shape",
        r#"
atom control_shape(x: i64)
requires: x >= 42;
ensures: false;
body: x;
"#,
    );
    let witness = report["requires_witness"]
        .as_object()
        .expect("witness object");
    for (key, value) in witness {
        assert!(!key.starts_with("__"), "solver-internal key leaked: {key}");
        assert!(
            value.is_string(),
            "witness values must be strings for replayability: {key}"
        );
    }
    let provenance = report["requires_witness_provenance"]
        .as_object()
        .expect("provenance object");
    assert!(provenance.contains_key("complete"));
    assert!(provenance.contains_key("values"));
}

#[test]
fn json_stdout_carries_requires_witness() {
    // the additive surface must reach the machine-consumed stdout payload,
    // not only report.json
    let dir = std::env::temp_dir().join(format!(
        "mumei_requires_witness_stdout_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&dir).expect("create fixture directory");
    let fixture = dir.join("stdout_atom.mm");
    std::fs::write(
        &fixture,
        r#"
atom stdout_atom(x: i64)
requires: x > 0;
ensures: false;
body: x;
"#,
    )
    .expect("write fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--json")
        .arg(&fixture)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --json");
    let stdout: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("parse stdout json");
    assert!(
        stdout["requires_witness"]["x"].is_string(),
        "stdout json must carry the witness: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(stdout["requires_witness_provenance"].is_object());
}
