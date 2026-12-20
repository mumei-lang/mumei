//! CLI producer coverage for semantic/checking-mode evidence-generation metadata.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const INC_SMALL: &str = r#"
atom inc_small(x: i64) -> i64
requires: x >= 0 && x < 10;
ensures: result == x + 1;
body: x + 1;
"#;

fn fixture_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_evidence_generation_cli_{}_{}",
        name,
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale fixture dir");
    }
    std::fs::create_dir_all(&dir).expect("create fixture dir");
    dir
}

fn write_source(dir: &Path, source: &str) -> PathBuf {
    let path = dir.join("main.mm");
    std::fs::write(&path, source).expect("write source");
    path
}

fn certificate_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).expect("read certificate"))
        .expect("parse certificate")
}

#[test]
fn build_emit_proof_cert_records_default_generation_metadata() {
    let dir = fixture_dir("build_default");
    let source = write_source(&dir, INC_SMALL);
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(dir.join("out"))
        .arg("--emit")
        .arg("proof-cert")
        .current_dir(&dir)
        .output()
        .expect("run mumei build --emit proof-cert");
    assert!(
        output.status.success(),
        "build failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let cert = certificate_json(&dir.join("out.proof-cert.json"));
    let metadata = &cert["atoms"][0]["evidence_generation"];
    assert_eq!(metadata["schema"], "mumei.evidence-generation/v1");
    assert_eq!(metadata["semantic_model"]["integer_encoding"], "int");
    assert_eq!(metadata["semantic_model"]["f64_model"], "exact_rational");
    assert_eq!(
        metadata["additional_checks"]["fixed_width_overflow_check"],
        false
    );
    assert_eq!(metadata["assurance_checks"]["vacuity_check"], false);
    assert_eq!(metadata["execution_envelope"]["status"], "deferred");
}

#[test]
fn import_reused_atoms_omit_generation_metadata_in_verify_build_and_publish() {
    let dir = fixture_dir("import_reuse");
    std::fs::write(dir.join("dep.mm"), INC_SMALL).expect("write dependency");
    std::fs::write(
        dir.join("main.mm"),
        format!("import \"dep\" as dep;\n\n{INC_SMALL}"),
    )
    .expect("write main source");

    let dep_output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg("dep.proof.json")
        .arg("dep.mm")
        .current_dir(&dir)
        .output()
        .expect("certify dependency");
    assert!(
        dep_output.status.success(),
        "dependency certification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&dep_output.stdout),
        String::from_utf8_lossy(&dep_output.stderr)
    );

    let verify_output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg("main.verify.proof.json")
        .arg("main.mm")
        .current_dir(&dir)
        .output()
        .expect("verify import-reused atom");
    assert!(
        verify_output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&verify_output.stdout),
        String::from_utf8_lossy(&verify_output.stderr)
    );
    let verify_cert = certificate_json(&dir.join("main.verify.proof.json"));
    assert_eq!(verify_cert["atoms"][0]["verification_reuse"], "import");
    assert!(
        verify_cert["atoms"][0].get("evidence_generation").is_none(),
        "verify must not relabel import-reused evidence: {}",
        verify_cert["atoms"][0]
    );

    let build_output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("build")
        .arg("main.mm")
        .arg("-o")
        .arg("out")
        .arg("--emit")
        .arg("proof-cert")
        .current_dir(&dir)
        .output()
        .expect("build import-reused atom");
    assert!(
        build_output.status.success(),
        "build failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build_output.stdout),
        String::from_utf8_lossy(&build_output.stderr)
    );
    let build_cert = certificate_json(&dir.join("out.proof-cert.json"));
    assert_eq!(build_cert["atoms"][0]["verification_reuse"], "import");
    assert!(
        build_cert["atoms"][0].get("evidence_generation").is_none(),
        "build must not relabel import-reused evidence: {}",
        build_cert["atoms"][0]
    );

    std::fs::write(
        dir.join("mumei.toml"),
        "[package]\nname = \"evidence-import-reuse\"\nversion = \"0.1.0\"\n",
    )
    .expect("write manifest");
    let home = dir.join("home");
    let publish_output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("publish")
        .arg("--proof-only")
        .current_dir(&dir)
        .env("HOME", &home)
        .output()
        .expect("publish import-reused atom");
    assert!(
        publish_output.status.success(),
        "publish failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&publish_output.stdout),
        String::from_utf8_lossy(&publish_output.stderr)
    );
    let publish_cert = certificate_json(
        &home.join(".mumei/packages/evidence-import-reuse/0.1.0/proof_certificate.json"),
    );
    assert_eq!(publish_cert["atoms"][0]["verification_reuse"], "import");
    assert!(
        publish_cert["atoms"][0]
            .get("evidence_generation")
            .is_none(),
        "publish must not relabel import-reused evidence: {}",
        publish_cert["atoms"][0]
    );
}

#[test]
fn build_with_verification_disabled_does_not_invent_generation_metadata() {
    let dir = fixture_dir("build_verify_disabled");
    let source = write_source(&dir, INC_SMALL);
    std::fs::write(
        dir.join("mumei.toml"),
        "[package]\nname = \"evidence-verify-disabled\"\nversion = \"0.1.0\"\n\n[build]\nverify = false\n",
    )
    .expect("write manifest");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(dir.join("out"))
        .arg("--emit")
        .arg("proof-cert")
        .current_dir(&dir)
        .output()
        .expect("run build with verification disabled");
    assert!(
        output.status.success(),
        "build failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let cert = certificate_json(&dir.join("out.proof-cert.json"));
    assert!(
        cert["atoms"][0].get("evidence_generation").is_none(),
        "verification-disabled builds must leave generation evidence unknown: {}",
        cert["atoms"][0]
    );
    assert_eq!(cert["atoms"][0]["status"], "skipped");
    assert_eq!(cert["atoms"][0]["z3_check_result"], "skipped");
    assert_eq!(cert["atoms"][0]["acceptance_path"], "not_accepted");
}
