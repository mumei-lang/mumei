use std::path::PathBuf;
use std::process::{Command, Output};

const ALLPOS: &str = r#"
atom allpos(arr: [i64], n: i64) -> i64
requires: n >= 1 && len(arr) >= n;
ensures: result >= 0 && result <= 1 && (result == 1 => forall(k, 0, n, arr[k] > 0));
body: {
    let all = 1;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && all >= 0 && all <= 1 && (all == 1 => forall(k, 0, i, arr[k] > 0))
    decreases: n - i
    {
        if arr[i] > 0 { all = all } else { all = 0 };
        i = i + 1;
    };
    all
};
"#;

const FOLD_ALL_GTE: &str = r#"
atom fold_all_gte(arr: [i64], n: i64, threshold: i64)
requires: n >= 0 && len(arr) >= n;
ensures: result >= 0 && result <= 1 && (result == 1 => forall(k, 0, n, arr[k] >= threshold)) && (result == 0 => exists(k, 0, n, arr[k] < threshold));
max_unroll: 5;
body: {
    let all = 1;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && all >= 0 && all <= 1 && (all == 1 => forall(k, 0, i, arr[k] >= threshold)) && (all == 0 => exists(k, 0, i, arr[k] < threshold))
    decreases: n - i
    {
        if arr[i] >= threshold { all = all } else { all = 0 };
        i = i + 1;
    };
    all
};
"#;

struct Run {
    dir: PathBuf,
    output: Output,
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

fn verify(name: &str, source: &str) -> Run {
    let dir = std::env::temp_dir().join(format!(
        "mumei_quantified_callee_ensures_{}_{}_{}",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(dir.join("reports")).expect("create fixture directory");
    let fixture = dir.join("main.mm");
    std::fs::write(&fixture, source).expect("write fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--report-dir")
        .arg(dir.join("reports"))
        .arg(&fixture)
        .current_dir(&dir)
        .output()
        .expect("run mumei verify");
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Run { dir, output, text }
}

fn assert_verified(run: &Run, atom: &str) {
    assert_eq!(run.code(), Some(0), "expected verified:\n{}", run.text);
    assert!(
        run.text.contains(&format!("'{atom}': verified")),
        "expected '{atom}' to verify:\n{}",
        run.text
    );
}

fn assert_rejected(run: &Run) {
    assert_eq!(run.code(), Some(1), "expected rejected:\n{}", run.text);
}

#[test]
fn quantified_ensures_proves_scalar_caller_postcondition() {
    let caller = r#"
atom user(arr: [i64], n: i64) -> i64
requires: n >= 1 && len(arr) >= n;
ensures: result == 1 => arr[0] > 0;
body: {
    allpos(arr, n)
};
"#;
    let run = verify("scalar_caller", &format!("{ALLPOS}\n{caller}"));
    assert_verified(&run, "user");
}

#[test]
fn quantified_ensures_proves_quantified_and_renamed_callers() {
    let quantified_caller = r#"
atom user(arr: [i64], n: i64) -> i64
requires: n >= 1 && len(arr) >= n;
ensures: result == 1 => forall(k, 0, n, arr[k] > 0);
body: {
    allpos(arr, n)
};
"#;
    let quantified = verify(
        "quantified_caller",
        &format!("{ALLPOS}\n{quantified_caller}"),
    );
    assert_verified(&quantified, "user");

    let renamed_caller = r#"
atom user2(a: [i64], m: i64) -> i64
requires: m >= 1 && len(a) >= m;
ensures: result == 1 => a[0] > 0;
body: {
    allpos(a, m)
};
"#;
    let renamed = verify("renamed_caller", &format!("{ALLPOS}\n{renamed_caller}"));
    assert_verified(&renamed, "user2");
}

#[test]
fn quantified_ensures_does_not_prove_an_unrelated_caller_postcondition() {
    let caller = r#"
atom user(arr: [i64], n: i64) -> i64
requires: n >= 1 && len(arr) >= n;
ensures: result == 1 => arr[0] > 1;
body: {
    allpos(arr, n)
};
"#;
    let run = verify("stronger_postcondition", &format!("{ALLPOS}\n{caller}"));
    assert_rejected(&run);
}

#[test]
fn real_callee_array_store_still_havocs_caller_array() {
    let callee = r#"
atom clear_after_scan(arr: [i64], n: i64) -> i64
requires: n >= 1 && len(arr) >= n;
ensures: result == 0 && arr[0] == 0;
body: {
    let all = 1;
    let i = 0;
    while i < n
    invariant: i >= 0 && i <= n && all >= 0 && all <= 1 && (all == 1 => forall(k, 0, i, arr[k] > 0))
    decreases: n - i
    {
        if arr[i] > 0 { all = all } else { all = 0 };
        i = i + 1;
    };
    arr[0] = 0;
    all = 0;
    all
};
"#;
    let caller = r#"
atom user(arr: [i64], n: i64) -> i64
requires: n >= 1 && len(arr) >= n && arr[0] > 0;
ensures: result > 0;
body: {
    let cleared = clear_after_scan(arr, n);
    arr[0]
};
"#;
    let run = verify("real_store", &format!("{callee}\n{caller}"));
    assert_rejected(&run);
}

#[test]
fn fold_all_gte_quantified_ensures_proves_caller_postcondition() {
    let caller = r#"
atom user(arr: [i64], n: i64, threshold: i64) -> i64
requires: n >= 1 && len(arr) >= n;
ensures: result == 1 => arr[0] >= threshold;
body: {
    fold_all_gte(arr, n, threshold)
};
"#;
    let run = verify("fold_all_gte_caller", &format!("{FOLD_ALL_GTE}\n{caller}"));
    assert_verified(&run, "user");
}
