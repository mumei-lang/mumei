use std::path::Path;
use std::process::Command;

pub fn bundle_for(module: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let root = tempfile::tempdir().expect("create std proof fixture");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("std/{module}.mm"));
    let cert = root.path().join("module.proof.json");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(root.path())
        .env_remove("MUMEI_PROOF_BUNDLE")
        .args(["verify", "--proof-cert", "--output"])
        .arg(&cert)
        .arg(source)
        .output()
        .expect("certify std dependency");
    assert!(
        output.status.success(),
        "failed to certify std/{module}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let cert: serde_json::Value =
        serde_json::from_slice(&std::fs::read(cert).unwrap()).expect("read std proof certificate");
    let bundle_path = root.path().join("bundle.json");
    let bundle = serde_json::json!({
        "bundle_version": "1.1",
        "generated_at": cert["timestamp"],
        "modules": { format!("std/{module}"): cert },
    });
    std::fs::write(&bundle_path, serde_json::to_vec(&bundle).unwrap()).expect("write proof bundle");
    (root, bundle_path)
}
