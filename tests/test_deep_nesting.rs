//! Deep expression nesting must not crash the verifier.
//!
//! Before the verifier dispatch moved onto a large-stack worker thread,
//! realistic nesting depths aborted the process with a main-thread stack
//! overflow (SIGABRT, no diagnostic): branch nesting around depth 12-20,
//! pure arithmetic around depth 50 — see
//! docs/analysis/2026-11-30-nested-branch-composition.md and issue #1554.
//! These pins generate deep fixtures programmatically and assert the CLI
//! completes with a verdict instead of crashing.

use serde_json::Value;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn nested_branches(depth: usize) -> String {
    fn build(d: usize) -> String {
        if d == 0 {
            "x".to_string()
        } else {
            format!("if x > {} {{ {} + 1 }} else {{ 0 }}", d - 1, build(d - 1))
        }
    }
    format!(
        "atom deep_branch(x: i64) -> i64\n\
         requires: x >= 0 && x < 1000;\n\
         ensures: result >= 0;\n\
         body: {{\n    {}\n}}\n",
        build(depth)
    )
}

fn nested_arithmetic(depth: usize) -> String {
    let mut expr = "x".to_string();
    for _ in 0..depth {
        expr = format!("({expr} + 1)");
    }
    format!(
        "atom deep_arith(x: i64) -> i64\n\
         requires: x >= 0 && x < 1000;\n\
         ensures: result >= x;\n\
         body: {{\n    {}\n}}\n",
        expr
    )
}

fn verify_deep(tag: &str, source: &str, target: &str) -> (std::process::Output, String) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mumei_deep_nesting_{tag}_{}_{}",
        std::process::id(),
        nonce
    ));
    std::fs::create_dir_all(&dir).expect("create fixture directory");
    let fixture = dir.join(format!("{target}.mm"));
    std::fs::write(&fixture, source).expect("write fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg(&fixture)
        .arg("--json")
        .arg("--report-dir")
        .arg(&dir)
        .current_dir(&dir)
        .output()
        .expect("run verify");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let _ = std::fs::remove_dir_all(dir);
    (output, stdout)
}

fn assert_completes_with_verdict(tag: &str, source: &str, target: &str, expected: &str) {
    let (output, stdout) = verify_deep(tag, source, target);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("stack overflow") && !stderr.contains("has overflowed its stack"),
        "verifier aborted with a stack overflow on {target}:\n{stderr}"
    );
    let json_start = stdout
        .find('{')
        .unwrap_or_else(|| panic!("no JSON verdict for {target}:\n{stdout}\n{stderr}"));
    let payload: Value = serde_json::from_str(&stdout[json_start..])
        .unwrap_or_else(|err| panic!("unparseable verdict for {target}: {err}\n{stdout}"));
    assert_eq!(
        payload.get("status").and_then(Value::as_str),
        Some(expected),
        "unexpected verdict for {target}: {stdout}"
    );
}

/// Branch nesting depth 20 aborted before the worker-thread fix; it must
/// now verify successfully.
#[test]
fn deep_branch_nesting_depth_20_verifies() {
    assert_completes_with_verdict("branch20", &nested_branches(20), "deep_branch", "success");
}

/// Pure arithmetic nesting depth 100 (twice the old depth-50 crash
/// threshold) verifies successfully.
#[test]
fn deep_arithmetic_nesting_depth_100_verifies() {
    assert_completes_with_verdict("arith100", &nested_arithmetic(100), "deep_arith", "success");
}

/// Even when the work exceeds the constraint budget (depth 500), the
/// verifier must fail with a diagnostic verdict — not crash.
#[test]
fn very_deep_arithmetic_fails_with_diagnostic_not_crash() {
    let (output, stdout) = verify_deep("arith500", &nested_arithmetic(500), "deep_arith");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("stack overflow") && !stderr.contains("has overflowed its stack"),
        "verifier aborted with a stack overflow on depth-500 input:\n{stderr}"
    );
    // A clean verdict failure exits with a nonzero code; a crash would be
    // signal termination, for which `code()` is None on unix.
    assert!(
        output.status.code().is_some(),
        "depth-500 input should exit with a verdict code rather than a fatal signal:\n{stderr}"
    );
    let json_start = stdout
        .find('{')
        .unwrap_or_else(|| panic!("no JSON verdict for depth-500 input:\n{stdout}\n{stderr}"));
    let payload: Value = serde_json::from_str(&stdout[json_start..]).expect("parse verdict");
    assert_eq!(
        payload.get("status").and_then(Value::as_str),
        Some("inconclusive"),
        "depth-500 input should be inconclusive, got: {stdout}"
    );
    assert_eq!(
        payload.get("failure_type").and_then(Value::as_str),
        Some("constraint_budget_exceeded"),
        "depth-500 input should fail through the budget guard, got: {stdout}"
    );
    assert_eq!(payload["outcome_class"], "resource_limit");
    assert_eq!(payload["raw_reason"], payload["reason"]);
}
