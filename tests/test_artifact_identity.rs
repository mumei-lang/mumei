use mumei_core::proof_cert::{
    compare_loaded_certificate, load_certificate, refresh_certificate_integrity, save_certificate,
};
use serde_json::{json, Value};
use std::{path::Path, process::Command};

#[test]
fn regenerated_std_certificate_matches_loaded_evidence() {
    let root = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("std/contracts.mm");
    let mut paths = Vec::new();
    for name in ["loaded", "fresh"] {
        let dir = root.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("proof.json");
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("USERPROFILE", &dir)
            .env_remove("MUMEI_PROOF_BUNDLE")
            .env("MUMEI_QUERY_CACHE", "off")
            .args([
                "verify",
                "--json",
                "--proof-cert",
                "--output",
                "proof.json",
                "--report-dir",
                "reports",
                "--cache-scope",
                "global",
                "--disable-execution-log",
            ])
            .arg(&source)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        paths.push(path);
    }
    let fresh = load_certificate(&paths[1]).unwrap();
    assert!(fresh.atoms.len() > 1);
    let runtime = fresh.runtime_effective_configuration.as_ref().unwrap();
    assert!(runtime["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .all(|atom| atom["solver_execution"]["fresh_solver_invocation"] == true));
    compare_loaded_certificate(&paths[0], &fresh).unwrap();

    let fixture = root.path().join("fixture.json");
    let mut different_time = fresh.clone();
    different_time.timestamp = "2000-01-01T00:00:00Z".into();
    refresh_certificate_integrity(&mut different_time);
    save_certificate(&different_time, &fixture).unwrap();
    compare_loaded_certificate(&fixture, &fresh).unwrap();

    let reference = serde_json::to_value(&fresh).unwrap();
    let encoded = serde_json::to_string(&reference).unwrap();
    let duplicate = encoded.replacen(
        "\"producer_schema_revision\":",
        "\"producer_schema_revision\":null,\"producer_schema_revision\":",
        1,
    );
    assert_ne!(duplicate, encoded);
    let unknown = format!("{{\"unrecognized\":true,{}", &encoded[1..]);
    for invalid in [duplicate, unknown] {
        std::fs::write(&fixture, invalid).unwrap();
        assert_eq!(
            compare_loaded_certificate(&fixture, &fresh),
            Err("invalid certificate identity representation".into())
        );
    }

    for (pointer, replacement) in [
        ("/atoms/0/requires", json!("false")),
        ("/atoms/0/ensures", json!("false")),
        ("/atoms/0/body_expr", json!("changed")),
        ("/atoms/0/content_hash", json!("different")),
        ("/atoms/0/dependencies", json!(["changed"])),
        ("/atoms/0/dependency_hashes", json!({"changed": "digest"})),
        ("/atoms/0/assumed_clauses", json!(["requires: false"])),
        ("/atoms/0/proof_hash", json!("different")),
        ("/verifier_policy_version", json!(0)),
        ("/z3_version", json!("different")),
        (
            "/atoms",
            Value::Array(fresh.atoms.iter().skip(1).map(|a| json!(a)).collect()),
        ),
    ] {
        let mut changed = reference.clone();
        let (parent, field) = pointer.rsplit_once('/').unwrap();
        changed.pointer_mut(parent).unwrap()[field] = replacement;
        let mut changed = serde_json::from_value(changed).unwrap();
        refresh_certificate_integrity(&mut changed);
        save_certificate(&changed, &fixture).unwrap();
        assert_eq!(
            compare_loaded_certificate(&fixture, &fresh),
            Err("certificate evidence identity mismatch".into()),
            "{pointer}"
        );
    }
}
