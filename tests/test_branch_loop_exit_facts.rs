use serde_json::Value;
use std::process::{Command, Output};

struct Run {
    dir: std::path::PathBuf,
    output: Output,
    report: Value,
    text: String,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn verify(source: &str) -> Run {
    let dir = std::env::temp_dir().join(format!(
        "mumei_branch_loop_exit_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("create isolated HOME");
    let fixture = dir.join("main.mm");
    std::fs::write(&fixture, source).expect("write fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--json")
        .arg("--report-dir")
        .arg(&dir)
        .arg(&fixture)
        .current_dir(&dir)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_STD_PATH")
        .env_remove("MUMEI_PROOF_BUNDLE")
        .output()
        .expect("run mumei verify");
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "parse verify JSON: {error}\n{}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Run {
        dir,
        output,
        report,
        text,
    }
}

fn assert_postcondition_failure(run: &Run) {
    assert!(
        !run.output.status.success(),
        "expected postcondition failure:\n{}",
        run.text
    );
    assert_eq!(
        run.report["failure_type"], "postcondition_violated",
        "{}",
        run.text
    );
}

const EMPTY_ELSE_WRONG: &str = r#"
atom f(n: i64) -> i64
requires: n >= 0;
ensures: (n == 0 => result == 0 - 1);
body: {
    if n == 0 { 0 }
    else {
        let i = 1;
        while i < n
        invariant: i >= 1 && i <= n
        decreases: n - i
        {
            i = i + 1;
        };
        0
    }
};
"#;

#[test]
fn loop_exit_facts_do_not_make_the_else_branch_vacuous() {
    let run = verify(EMPTY_ELSE_WRONG);
    assert_postcondition_failure(&run);
}

#[test]
fn correct_empty_else_result_verifies() {
    let corrected = EMPTY_ELSE_WRONG.replace("if n == 0 { 0 }", "if n == 0 { 0 - 1 }");
    let run = verify(&corrected);
    assert!(
        run.output.status.success(),
        "expected corrected implementation to verify:\n{}",
        run.text
    );
    assert_eq!(run.report["status"], "success", "{}", run.text);
}

#[test]
fn loop_exit_facts_do_not_make_the_then_sibling_vacuous() {
    let run = verify(
        r#"
atom f(n: i64) -> i64
requires: n >= 0;
ensures: (n == 0 => result == 0 - 1);
body: {
    if n > 0 {
        let i = 1;
        while i < n
        invariant: i >= 1 && i <= n
        decreases: n - i
        {
            i = i + 1;
        };
        0
    } else { 0 }
};
"#,
    );
    assert_postcondition_failure(&run);
}

#[test]
fn loop_exit_facts_still_prove_a_reachable_else_branch_result() {
    let run = verify(
        r#"
atom f(n: i64) -> i64
requires: n >= 0;
ensures: (n > 0 => result == n);
body: {
    if n == 0 { 0 }
    else {
        let i = 0;
        while i < n
        invariant: i >= 0 && i <= n
        decreases: n - i
        {
            i = i + 1;
        };
        i
    }
};
"#,
    );
    assert!(
        run.output.status.success(),
        "expected loop exit facts to verify the postcondition:\n{}",
        run.text
    );
    assert_eq!(run.report["status"], "success", "{}", run.text);
}

#[test]
fn repeated_loop_condition_translation_uses_the_invariant_for_call_preconditions() {
    let run = verify(
        r#"
atom nonneg(x: i64) -> i64
requires: x >= 0;
ensures: result >= 0;
body: x;

atom f() -> i64
requires: true;
ensures: result == 0;
body: {
    let i = 0;
    while nonneg(i) >= 0 && i < 1
    invariant: i >= 0
    decreases: 1 - i
    {
        i = i + 1;
    };
    0
};
"#,
    );
    assert!(
        run.output.status.success(),
        "expected invariant-backed call precondition to verify:\n{}",
        run.text
    );
    assert_eq!(run.report["status"], "success", "{}", run.text);
}

#[test]
fn repeated_loop_condition_translation_rejects_call_preconditions_not_in_the_invariant() {
    let run = verify(
        r#"
atom nonneg(x: i64) -> i64
requires: x >= 0;
ensures: result >= 0;
body: x;

atom f() -> i64
requires: true;
ensures: result == 0;
body: {
    let i = 0;
    while nonneg(i) >= 0 && i < 1
    invariant: i >= -1
    decreases: 1 - i
    {
        i = i + 1;
    };
    0
};
"#,
    );
    assert!(
        !run.output.status.success(),
        "expected call precondition outside the invariant to reject:\n{}",
        run.text
    );
    assert!(
        run.text
            .contains("Call to 'nonneg': precondition (requires) not satisfied"),
        "expected the repeated condition call precondition diagnostic:\n{}",
        run.text
    );
}
