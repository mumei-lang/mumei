use serde_json::Value;
use std::process::Command;

fn run_verify_json(source: &str) -> (Option<i32>, Value) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.mm");
    std::fs::write(&file, source).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(dir.path())
        .args(["verify", "--json", "--report-dir", ".", "case.mm"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "expected JSON stdout, got error {err}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code(), report)
}

#[test]
fn nine_state_effect_is_inconclusive_instead_of_passing() {
    let source = r#"
effect BigMachine
    states: [S0, S1, S2, S3, S4, S5, S6, S7, S8];
    initial: S0;
    transition step0: S0 -> S1;
    transition step1: S1 -> S2;

atom violates_big_machine(x: i64)
    effects: [BigMachine];
    effect_pre: { BigMachine: S0 };
    effect_post: { BigMachine: S2 };
    requires: x > 0;
    ensures: result == x;
    body: {
        perform BigMachine.step1;
        x
    }
"#;
    let (code, report) = run_verify_json(source);
    assert_eq!(
        code,
        Some(3),
        "expected exit code 3 (inconclusive): {report:#}"
    );
    assert_eq!(report["status"], "inconclusive", "{report:#}");
    assert_eq!(report["outcome_class"], "unknown", "{report:#}");
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "temporal_state_limit_exceeded"
                && w["message"].as_str().unwrap_or("").contains("BigMachine")),
        "expected temporal_state_limit_exceeded warning: {report:#}"
    );
}

#[test]
fn unrelated_pure_atom_still_verifies_when_module_declares_nine_state_effect() {
    let source = r#"
effect BigMachine
    states: [S0, S1, S2, S3, S4, S5, S6, S7, S8];
    initial: S0;
    transition step0: S0 -> S1;

atom pure_add(x: i64)
    requires: x >= 0;
    ensures: result == x + 1;
    body: { x + 1 }
"#;
    let (code, report) = run_verify_json(source);
    assert_eq!(code, Some(0), "pure atom should still verify: {report:#}");
    assert_eq!(report["status"], "success", "{report:#}");
}

#[test]
fn nine_state_effect_loss_vector_is_unverifiable() {
    let source = r#"
effect BigMachine
    states: [S0, S1, S2, S3, S4, S5, S6, S7, S8];
    initial: S0;
    transition step0: S0 -> S1;

atom touches_big_machine(x: i64)
    effects: [BigMachine];
    effect_pre: { BigMachine: S0 };
    effect_post: { BigMachine: S1 };
    requires: x > 0;
    ensures: result == x;
    body: {
        perform BigMachine.step0;
        x
    }
"#;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.mm");
    std::fs::write(&file, source).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(dir.path())
        .args(["verify", "--emit", "loss-vector", "case.mm"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(3),
        "expected exit code 3: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        payload["status"], "verification_unverifiable",
        "{payload:#}"
    );
}

#[test]
fn nine_state_effect_emits_sarif_warning() {
    let source = r#"
effect BigMachine
    states: [S0, S1, S2, S3, S4, S5, S6, S7, S8];
    initial: S0;
    transition step0: S0 -> S1;

atom touches_big_machine(x: i64)
    effects: [BigMachine];
    effect_pre: { BigMachine: S0 };
    effect_post: { BigMachine: S1 };
    requires: x > 0;
    ensures: result == x;
    body: {
        perform BigMachine.step0;
        x
    }
"#;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("case.mm");
    std::fs::write(&file, source).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(dir.path())
        .args(["verify", "--report-dir", ".", "--emit", "sarif", "case.mm"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(3),
        "expected exit code 3: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let sarif_bytes = std::fs::read(dir.path().join("report.sarif")).unwrap();
    let sarif: Value = serde_json::from_slice(&sarif_bytes).unwrap();
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert!(
        results.iter().any(|r| {
            r["ruleId"] == "temporal_state_limit_exceeded"
                && r["level"] == "warning"
                && r["kind"] == "review"
                && r["properties"]["atom"] == "touches_big_machine"
        }),
        "expected temporal_state_limit_exceeded SARIF warning result: {sarif:#}"
    );
}

#[test]
fn duplicate_transition_from_same_state_fails_closed() {
    let source = r#"
effect AmbiguousFile
    states: [Closed, Open, Locked];
    initial: Closed;
    transition open: Closed -> Open;
    transition open: Closed -> Locked;

atom use_ambiguous(x: i64)
    effects: [AmbiguousFile];
    effect_pre: { AmbiguousFile: Closed };
    effect_post: { AmbiguousFile: Locked };
    requires: x > 0;
    ensures: result == x;
    body: {
        perform AmbiguousFile.open;
        x
    }
"#;
    let (code, report) = run_verify_json(source);
    assert_eq!(
        code,
        Some(1),
        "duplicate transition must fail closed as rejected: {report:#}"
    );
    assert_eq!(report["status"], "failed", "{report:#}");
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["message"]
                .as_str()
                .unwrap_or("")
                .contains("duplicate transition")),
        "expected duplicate transition diagnostic: {report:#}"
    );
}

#[test]
fn undeclared_transition_state_fails_closed() {
    let source = r#"
effect BrokenFile
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Ghost;

atom use_broken(x: i64)
    effects: [BrokenFile];
    requires: x > 0;
    ensures: result == x;
    body: {
        perform BrokenFile.open;
        x
    }
"#;
    let (code, report) = run_verify_json(source);
    assert_eq!(
        code,
        Some(1),
        "undeclared transition state must fail closed: {report:#}"
    );
    assert_eq!(report["status"], "failed", "{report:#}");
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["message"]
                .as_str()
                .unwrap_or("")
                .contains("undeclared state")),
        "expected undeclared state diagnostic: {report:#}"
    );
}
