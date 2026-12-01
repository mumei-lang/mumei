use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

fn certify(source: &Path, cwd: &Path, home: &Path, certificate: &Path, reports: &Path) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args([
            "verify",
            "--proof-cert",
            "--output",
            certificate.to_str().expect("certificate path is UTF-8"),
            "--report-dir",
            reports.to_str().expect("report path is UTF-8"),
        ])
        .arg(source)
        .current_dir(cwd)
        .env("HOME", home)
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_STD_PATH")
        .env_remove("MUMEI_PROOF_BUNDLE")
        .output()
        .expect("run mumei verify");
    assert!(
        output.status.success(),
        "certificate generation failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&fs::read(certificate).expect("read certificate"))
        .expect("parse certificate")
}

fn proof_hashes(certificate: &Value) -> BTreeMap<String, String> {
    certificate["atoms"]
        .as_array()
        .expect("certificate atoms array")
        .iter()
        .map(|atom| {
            (
                atom["name"].as_str().expect("atom name").to_string(),
                atom["proof_hash"]
                    .as_str()
                    .expect("atom proof hash")
                    .to_string(),
            )
        })
        .collect()
}

#[test]
fn proof_hashes_are_independent_of_the_verifier_working_directory() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bitvec_backward_compat.mm");
    let empty_source_dir = tempfile::tempdir().expect("create empty-cwd fixture directory");
    let root_source_dir = tempfile::tempdir().expect("create repo-root fixture directory");
    let empty_cwd = tempfile::tempdir().expect("create empty working directory");
    let empty_home = tempfile::tempdir().expect("create isolated empty-cwd home");
    let root_home = tempfile::tempdir().expect("create isolated repo-root home");

    let empty_source = empty_source_dir.path().join("bitvec_backward_compat.mm");
    let root_source = root_source_dir.path().join("bitvec_backward_compat.mm");
    fs::copy(&fixture, &empty_source).expect("copy fixture for empty-cwd run");
    fs::copy(&fixture, &root_source).expect("copy fixture for repo-root run");

    let empty_reports = empty_source_dir.path().join("reports");
    let root_reports = root_source_dir.path().join("reports");
    fs::create_dir(&empty_reports).expect("create empty-cwd report directory");
    fs::create_dir(&root_reports).expect("create repo-root report directory");

    let empty_certificate = empty_source_dir.path().join("cert.json");
    let root_certificate = root_source_dir.path().join("cert.json");
    let empty_result = certify(
        &empty_source,
        empty_cwd.path(),
        empty_home.path(),
        &empty_certificate,
        &empty_reports,
    );
    let root_result = certify(
        &root_source,
        Path::new(env!("CARGO_MANIFEST_DIR")),
        root_home.path(),
        &root_certificate,
        &root_reports,
    );
    let empty_hashes = proof_hashes(&empty_result);
    let root_hashes = proof_hashes(&root_result);

    assert!(!empty_hashes.is_empty(), "certificate must contain atoms");
    assert_eq!(
        empty_hashes.keys().collect::<Vec<_>>(),
        root_hashes.keys().collect::<Vec<_>>(),
        "atom sets differ"
    );
    for (name, hash) in &empty_hashes {
        assert_eq!(
            Some(hash),
            root_hashes.get(name),
            "proof hash for {name} depends on the working directory"
        );
    }
}
