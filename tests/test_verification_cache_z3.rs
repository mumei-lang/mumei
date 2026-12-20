mod common;

use common::{
    assert_validator_rejects_vacuous_reports, OracleNonVacuityReport, OracleRequirements,
};
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Output};

const SOURCE: &str = r#"
atom cache_z3_version(x: i64) -> i64
requires: x >= 0;
ensures: result == x;
body: x;
"#;

fn run_verify(root: &Path, home: &Path, reports: &Path, input: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "--json", "--report-dir"])
        .arg(reports)
        .arg(input)
        .current_dir(root)
        .env("HOME", home)
        .env_remove("MUMEI_PROOF_BUNDLE")
        .env_remove("MUMEI_SOLVER_CACHE_SCOPE")
        .env_remove("CARGO_MANIFEST_DIR")
        .output()
        .expect("run mumei verify")
}

fn read_cache(root: &Path) -> Value {
    let path = root.join(".mumei/cache/verification_cache.json");
    serde_json::from_slice(&std::fs::read(path).expect("read verification cache"))
        .expect("parse verification cache")
}

fn read_report(reports: &Path) -> Value {
    serde_json::from_slice(
        &std::fs::read(reports.join("report.json")).expect("read verification report"),
    )
    .expect("parse verification report")
}

fn assert_success(output: &Output, what: &str) {
    assert!(
        output.status.success(),
        "{what} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn verification_cache_reuse_requires_the_linked_z3_version() {
    let fixture = tempfile::tempdir().expect("create isolated project directory");
    let root = fixture.path();
    let home = root.join("home");
    let reports = root.join("reports");
    std::fs::create_dir_all(&home).expect("create isolated HOME");
    std::fs::create_dir_all(&reports).expect("create report directory");
    let input = root.join("cache.mm");
    std::fs::write(&input, SOURCE).expect("write source");
    let linked_z3_version = mumei_core::verification::linked_z3_version_string();

    let first = run_verify(root, &home, &reports, &input);
    assert_success(&first, "initial verification");
    assert_ne!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)"),
        "cold verification must not report a cache hit"
    );
    let mut cache = read_cache(root);
    assert_eq!(
        cache["cache_z3_version"]["z3_version"].as_str(),
        Some(linked_z3_version.as_str()),
        "new cache entries record the linked Z3 version"
    );

    let second = run_verify(root, &home, &reports, &input);
    assert_success(&second, "verification using the matching cache entry");
    assert_eq!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)")
    );

    cache["cache_z3_version"]["z3_version"] = json!("1.2.3.0");
    std::fs::write(
        root.join(".mumei/cache/verification_cache.json"),
        serde_json::to_vec_pretty(&cache).expect("serialize mismatched cache"),
    )
    .expect("write mismatched cache");
    let mismatched = run_verify(root, &home, &reports, &input);
    assert_success(&mismatched, "verification after a Z3 mismatch");
    assert_ne!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)"),
        "a cache entry from another Z3 must be re-verified"
    );
    assert_eq!(
        read_cache(root)["cache_z3_version"]["z3_version"].as_str(),
        Some(linked_z3_version.as_str())
    );

    let mut legacy_cache = read_cache(root);
    legacy_cache["cache_z3_version"]
        .as_object_mut()
        .expect("cache entry is an object")
        .remove("z3_version");
    std::fs::write(
        root.join(".mumei/cache/verification_cache.json"),
        serde_json::to_vec_pretty(&legacy_cache).expect("serialize legacy cache"),
    )
    .expect("write legacy cache");
    let legacy = run_verify(root, &home, &reports, &input);
    assert_success(&legacy, "verification after a legacy cache entry");
    assert_ne!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)"),
        "a legacy cache entry without a Z3 version must be re-verified"
    );
    assert_eq!(
        read_cache(root)["cache_z3_version"]["z3_version"].as_str(),
        Some(linked_z3_version.as_str())
    );
}

const INVALID_SOURCE: &str = r#"
atom cache_z3_version(x: i64) -> i64
requires: x >= 0;
ensures: result == x + 1;
body: x;
"#;

#[test]
fn verification_cache_oracle_non_vacuity_and_controls() {
    assert_validator_rejects_vacuous_reports();

    let fixture = tempfile::tempdir().expect("create isolated project directory");
    let root = fixture.path();
    let home = root.join("home");
    let reports = root.join("reports");
    std::fs::create_dir_all(&home).expect("create isolated HOME");
    std::fs::create_dir_all(&reports).expect("create report directory");
    let input = root.join("cache.mm");
    std::fs::write(&input, SOURCE).expect("write positive source");
    let linked_z3_version = mumei_core::verification::linked_z3_version_string();

    let mut comparisons = 0u64;
    let mut cache_hits = 0u64;
    let mut cache_invalidations = 0u64;
    let mut positive_controls_fired = 0u64;
    let mut negative_controls_rejected = 0u64;

    // 1. Cold run on known-positive control.
    let cold = run_verify(root, &home, &reports, &input);
    assert_success(&cold, "cold positive verification");
    assert_ne!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)"),
        "cold run must solve rather than hit cache"
    );
    comparisons += 1;
    positive_controls_fired += 1;

    // 2. Warm run on unchanged positive control -> cache hit.
    let warm = run_verify(root, &home, &reports, &input);
    assert_success(&warm, "warm positive verification");
    assert_eq!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)"),
        "unchanged input must hit verification cache"
    );
    comparisons += 1;
    cache_hits += 1;
    positive_controls_fired += 1;

    // 3. Z3 version mismatch -> invalidation.
    let mut cache = read_cache(root);
    cache["cache_z3_version"]["z3_version"] = json!("1.2.3.0");
    std::fs::write(
        root.join(".mumei/cache/verification_cache.json"),
        serde_json::to_vec_pretty(&cache).expect("serialize mismatched cache"),
    )
    .expect("write mismatched cache");
    let mismatched = run_verify(root, &home, &reports, &input);
    assert_success(&mismatched, "verification after Z3 mismatch");
    assert_ne!(
        read_report(&reports)["reason"].as_str(),
        Some("Verified (cached, unchanged)"),
        "mismatched Z3 version must invalidate cache"
    );
    assert_eq!(
        read_cache(root)["cache_z3_version"]["z3_version"].as_str(),
        Some(linked_z3_version.as_str())
    );
    comparisons += 1;
    cache_invalidations += 1;

    // 4. Negative control: mutate contract after cache warm -> invalidation + rejection.
    let report_file = reports.join("report.json");
    if report_file.exists() {
        std::fs::remove_file(&report_file).expect("clear stale report before negative control");
    }
    std::fs::write(&input, INVALID_SOURCE).expect("write negative control source");
    let negative = run_verify(root, &home, &reports, &input);
    assert!(
        !negative.status.success(),
        "negative control must be rejected even after warm cache"
    );
    let neg_stdout = String::from_utf8_lossy(&negative.stdout);
    let neg_json_start = neg_stdout
        .find('{')
        .unwrap_or_else(|| panic!("expected JSON payload from negative control:\n{neg_stdout}"));
    let neg_payload: Value = serde_json::from_str(&neg_stdout[neg_json_start..])
        .unwrap_or_else(|e| panic!("invalid negative control JSON: {e}\n{neg_stdout}"));
    assert_eq!(
        neg_payload["status"], "failed",
        "negative control must fail verification:\n{neg_stdout}"
    );
    if report_file.exists() {
        assert_ne!(
            read_report(&reports)["reason"].as_str(),
            Some("Verified (cached, unchanged)"),
            "mutated contract must invalidate cached positive verdict"
        );
    }
    comparisons += 1;
    cache_invalidations += 1;
    negative_controls_rejected += 1;

    let report = OracleNonVacuityReport {
        oracle_name: "verification_cache_z3",
        comparisons,
        cache_hits,
        cache_invalidations,
        positive_controls_fired,
        negative_controls_rejected,
        not_covered: &[
            "multi_file_transitive_callee_invalidation",
            "concurrent_cache_file_contention",
            "proof_store_remote_sharing",
            "lean_escalation_lane",
        ],
    };
    let summary = report.assert_non_vacuous(&OracleRequirements::cache_oracle());
    assert!(summary.contains("verification_cache_z3:"));
    assert!(summary.contains("not_covered=["));
}
