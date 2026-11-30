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
