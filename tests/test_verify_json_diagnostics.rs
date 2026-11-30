//! Regression coverage for `mumei verify --json` diagnostics on paths that were
//! previously unreachable or crashed the CLI.

use std::path::PathBuf;
use std::process::Command;

fn write_fixture(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_json_diag_{}_{}_{}",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&dir).expect("create fixture dir");
    let path = dir.join(format!("{name}.mm"));
    std::fs::write(&path, source).expect("write fixture");
    path
}

static REPORT_DIR_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// Unique report dir per run: report.json defaults to the shared repo-root
// cwd, which concurrent `mumei` processes from other tests clobber.
fn unique_report_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_verify_json_diagnostics_{}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
        REPORT_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
    ));
    std::fs::create_dir_all(&dir).expect("create report dir");
    dir
}

fn verify_json(
    fixture: &PathBuf,
    extra_args: &[&str],
) -> (std::process::Output, serde_json::Value) {
    let report_dir = unique_report_dir();
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg(fixture)
        .arg("--json")
        .arg("--report-dir")
        .arg(&report_dir)
        .args(extra_args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to run verify --json");
    let _ = std::fs::remove_dir_all(&report_dir);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let json_start = stdout
        .find('{')
        .unwrap_or_else(|| panic!("no JSON in stdout:\n{stdout}"));
    let payload: serde_json::Value = serde_json::from_str(&stdout[json_start..])
        .unwrap_or_else(|err| panic!("{err}: verify --json must emit valid JSON:\n{stdout}"));
    (output, payload)
}

#[test]
fn verify_json_always_reports_the_linked_z3_version() {
    let fixture = write_fixture(
        "z3_version",
        r#"
atom z3_version(x: i64) -> i64
requires: x >= 0;
ensures: result >= x;
body: x;
"#,
    );
    let expected = mumei_core::verification::linked_z3_version_string();

    let (output, payload) = verify_json(&fixture, &[]);
    assert!(output.status.success());
    assert_eq!(payload["z3_version"].as_str(), Some(expected.as_str()));

    std::fs::remove_file(&fixture).expect("remove fixture for early-error check");
    let (output, payload) = verify_json(&fixture, &[]);
    assert!(!output.status.success());
    assert_eq!(payload["z3_version"].as_str(), Some(expected.as_str()));
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");
}

/// A pattern candidate that does not mention the quantified variable (here
/// `arr[j]`, bound by the inner `exists`) made Z3 return a null AST, which the
/// z3 crate turned into a panic.
#[test]
fn nested_forall_exists_over_arrays_does_not_crash() {
    let fixture = write_fixture(
        "nested_quantifiers",
        r#"
atom nested_q(arr: [i64], n: i64)
requires: n >= 0 && forall(i, 0, n, exists(j, 0, n, arr[i] * arr[j] >= 0));
ensures: result >= 0;
body: n;
"#,
    );
    let (output, _payload) = verify_json(&fixture, &[]);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");
    assert_ne!(
        output.status.code(),
        Some(101),
        "nested quantifiers must not panic\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn if_forall_program() -> String {
    r#"
atom total(daily: [i64], n: i64, threshold: i64, acc: [i64]) -> i64
requires: len(daily) == n && n >= 1 && len(acc) == n + 1 && acc[0] == 0 && forall(k, 0, n, acc[k + 1] == acc[k] + (if daily[k] > threshold { daily[k] - threshold } else { 0 }));
ensures: result == acc[n];
body: {
    let extra = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && extra == acc[i]
    decreases: n - i
    {
        extra = extra + (if daily[i] > threshold { daily[i] - threshold } else { 0 });
        i = i + 1;
    };
    extra
}
"#
    .to_string()
}

#[test]
fn if_in_requires_forall_proves_without_panicking() {
    let fixture = write_fixture("if_forall_correct", &if_forall_program());
    let (output, payload) = verify_json(&fixture, &[]);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");

    assert_eq!(payload["status"], "success", "{payload:#}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("panicked"),
        "requires-side forall with if must not panic\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn if_in_requires_forall_refutes_buggy_loop_without_panicking() {
    let buggy = if_forall_program()
        .replace("let i = 0;", "let i = 1;")
        .replace(
            "invariant: i >= 0 && i <= n && extra == acc[i]",
            "invariant: i >= 1 && i <= n && extra == acc[i] - acc[1]",
        );
    let fixture = write_fixture("if_forall_buggy", &buggy);
    let (output, payload) = verify_json(&fixture, &[]);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");

    assert_eq!(payload["status"], "failed", "{payload:#}");
    assert!(
        payload["diagnostics"]
            .as_array()
            .is_some_and(|diagnostics| {
                diagnostics.iter().any(|diagnostic| {
                    diagnostic["message"].as_str().is_some_and(|message| {
                        message.contains("Postcondition (ensures) is not satisfied")
                    })
                })
            }),
        "buggy loop should be refuted by the postcondition\n{payload:#}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("panicked"),
        "buggy requires-side forall must be refuted, not panic\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_solver_unknown_fails_closed(name: &str, source: &str) {
    let fixture = write_fixture(name, source);
    let (output, payload) = verify_json(&fixture, &["--solver-timeout", "1"]);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");

    assert_ne!(
        payload["status"], "success",
        "{name} must not verify when an obligation check is unknown: {payload:#}"
    );
    assert_ne!(output.status.code(), Some(0));
    assert!(
        payload["diagnostics"]
            .as_array()
            .is_some_and(|diagnostics| {
                diagnostics.iter().any(|diagnostic| {
                    diagnostic["message"].as_str().is_some_and(|message| {
                        message.contains("could not be proven: solver returned unknown")
                            || message.contains("Invariant not preserved")
                    })
                })
            }),
        "{name} should report an inconclusive or rejected obligation\n{payload:#}"
    );
}

#[test]
fn m186_solver_unknown_does_not_fail_open() {
    assert_solver_unknown_fails_closed(
        "m186",
        r#"
atom overtime_minutes(daily: [i64], n: i64, threshold: i64, acc: [i64]) -> i64
    requires: len(daily) == n && n >= 1 && len(acc) == n + 1 && acc[0] == 0 && forall(k, 0, n, (daily[k] > threshold => acc[k + 1] == acc[k] + daily[k] - threshold) && (daily[k] <= threshold => acc[k + 1] == acc[k]));
    ensures: result == acc[n];
    body: {
        let extra = 0;
        let i = 0;
        while i < n
        invariant: i >= 0 && i <= n && extra == acc[i]
        decreases: n - i
        {
            extra = extra - (if daily[i] > threshold { daily[i] - threshold } else { 0 });
            i = i + 1;
        };
        extra
    }
"#,
    );
}

#[test]
fn m245_solver_unknown_does_not_fail_open() {
    assert_solver_unknown_fails_closed(
        "m245",
        r#"
atom overtime_minutes(daily: [i64], n: i64, threshold: i64, acc: [i64]) -> i64
    requires: len(daily) == n && n >= 1 && len(acc) == n + 1 && acc[0] == 0 && forall(k, 0, n, (daily[k] > threshold => acc[k + 1] == acc[k] + daily[k] - threshold) && (daily[k] <= threshold => acc[k + 1] == acc[k]));
    ensures: result == acc[n];
    body: {
        let extra = 0;
        let i = 0;
        while i < n
        invariant: i >= 0 && i <= n && extra == acc[i]
        decreases: n - i
        {
            extra = extra + (if daily[i] > threshold { daily[i] - threshold } else { 1 });
            i = i + 1;
        };
        extra
    }
"#,
    );
}

#[test]
fn escalation_candidate_diagnostic_carries_reason() {
    let fixture = write_fixture(
        "escalation_candidate",
        r#"
atom hard_nonlinear(a: i64, b: i64, c: i64, n: i64)
requires: a > 0 && b > 0 && c > 0 && n > 2 && n < 10;
ensures: result >= 0 && a * a * a + b * b * b * c != c * c * c * a * b + n * n * n * a;
body: a + b + c;
"#,
    );
    let (_output, payload) = verify_json(&fixture, &["--solver-timeout", "200", "--escalate-lean"]);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");

    let diagnostics = payload["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    let candidate = diagnostics
        .iter()
        .find(|d| d["code"] == "escalation_candidate")
        .unwrap_or_else(|| panic!("no escalation_candidate diagnostic in:\n{payload:#}"));
    assert_eq!(candidate["atom"], "hard_nonlinear");
    assert_eq!(candidate["severity"], "warning");
    assert!(
        candidate["escalation_reason"].is_string(),
        "escalation candidates must carry a reason: {payload:#}"
    );
    assert!(
        candidate["tags"]
            .as_array()
            .is_some_and(|tags| tags.iter().any(|tag| tag == "z3_unknown")),
        "escalation candidate must be tagged with the z3 result: {payload:#}"
    );
}

/// The inner-quantifier lowering path in `translator/expr.rs` needs the same
/// guard: here the inner `forall j` only sees `arr[i]`, which cannot trigger it.
#[test]
fn forall_nested_in_forall_does_not_crash() {
    let fixture = write_fixture(
        "nested_foralls",
        r#"
atom nested_forall(arr: [i64], n: i64)
requires: n >= 0 && forall(i, 0, n, forall(j, 0, n, arr[i] >= 0));
ensures: result >= 0;
body: n;
"#,
    );
    let (output, _payload) = verify_json(&fixture, &[]);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture dir");
    assert_ne!(
        output.status.code(),
        Some(101),
        "nested foralls must not panic\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
