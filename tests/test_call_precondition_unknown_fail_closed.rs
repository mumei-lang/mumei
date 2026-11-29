use serde_json::Value;
use std::{
    fs,
    process::{Command, Output},
};

const UNKNOWN_DIRECT_CALL: &str = r#"
atom fermat_req(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0 && x * x * x + y * y * y != z * z * z;
body: 0;

atom direct_caller(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
body: fermat_req(x, y, z);
"#;

const UNKNOWN_ATOM_REF_CALL: &str = r#"
atom fermat_req(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0 && x * x * x + y * y * y != z * z * z;
body: 0;

atom atom_ref_caller(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
body: call(atom_ref(fermat_req), x, y, z);
"#;

const PROVABLE_PRECONDITION: &str = r#"
atom nonnegative(x: i64) -> i64
requires: x >= 0;
ensures: result == x;
body: x;

atom direct_caller(x: i64) -> i64
requires: x >= 0;
body: nonnegative(x);

atom atom_ref_caller(x: i64) -> i64
requires: x >= 0;
body: call(atom_ref(nonnegative), x);
"#;

const VIOLATED_PRECONDITION: &str = r#"
atom positive(x: i64) -> i64
requires: x > 0;
ensures: result == x;
body: x;

atom direct_caller(x: i64) -> i64
requires: x >= 0;
body: positive(x);

atom atom_ref_caller(x: i64) -> i64
requires: x >= 0;
body: call(atom_ref(positive), x);
"#;

struct Run {
    _dir: tempfile::TempDir,
    output: Output,
    report: Value,
    certificate: Value,
    text: String,
}

fn verify(source: &str, timeout_ms: Option<&str>) -> Run {
    let dir = tempfile::Builder::new()
        .prefix("mumei_call_precondition_")
        .tempdir()
        .expect("create fresh temp directory");
    let home = dir.path().join("home");
    let cache = home.join(".cache");
    fs::create_dir_all(&cache).expect("create isolated HOME");
    let fixture = dir.path().join("main.mm");
    let certificate_path = dir.path().join("proof.json");
    fs::write(&fixture, source).expect("write fixture");

    let binary =
        std::env::var_os("MUMEI_TEST_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_mumei").into());
    let mut command = Command::new(binary);
    command
        .arg("verify")
        .arg(&fixture)
        .arg("--json")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&certificate_path);
    if let Some(timeout_ms) = timeout_ms {
        command.arg("--solver-timeout").arg(timeout_ms);
    }
    let output = command
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &cache)
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_STD_PATH")
        .env_remove("MUMEI_PROOF_BUNDLE")
        .env_remove("MUMEI_VERIFICATION_TIMEOUT_MS")
        .current_dir(dir.path())
        .output()
        .expect("run mumei verify");
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json_start = output
        .stdout
        .iter()
        .position(|byte| *byte == b'{')
        .unwrap_or_else(|| panic!("no JSON in verify output:\n{text}"));
    let report = serde_json::from_slice(&output.stdout[json_start..])
        .unwrap_or_else(|error| panic!("invalid verify JSON: {error}\n{text}"));
    let certificate: Value = serde_json::from_slice(
        &fs::read(&certificate_path)
            .unwrap_or_else(|_| panic!("missing proof certificate:\n{text}")),
    )
    .unwrap_or_else(|error| panic!("invalid proof certificate: {error}\n{text}"));

    Run {
        _dir: dir,
        output,
        report,
        certificate,
        text,
    }
}

fn atom_certificate<'a>(run: &'a Run, name: &str) -> &'a Value {
    run.certificate["atoms"]
        .as_array()
        .and_then(|atoms| atoms.iter().find(|atom| atom["name"] == name))
        .unwrap_or_else(|| panic!("missing certificate for {name}:\n{}", run.text))
}

fn assert_unknown_call_is_not_verified(run: &Run, caller: &str) {
    assert_ne!(
        atom_certificate(run, caller)["status"],
        "verified",
        "{caller} must not receive a verified certificate:\n{}",
        run.text
    );
    assert_ne!(
        run.report["status"], "success",
        "{caller} must not verify when its precondition check is unknown:\n{}",
        run.text
    );
    assert_ne!(run.output.status.code(), Some(0), "{}", run.text);
    assert!(
        run.report["diagnostics"]
            .as_array()
            .is_some_and(|diagnostics| diagnostics.iter().any(|diagnostic| {
                diagnostic["message"].as_str().is_some_and(|message| {
                    message.contains("precondition")
                        && message.contains("could not be proven: solver returned unknown")
                })
            })),
        "{caller} should report an inconclusive precondition obligation:\n{}",
        run.text
    );
}

fn assert_precondition_rejected(run: &Run, caller: &str) {
    assert_eq!(
        run.report["status"], "failed",
        "{caller} should fail for a satisfiable precondition violation:\n{}",
        run.text
    );
    assert!(
        atom_certificate(run, caller)["status"] != "verified",
        "{caller} must not receive a verified certificate:\n{}",
        run.text
    );
    assert!(
        run.report["diagnostics"]
            .as_array()
            .is_some_and(|diagnostics| diagnostics.iter().any(|diagnostic| {
                diagnostic["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("precondition"))
            })),
        "{caller} should retain the precondition failure diagnostic:\n{}",
        run.text
    );
}

#[test]
fn direct_call_precondition_unknown_is_inconclusive() {
    let run = verify(UNKNOWN_DIRECT_CALL, Some("50"));
    assert_unknown_call_is_not_verified(&run, "direct_caller");
}

#[test]
fn atom_ref_precondition_unknown_is_inconclusive() {
    let run = verify(UNKNOWN_ATOM_REF_CALL, Some("50"));
    assert_unknown_call_is_not_verified(&run, "atom_ref_caller");
}

#[test]
fn proved_direct_and_atom_ref_preconditions_verify() {
    let run = verify(PROVABLE_PRECONDITION, None);
    assert_eq!(run.report["status"], "success", "{}", run.text);
    assert_eq!(run.output.status.code(), Some(0), "{}", run.text);
    assert_eq!(
        atom_certificate(&run, "direct_caller")["status"],
        "verified",
        "{}",
        run.text
    );
    assert_eq!(
        atom_certificate(&run, "atom_ref_caller")["status"],
        "verified",
        "{}",
        run.text
    );
}

#[test]
fn sat_direct_and_atom_ref_precondition_violations_still_fail() {
    let run = verify(VIOLATED_PRECONDITION, None);
    assert_precondition_rejected(&run, "direct_caller");
    assert_precondition_rejected(&run, "atom_ref_caller");
}
