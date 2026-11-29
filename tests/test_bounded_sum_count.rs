use std::{
    path::PathBuf,
    process::{Command, Output},
};

const SUM_LOOP: &str = r#"
atom sum_loop(arr: [i64], n: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: result == sum(k, 0, n, arr[k]);
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && acc == sum(k, 0, i, arr[k])
    decreases: n - i
    {
        acc = acc + arr[i];
        i = i + 1;
    };
    acc
};
"#;

const COUNT_LOOP: &str = r#"
atom count_gte(arr: [i64], n: i64, t: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: result == count(k, 0, n, arr[k] >= t);
body: {
    let c = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && c == count(k, 0, i, arr[k] >= t)
    decreases: n - i
    {
        if arr[i] >= t { c = c + 1 } else { c = c };
        i = i + 1;
    };
    c
};
"#;

const PY02_CONDITIONAL_SUM_LOOP: &str = r#"
atom overtime_minutes(daily: [i64], n: i64, threshold: i64) -> i64
requires: len(daily) == n && n >= 1;
ensures: result >= 0 && result == sum(k, 0, n, if daily[k] > threshold { daily[k] - threshold } else { 0 });
body: {
    let extra = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && extra >= 0 && extra == sum(k, 0, i, if daily[k] > threshold { daily[k] - threshold } else { 0 })
    decreases: n - i
    {
        extra = extra + (if daily[i] > threshold { daily[i] - threshold } else { 0 });
        i = i + 1;
    };
    extra
};
"#;

const SCALAR_CONDITIONAL_SUM: &str = r#"
atom count_as_sum(n: i64, threshold: i64) -> i64
requires: n >= 0;
ensures: result == sum(k, 0, n, if k > threshold { 1 } else { 0 });
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && acc == sum(k, 0, i, if k > threshold { 1 } else { 0 })
    decreases: n - i
    {
        acc = acc + (if i > threshold { 1 } else { 0 });
        i = i + 1;
    };
    acc
};
"#;

struct Run {
    dir: PathBuf,
    output: Output,
    report: serde_json::Value,
    text: String,
}

impl Run {
    fn code(&self) -> Option<i32> {
        self.output.status.code()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn verify(name: &str, source: &str, args: &[&str]) -> Run {
    let dir = std::env::temp_dir().join(format!(
        "mumei_bounded_sum_count_{}_{}_{}",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let report_dir = dir.join("reports");
    std::fs::create_dir_all(&report_dir).expect("create fixture directory");
    let fixture = dir.join("main.mm");
    std::fs::write(&fixture, source).expect("write Mumei fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--json")
        .arg("--report-dir")
        .arg(&report_dir)
        .args(args)
        .arg(&fixture)
        .env_remove("MUMEI_VERIFICATION_TIMEOUT_MS")
        .current_dir(&dir)
        .output()
        .expect("run mumei verify");
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "parse verifier JSON report: {error}\n{}",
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

fn assert_verified(run: &Run, atom: &str) {
    assert_eq!(run.code(), Some(0), "expected verified:\n{}", run.text);
    assert_eq!(run.report["status"], "success", "{}", run.text);
    assert_eq!(run.report["atom"], atom, "{}", run.text);
}

fn assert_failed(run: &Run) {
    assert_eq!(run.code(), Some(1), "expected a failed atom:\n{}", run.text);
    assert!(
        run.report["status"] == "failed" || run.report["failed"].as_u64().unwrap_or(0) > 0,
        "expected a failed verdict in the report:\n{}",
        run.text
    );
    assert_eq!(
        run.report["verified"].as_u64().unwrap_or(0),
        0,
        "{}",
        run.text
    );
}

fn assert_unverifiable(run: &Run) {
    assert_eq!(run.code(), Some(3), "expected unverifiable:\n{}", run.text);
    assert_eq!(run.report["status"], "unverifiable", "{}", run.text);
}

fn assert_contains_unverifiable(run: &Run) {
    assert_eq!(
        run.code(),
        Some(3),
        "expected an unverifiable atom:\n{}",
        run.text
    );
    assert!(
        run.report["status"] == "unverifiable"
            || run.report["unverifiable"].as_u64().unwrap_or(0) > 0,
        "expected an unverifiable report status:\n{}",
        run.text
    );
}

#[test]
fn accumulating_loop_proves_exact_sum() {
    let run = verify("sum_loop", SUM_LOOP, &[]);
    assert_verified(&run, "sum_loop");
}

#[test]
fn incorrect_sum_postconditions_are_rejected() {
    let original = verify("sum_postcondition_original", SUM_LOOP, &[]);
    assert_verified(&original, "sum_loop");

    let incorrect = SUM_LOOP.replace(
        "result == sum(k, 0, n, arr[k])",
        "result == sum(k, 0, n, arr[k]) + 1",
    );
    let run = verify("sum_postcondition_plus_one", &incorrect, &[]);
    assert_failed(&run);

    let skipped_prefix = SUM_LOOP
        .replace("requires: n >= 0", "requires: n >= 1")
        .replace("let i = 0;", "let i = 1;")
        .replace("acc == sum(k, 0, i, arr[k])", "acc == sum(k, 1, i, arr[k])");
    let baseline = verify("sum_skipped_prefix_original", SUM_LOOP, &[]);
    assert_verified(&baseline, "sum_loop");
    let run = verify("sum_skipped_prefix", &skipped_prefix, &[]);
    assert_failed(&run);
}

#[test]
fn count_loop_proves_inclusive_predicate_and_rejects_strict_mutant() {
    let original = verify("count_gte_original", COUNT_LOOP, &[]);
    assert_verified(&original, "count_gte");

    let mutant = COUNT_LOOP.replace("if arr[i] >= t", "if arr[i] > t");
    let run = verify("count_gte_strict_mutant", &mutant, &[]);
    assert_failed(&run);
}

#[test]
fn py02_conditional_sum_proves_and_rejects_extra_initialization_mutant() {
    let original = verify("py02_conditional_sum", PY02_CONDITIONAL_SUM_LOOP, &[]);
    assert_verified(&original, "overtime_minutes");

    let mutant = PY02_CONDITIONAL_SUM_LOOP.replace("let extra = 0;", "let extra = 1;");
    let run = verify("py02_extra_initialization_mutant", &mutant, &[]);
    assert_failed(&run);
}

#[test]
fn scalar_conditional_sum_is_supported() {
    let run = verify("scalar_conditional_sum", SCALAR_CONDITIONAL_SUM, &[]);
    assert_verified(&run, "count_as_sum");
}

#[test]
fn empty_sum_range_is_zero() {
    let source = r#"
atom empty_sum() -> i64
requires: true;
ensures: result == 0 && sum(k, 3, 1, 7) == 0;
body: { 0 };
"#;
    let run = verify("empty_range", source, &[]);
    assert_verified(&run, "empty_sum");
}

#[test]
fn bitvec_sum_is_reported_unverifiable() {
    let run = verify("bitvec_sum", SUM_LOOP, &["--bitvec-i64"]);
    assert_unverifiable(&run);
}

#[test]
fn fold_binder_dependent_calls_and_enclosing_binder_bodies_are_unverifiable() {
    let dependent_call = r#"
atom ident(x: i64) -> i64
requires: true;
ensures: result == x;
body: x;

atom dependent(arr: [i64], n: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: result == sum(k, 0, n, ident(arr[k]));
body: 0;
"#;
    let run = verify("fold_dependent_call", dependent_call, &[]);
    assert_contains_unverifiable(&run);

    let enclosing_binder = r#"
atom enclosing(arr: [i64], n: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: forall(j, 0, n, sum(k, 0, n, arr[k] * j) >= 0);
body: 0;
"#;
    let run = verify("fold_enclosing_binder", enclosing_binder, &[]);
    assert_unverifiable(&run);
}

#[test]
fn sum_postcondition_propagates_to_caller() {
    let source = r#"
atom sum_array(arr: [i64], n: i64) -> i64
requires: n >= 0 && len(arr) >= n;
ensures: result == sum(k, 0, n, arr[k]);
body: {
    let acc = 0;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && acc == sum(k, 0, i, arr[k])
    decreases: n - i
    {
        acc = acc + arr[i];
        i = i + 1;
    };
    acc
};

atom first_element(arr: [i64], n: i64) -> i64
requires: n == 1 && len(arr) >= n;
ensures: result == arr[0];
body: {
    sum_array(arr, n)
};
"#;
    let run = verify("caller_propagation", source, &[]);
    assert_verified(&run, "first_element");
}

#[test]
fn accumulating_sum_is_not_vacuous() {
    let run = verify("sum_loop_vacuity", SUM_LOOP, &["--enable-vacuity-check"]);
    assert_verified(&run, "sum_loop");
    assert!(
        !run.text.contains("Specification is vacuous"),
        "unexpected vacuity result:\n{}",
        run.text
    );
}
