//! Phase A append-only execution log (issue #1556): verify executions chain
//! into `.mumei/execution-log.jsonl` and `execution-log verify-chain`
//! recomputes the links.

use serde_json::Value;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const PASSING: &str = r#"
atom a(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= x;
    body: x + 1;
"#;

const PASSING_OTHER: &str = r#"
atom b(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;
"#;

fn fixture_dir(tag: &str) -> std::path::PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("mumei_xlog_{tag}_{}_{}", std::process::id(), nonce));
    std::fs::create_dir_all(&dir).expect("create fixture directory");
    dir
}

fn run(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run mumei")
}

fn write_and_verify(dir: &std::path::Path, name: &str, source: &str) {
    std::fs::write(dir.join(name), source).expect("write fixture");
    let output = run(dir, &["verify", name, "--json"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\""),
        "verification did not produce a verdict: {stdout}"
    );
}

/// Two verify executions append two chained entries and the chain verifies.
#[test]
fn verify_executions_append_chained_entries() {
    let dir = fixture_dir("chain");
    write_and_verify(&dir, "one.mm", PASSING);
    write_and_verify(&dir, "two.mm", PASSING_OTHER);
    let log = dir.join(".mumei").join("execution-log.jsonl");
    let content = std::fs::read_to_string(&log).expect("execution log exists");
    let entries: Vec<Value> = content
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("entry parses"))
        .collect();
    assert_eq!(entries.len(), 2, "expected one entry per execution");
    assert_eq!(entries[0]["schema"], "mumei.execution-log-entry/v1");
    assert_eq!(entries[0]["prev_chain_digest"], "genesis");
    let expected_verifier_build = format!(
        "mumei {}+policy{}+z3-{}",
        env!("CARGO_PKG_VERSION"),
        mumei_core::resolver::VERIFIER_POLICY_VERSION,
        mumei_core::verification::linked_z3_version_string()
    );
    assert_eq!(
        entries[0]["verifier_build"].as_str(),
        Some(expected_verifier_build.as_str())
    );
    assert_eq!(
        entries[1]["prev_chain_digest"], entries[0]["chain_digest"],
        "second entry must link the first"
    );
    assert_ne!(
        entries[0]["input_digest"], entries[1]["input_digest"],
        "different inputs must digest differently"
    );
    let check = run(&dir, &["execution-log", "verify-chain", "--json"]);
    assert!(check.status.success(), "chain must verify: {:?}", check);
    let stdout = String::from_utf8_lossy(&check.stdout);
    let report: Value = serde_json::from_str(&stdout).expect("chain report parses");
    assert_eq!(report["chain_valid"], true);
    assert_eq!(report["entry_count"], 2);
    assert!(
        report["witnessless_limit"]
            .as_str()
            .unwrap_or_default()
            .contains("witnessless"),
        "the witnessless limit must surface to consumers"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Removing the first execution breaks the chain and the check exits
/// nonzero.
#[test]
fn removed_execution_breaks_the_chain() {
    let dir = fixture_dir("tamper");
    write_and_verify(&dir, "one.mm", PASSING);
    write_and_verify(&dir, "two.mm", PASSING_OTHER);
    let log = dir.join(".mumei").join("execution-log.jsonl");
    let content = std::fs::read_to_string(&log).expect("execution log exists");
    let tampered: String = content.lines().skip(1).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::write(&log, tampered).expect("write tampered log");
    let check = run(&dir, &["execution-log", "verify-chain", "--json"]);
    assert!(!check.status.success(), "tampered chain must exit nonzero");
    let stdout = String::from_utf8_lossy(&check.stdout);
    let report: Value = serde_json::from_str(&stdout).expect("chain report parses");
    assert_eq!(report["chain_valid"], false);
    let _ = std::fs::remove_dir_all(dir);
}

/// `verify-chain` on a missing log file must fail rather than report an
/// empty valid chain.
#[test]
fn missing_log_fails_chain_check() {
    let dir = fixture_dir("missing");
    let check = run(&dir, &["execution-log", "verify-chain", "--json"]);
    assert!(!check.status.success(), "missing log must exit nonzero");
    let _ = std::fs::remove_dir_all(dir);
}

/// Verifying a source in a subdirectory records into the working
/// directory's log, so the default chain check sees it.
#[test]
fn subdirectory_source_logs_to_working_directory() {
    let dir = fixture_dir("subdir");
    let sub = dir.join("nested");
    std::fs::create_dir_all(&sub).expect("create nested dir");
    std::fs::write(sub.join("one.mm"), PASSING).expect("write fixture");
    let output = run(&dir, &["verify", "nested/one.mm", "--json"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\""),
        "verification must complete: {stdout}"
    );
    let log = dir.join(".mumei").join("execution-log.jsonl");
    assert!(log.exists(), "log must live in the working directory");
    assert!(
        !sub.join(".mumei").join("execution-log.jsonl").exists(),
        "log must not live next to the source"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The log append must never break verification itself, even when the log
/// location is unwritable.
#[test]
fn unwritable_log_location_does_not_affect_verification() {
    let dir = fixture_dir("unwritable");
    std::fs::write(dir.join("one.mm"), PASSING).expect("write fixture");
    // Block log creation with a non-directory occupant at .mumei.
    std::fs::write(dir.join(".mumei"), "occupied").expect("occupy .mumei path");
    let output = run(&dir, &["verify", "one.mm", "--json"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\""),
        "verification must complete despite the unwritable log: {stdout}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// Recompute the chain digests of a parsed log after mutating fields —
/// exactly what a consistent forger does. Returns the rewritten log text.
fn rechain(entries: &mut [Value]) -> String {
    let mut prev = "genesis".to_string();
    for entry in entries.iter_mut() {
        entry["prev_chain_digest"] = Value::String(prev.clone());
        let payload = serde_json::json!([
            entry["schema"],
            entry["prev_chain_digest"],
            entry["input_digest"],
            entry["verdict_digest"],
            entry["verifier_build"],
            entry["declared_at"],
        ]);
        let digest = sha256_hex(serde_json::to_vec(&payload).expect("payload serializes"));
        entry["chain_digest"] = Value::String(digest.clone());
        prev = digest;
    }
    entries
        .iter()
        .map(|entry| serde_json::to_string(entry).expect("entry serializes"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Honest chains record non-decreasing declared times.
#[test]
fn honest_chain_reports_consistent_declared_times() {
    let dir = fixture_dir("mono_ok");
    write_and_verify(&dir, "one.mm", PASSING);
    write_and_verify(&dir, "two.mm", PASSING_OTHER);
    let check = run(&dir, &["execution-log", "verify-chain", "--json"]);
    assert!(check.status.success(), "chain must verify: {:?}", check);
    let report: Value =
        serde_json::from_str(&String::from_utf8_lossy(&check.stdout)).expect("report parses");
    assert_eq!(report["time_monotonicity_valid"], true);
    assert_eq!(report["time_inversions"], 0);
    assert_eq!(report["time_unparseable"], 0);
    let entries = report["entries"].as_array().expect("entries array");
    assert_eq!(
        entries[0]["time_monotonic"],
        Value::Null,
        "first entry has no predecessor"
    );
    assert_eq!(entries[1]["time_monotonic"], true);
    let _ = std::fs::remove_dir_all(dir);
}

/// A consistently re-chained history with inverted declared times keeps
/// `chain_valid` (the hash chain cannot detect it — that is the witnessless
/// limit) but the monotonicity dimension must flag it. The two dimensions
/// are independent on purpose.
#[test]
fn inverted_declared_times_flagged_without_breaking_chain_validity() {
    let dir = fixture_dir("mono_inv");
    write_and_verify(&dir, "one.mm", PASSING);
    write_and_verify(&dir, "two.mm", PASSING_OTHER);
    let log = dir.join(".mumei").join("execution-log.jsonl");
    let content = std::fs::read_to_string(&log).expect("log exists");
    let mut entries: Vec<Value> = content
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("entry parses"))
        .collect();
    // Move the second entry's declared time before the first.
    entries[1]["declared_at"] = Value::String("2020-01-01T00:00:00Z".to_string());
    std::fs::write(&log, rechain(&mut entries)).expect("write rechained log");
    let check = run(&dir, &["execution-log", "verify-chain", "--json"]);
    assert!(
        check.status.success(),
        "hash-chain integrity still holds — the inversion is not a chain break: {:?}",
        check
    );
    let report: Value =
        serde_json::from_str(&String::from_utf8_lossy(&check.stdout)).expect("report parses");
    assert_eq!(
        report["chain_valid"], true,
        "hash chain is intact by construction"
    );
    assert_eq!(report["time_inversions"], 1);
    assert_eq!(report["time_monotonicity_valid"], false);
    let entries = report["entries"].as_array().expect("entries array");
    assert_eq!(entries[1]["time_monotonic"], false);
    let _ = std::fs::remove_dir_all(dir);
}

/// Unparseable timestamps are their own defect class: never counted as an
/// inversion, never ordering evidence.
#[test]
fn unparseable_declared_times_are_a_distinct_defect_class() {
    let dir = fixture_dir("mono_bad");
    write_and_verify(&dir, "one.mm", PASSING);
    write_and_verify(&dir, "two.mm", PASSING_OTHER);
    let log = dir.join(".mumei").join("execution-log.jsonl");
    let content = std::fs::read_to_string(&log).expect("log exists");
    let mut entries: Vec<Value> = content
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("entry parses"))
        .collect();
    entries[1]["declared_at"] = Value::String("not-a-timestamp".to_string());
    std::fs::write(&log, rechain(&mut entries)).expect("write rechained log");
    let check = run(&dir, &["execution-log", "verify-chain", "--json"]);
    let report: Value =
        serde_json::from_str(&String::from_utf8_lossy(&check.stdout)).expect("report parses");
    assert_eq!(
        report["time_inversions"], 0,
        "unparseable is never an inversion"
    );
    assert_eq!(report["time_unparseable"], 1);
    assert_eq!(report["time_monotonicity_valid"], false);
    let entries = report["entries"].as_array().expect("entries array");
    assert_eq!(entries[1]["time_monotonic"], Value::Null);
    let _ = std::fs::remove_dir_all(dir);
}
