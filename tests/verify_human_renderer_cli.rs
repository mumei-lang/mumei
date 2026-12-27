use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn mumei_command(current_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MUMEI_") {
            command.env_remove(name);
        }
    }
    command.current_dir(current_dir);
    command
}

fn run_verify(dir: &Path, source: &str, extra_args: &[&str]) -> Output {
    let input = dir.join("input.mm");
    fs::write(&input, source).expect("write input");
    let mut args = vec![
        "verify",
        input.to_str().expect("utf8 input path"),
        "--report-dir",
        dir.to_str().expect("utf8 report path"),
    ];
    args.extend_from_slice(extra_args);
    mumei_command(dir)
        .args(args)
        .output()
        .expect("run mumei verify")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn temp_case(name: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("u3-{name}-"))
        .tempdir()
        .expect("create tempdir")
}

const SUCCESS_SOURCE: &str = r#"atom increment(n: i64) -> i64
requires: n >= 0;
ensures: result > n;
effects: [];
body: n + 1;
"#;

const TRUSTED_SOURCE: &str = r#"trusted atom external_nonce(x: i64) -> i64
requires: x >= 0;
ensures: result >= 0;
effects: [];
body: x;

atom checked_step(x: i64) -> i64
requires: x >= 0;
ensures: result >= 1;
effects: [];
body: external_nonce(x) + 1;
"#;

const ASSUMED_REQUIRES_SOURCE: &str = r#"atom positive(x: i64) -> i64
requires assume: x > 0;
ensures: result > 0;
effects: [];
body: x;
"#;

const REFUTED_SOURCE: &str = r#"atom withdraw(balance: i64, amount: i64) -> i64
requires: balance >= 0 && amount >= 0;
ensures: result >= 0;
effects: [];
body: balance - amount;
"#;

const CONTRADICTION_SOURCE: &str = r#"atom identity(x: i64) -> i64
requires: x > 0 && x < 0;
ensures: result == x;
effects: [];
body: x;
"#;

const VACUITY_SOURCE: &str = r#"atom weak_add(x: i64, y: i64) -> i64
requires: x >= 0 && y >= 0;
ensures: result >= 0;
effects: [];
body: x + y + 1;
"#;

const UNKNOWN_SOURCE: &str = r#"atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
effects: [];
body: 0;
"#;

const UNSUPPORTED_SOURCE: &str = r#"atom symbolic_pow(x: i64, y: i64) -> i64
requires: x >= 0;
ensures: result == x**y && result == x;
effects: [];
body: x;
"#;

const PARSE_ERROR_SOURCE: &str = r#"atom broken(x: i64) -> i64
requires: x >= 0
ensures: result == x;
effects: [];
body: x;
"#;

const TYPE_ERROR_SOURCE: &str = r#"atom nested(xs: [[i64]]) -> i64
requires: true;
ensures: result >= 0;
effects: [];
body: 0;
"#;

#[test]
fn success_output_is_scope_qualified() {
    let dir = temp_case("success");
    let output = run_verify(dir.path(), SUCCESS_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "'increment': verified ✅ [scope: i64=int/unbounded, f64=exact-rational, effects=none]"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("deductively established claims cover only checked contract obligations"),
        "{stdout}"
    );
    assert!(
        stdout.contains("not established: runtime behavior outside the solver model"),
        "{stdout}"
    );
    assert!(stdout.contains("artifacts: report directory"), "{stdout}");
}

#[test]
fn cached_reuse_is_not_rendered_as_fresh_solver_evidence() {
    let dir = temp_case("cached");
    let first = run_verify(dir.path(), SUCCESS_SOURCE, &[]);
    assert!(
        first.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&first),
        stderr(&first)
    );

    let second = run_verify(dir.path(), SUCCESS_SOURCE, &[]);
    let stdout = stdout(&second);
    assert!(
        second.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&second)
    );
    assert!(stdout.contains("'increment': skipped (unchanged, cached) ⏩ [scope: cached prior evidence; no fresh solver invocation]"), "{stdout}");
    assert!(
        stdout.contains("boundaries in this run: 1 cached/no fresh solver"),
        "{stdout}"
    );
}

#[test]
fn trusted_atoms_are_not_rendered_as_deductively_verified() {
    let dir = temp_case("trusted");
    let output = run_verify(dir.path(), TRUSTED_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "'external_nonce': trusted ✅ [scope: contract trusted; body not established]"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("'checked_step': verified ✅ [scope:"),
        "{stdout}"
    );
    assert!(
        stdout.contains("boundaries in this run: 1 trusted"),
        "{stdout}"
    );
}

#[test]
fn assumed_clause_modes_are_explicit_unchecked_boundaries() {
    let dir = temp_case("clause-mode");
    let output = run_verify(dir.path(), ASSUMED_REQUIRES_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "clause boundary: requires `x > 0` is assumed in the body and not enforced at call sites"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("1 clause-mode override(s)"), "{stdout}");
}

#[test]
fn refutation_output_has_counterexample_scope_fidelity_and_next_actions() {
    let dir = temp_case("refuted");
    let output = run_verify(dir.path(), REFUTED_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    for expected in [
        "failure triage for 'withdraw' [scope:",
        "outcome: refuted",
        "violated clause: ensures `result >= 0`",
        "counterexample inputs for 'withdraw': amount = 1, balance = 0",
        "counterexample fidelity: exact; validation: validated; provenance: complete",
        "likely cause: implementation, missing precondition, or overstrong postcondition",
        "1. inspect the counterexample inputs against the body and failed clause",
        "2. fix the body, strengthen requires, or correct the ensures clause",
        "3. rerun `mumei verify` after the edit",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?}:\n{stdout}");
    }
}

#[test]
fn contradiction_output_is_spec_quality_not_counterexample_evidence() {
    let dir = temp_case("contradiction");
    let output = run_verify(dir.path(), CONTRADICTION_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("outcome: contradictory spec"), "{stdout}");
    assert!(
        stdout
            .contains("specification-quality finding; no implementation counterexample is claimed"),
        "{stdout}"
    );
    assert!(
        stdout.contains("remove or weaken the contradictory constraints"),
        "{stdout}"
    );
}

#[test]
fn vacuity_output_is_spec_quality_not_success_evidence() {
    let dir = temp_case("vacuity");
    let output = run_verify(dir.path(), VACUITY_SOURCE, &["--enable-vacuity-check"]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("outcome: vacuous"), "{stdout}");
    assert!(
        stdout.contains("not evidence of useful correctness"),
        "{stdout}"
    );
    assert!(stdout.contains("strengthen the postcondition"), "{stdout}");
}

#[test]
fn unknown_output_is_neither_success_nor_counterexample() {
    let dir = temp_case("unknown");
    let output = run_verify(dir.path(), UNKNOWN_SOURCE, &["--solver-timeout", "50"]);
    let stdout = stdout(&output);
    let stderr = stderr(&output);

    assert_eq!(
        output.status.code(),
        Some(3),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("outcome: inconclusive — no success claim and no counterexample evidence"),
        "{stdout}"
    );
    assert!(
        stdout.contains("solver result `unknown` is not a counterexample"),
        "{stdout}"
    );
    assert!(
        stdout.contains("do not treat this run as proof or counterexample evidence"),
        "{stdout}"
    );
    assert!(
        !stdout.contains("counterexample inputs for 'fermat3'"),
        "{stdout}"
    );
    assert!(
        stderr.contains("including 1 solver-inconclusive, not counterexample evidence"),
        "{stderr}"
    );
}

#[test]
fn unsupported_output_keeps_skipped_clause_boundary_visible() {
    let dir = temp_case("unsupported");
    let output = run_verify(dir.path(), UNSUPPORTED_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(3),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains("'symbolic_pow': unverifiable ⚠️ [scope:"),
        "{stdout}"
    );
    assert!(
        stdout.contains("outcome: unsupported/unverifiable"),
        "{stdout}"
    );
    assert!(
        stdout.contains("replace or isolate the unsupported construct"),
        "{stdout}"
    );
    assert!(
        stdout.contains("1 unverifiable, 1 skipped clause(s)"),
        "{stdout}"
    );
}

#[test]
fn parse_error_output_is_scoped_input_error_without_verify_header() {
    let dir = temp_case("parse-error");
    let output = run_verify(dir.path(), PARSE_ERROR_SOURCE, &[]);
    let stdout = stdout(&output);
    let stderr = stderr(&output);

    assert_eq!(
        output.status.code(),
        Some(4),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(!stdout.contains("Mumei verify: verifying"), "{stdout}");
    assert!(
        stderr.contains(
            "scope: input error before contract obligations; no atoms established or refuted"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("next action: fix the syntax/import/resolution error"),
        "{stderr}"
    );
}

#[test]
fn type_error_output_is_scoped_encoding_error() {
    let dir = temp_case("type-error");
    let output = run_verify(dir.path(), TYPE_ERROR_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("outcome: encoding/type error"), "{stdout}");
    assert!(
        stdout.contains("contract obligation was not evaluated"),
        "{stdout}"
    );
    assert!(
        stdout.contains("fix the reported syntax, type, or encoding error"),
        "{stdout}"
    );
}

#[test]
fn machine_json_output_does_not_include_human_scope_renderer() {
    let dir = temp_case("json");
    let input = dir.path().join("input.mm");
    fs::write(&input, SUCCESS_SOURCE).expect("write input");
    let output = mumei_command(dir.path())
        .args([
            "verify",
            input.to_str().expect("utf8 input path"),
            "--json",
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ])
        .output()
        .expect("run mumei verify");
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    serde_json::from_str::<serde_json::Value>(&stdout).expect("stdout remains one JSON document");
    assert!(!stdout.contains("failure triage"), "{stdout}");
    assert!(!stdout.contains("artifacts: report directory"), "{stdout}");
}
