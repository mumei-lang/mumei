//! P3-S2: body obligations use assert-then-assume continuation, so a
//! failure in one obligation no longer hides later failures, while the
//! atom verdict and the first surfaced error stay exactly as before.

use std::process::Command;

fn mumei_bin() -> String {
    std::env::var("CARGO_BIN_EXE_mumei").unwrap_or_else(|_| "target/debug/mumei".to_string())
}

#[test]
fn multiple_independent_obligation_failures_surface_count_note() {
    let dir = std::env::temp_dir().join(format!("p3s2-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("multi_fail.mm");
    std::fs::write(
        &path,
        "atom multi_fail(x: i64, y: i64) -> i64\n    requires: x > 0;\n    ensures: result >= 0;\n    body: {\n        let arr = [1, 2, 3];\n        let a = arr[x];\n        let b = arr[y];\n        a + b\n    };\n",
    )
    .unwrap();
    let output = Command::new(mumei_bin())
        .arg("verify")
        .arg(&path)
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    // verdict unchanged: still a hard rejection naming the first failure
    assert!(
        text.contains("Potential Out-of-Bounds"),
        "first failure must surface: {text}"
    );
    // continuation: the second failure was still checked and is reported
    assert!(
        text.contains("1 additional body obligation(s)"),
        "continuation note must report the later failure: {text}"
    );
    assert!(
        text.contains("0 passed, 1 failed"),
        "atom verdict must stay failed: {text}"
    );
}

#[test]
fn single_obligation_failure_shows_no_count_note() {
    let dir = std::env::temp_dir().join(format!("p3s2-single-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("one_fail.mm");
    std::fs::write(
        &path,
        "atom one_fail(x: i64) -> i64\n    requires: x > 0;\n    ensures: result >= 0;\n    body: {\n        let arr = [1, 2, 3];\n        arr[x]\n    };\n",
    )
    .unwrap();
    let output = Command::new(mumei_bin())
        .arg("verify")
        .arg(&path)
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("Potential Out-of-Bounds"), "{text}");
    assert!(
        !text.contains("additional body obligation"),
        "single failure must not note continuation: {text}"
    );
}
