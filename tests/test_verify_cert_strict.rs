use mumei_core::proof_cert::{
    check_certificate_hash, refresh_certificate_integrity, CertificateHashCheck, EscalationReason,
    LeanResultMetadata, ProofCertificate, ProofEncoding,
};
use mumei_core::verification;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SOURCE: &str = r#"
atom clamp_low(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= 0;
  body: x;
"#;

const DRIFTED_SOURCE: &str = r#"
atom clamp_low(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= 1;
  body: x;
"#;

const TRUSTED_SOURCE: &str = r#"
trusted atom trusted_top() -> i64
  requires: true;
  ensures: result == 7;
  body: 7;

struct TrustedBox { value: i64 }

impl TrustedBox {
  trusted atom get(self: TrustedBox) -> i64
    requires: true;
    ensures: result == self.value;
    body: self.value;
}
"#;

fn fixture_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_verify_cert_strict_{}_{}",
        name,
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale verify-cert fixture dir");
    }
    std::fs::create_dir_all(&dir).expect("create verify-cert fixture dir");
    dir
}

fn certify(source_path: &Path, cert_path: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(cert_path)
        .arg(source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        output.status.success(),
        "certificate generation failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn verify_cert(
    cert_path: &Path,
    source_path: &Path,
    allow_lean_verified: bool,
    strict: bool,
) -> Output {
    verify_cert_with_z3_match(cert_path, source_path, allow_lean_verified, strict, false)
}

fn verify_cert_with_z3_match(
    cert_path: &Path,
    source_path: &Path,
    allow_lean_verified: bool,
    strict: bool,
    require_z3_match: bool,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("verify-cert")
        .arg(cert_path)
        .arg(source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"));
    if allow_lean_verified {
        command.arg("--allow-lean-verified");
    }
    if strict {
        command.arg("--strict");
    }
    if require_z3_match {
        command.arg("--require-z3-match");
    }
    command.output().expect("run mumei verify-cert")
}

fn patch_z3_version(cert_path: &Path, z3_version: &str) {
    let raw = std::fs::read_to_string(cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    cert.z3_version = z3_version.to_string();
    refresh_certificate_integrity(&mut cert);
    assert_eq!(
        mumei_core::proof_cert::check_certificate_hash(&cert),
        mumei_core::proof_cert::CertificateHashCheck::Match
    );
    std::fs::write(
        cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write certificate");
}

fn patch_lean_verified(
    cert_path: &Path,
    axiom_audit: Option<&str>,
    kernel_axioms: Option<&[&str]>,
) {
    let raw = std::fs::read_to_string(cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    let atom = &mut cert.atoms[0];
    atom.z3_check_result = "lean_verified".to_string();
    atom.z3_result_class = "unknown".to_string();
    atom.translator_version = verification::LEAN_TRANSLATOR_VERSION.to_string();
    atom.bridge_lemma_hash = verification::LEAN_BRIDGE_LEMMA_HASH.to_string();
    atom.lean_result_metadata = Some(LeanResultMetadata {
        status: "lean_verified".to_string(),
        theorem_name: "clamp_low_spec".to_string(),
        translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
        bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
        proof_path: "Generated/Test.lean".to_string(),
        diagnostics: vec![],
        kernel_axioms: kernel_axioms
            .map(|axioms| axioms.iter().map(|axiom| (*axiom).to_string()).collect()),
        axiom_audit: axiom_audit.map(str::to_string),
        ..Default::default()
    });
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write patched certificate");
}

fn patch_escalated_rejected(cert_path: &Path) {
    let raw = std::fs::read_to_string(cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    let atom = &mut cert.atoms[0];
    atom.z3_check_result = "unknown".to_string();
    atom.z3_result_class = "unknown".to_string();
    atom.status = "unverified".to_string();
    atom.escalation_reason = Some(EscalationReason::NonlinearArithmetic);
    atom.translator_version = verification::LEAN_TRANSLATOR_VERSION.to_string();
    atom.bridge_lemma_hash = verification::LEAN_BRIDGE_LEMMA_HASH.to_string();
    atom.lean_result_metadata = Some(LeanResultMetadata {
        status: "lean_verified".to_string(),
        theorem_name: "clamp_low_spec".to_string(),
        translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
        bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
        proof_path: "Generated/Test.lean".to_string(),
        diagnostics: vec![],
        kernel_axioms: Some(vec!["sorryAx".to_string()]),
        axiom_audit: Some("passed".to_string()),
        ..Default::default()
    });
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write patched certificate");
}

#[test]
fn strict_accepts_a_certificate_that_still_matches_its_source() {
    let dir = fixture_dir("match");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);

    let output = verify_cert(&cert, &source, false, true);
    assert!(
        output.status.success(),
        "--strict should accept an up-to-date certificate\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn verify_cert_matching_z3_version_is_warning_free_with_or_without_requirement() {
    let dir = fixture_dir("z3_match");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);

    for require_z3_match in [false, true] {
        let output = verify_cert_with_z3_match(&cert, &source, false, false, require_z3_match);
        assert!(
            output.status.success(),
            "matching Z3 certificate should pass\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("certificate was produced with Z3"));
        assert!(!stderr.contains("certificate does not record a parseable Z3 version"));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn verify_cert_z3_mismatch_warns_by_default_and_fails_only_when_required() {
    let dir = fixture_dir("z3_mismatch");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);
    patch_z3_version(&cert, "1.2.3.0");
    let expected_warning = format!(
        "⚠️  certificate was produced with Z3 1.2.3.0 but this verifier links Z3 {}; verdicts on solver-sensitive obligations may differ",
        verification::linked_z3_version_string()
    );

    for strict in [false, true] {
        let output = verify_cert(&cert, &source, false, strict);
        assert!(
            output.status.success(),
            "a Z3 mismatch must not change default or --strict exit behavior\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(&expected_warning),
            "expected mismatch warning\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("All verified: true"));
    }

    let required = verify_cert_with_z3_match(&cert, &source, false, false, true);
    assert!(!required.status.success());
    assert!(
        String::from_utf8_lossy(&required.stderr).contains(&expected_warning),
        "expected mismatch warning\nstderr:\n{}",
        String::from_utf8_lossy(&required.stderr)
    );
    assert!(String::from_utf8_lossy(&required.stdout).contains("All verified: true"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn verify_cert_unparseable_z3_version_warns_and_fails_when_required() {
    let dir = fixture_dir("z3_unparseable");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);
    patch_z3_version(&cert, "");

    let output = verify_cert(&cert, &source, false, false);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("⚠️  certificate does not record a parseable Z3 version"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("All verified: true"));

    let required = verify_cert_with_z3_match(&cert, &source, false, false, true);
    assert!(!required.status.success());
    assert!(String::from_utf8_lossy(&required.stderr)
        .contains("⚠️  certificate does not record a parseable Z3 version"));
    assert!(String::from_utf8_lossy(&required.stdout).contains("All verified: true"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn trusted_top_level_and_impl_atoms_are_reported_without_strict_failure() {
    let dir = fixture_dir("trusted");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, TRUSTED_SOURCE).expect("write trusted source");
    certify(&source, &cert);

    let generated: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert).expect("read certificate"))
            .expect("parse certificate");
    for name in ["trusted_top", "TrustedBox::get"] {
        let atom = generated
            .atoms
            .iter()
            .find(|atom| atom.name == name)
            .unwrap_or_else(|| panic!("missing certificate entry for {name}"));
        assert_eq!(atom.z3_check_result, "skipped");
        assert_eq!(atom.status, "trusted");
    }

    let output = verify_cert(&cert, &source, false, true);
    assert!(
        output.status.success(),
        "--strict must accept trusted certificate entries\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("trusted_top: trusted (body not checked)"));
    assert!(stdout.contains("TrustedBox::get: trusted (body not checked)"));
    assert!(stdout.contains("2 trusted (body not checked)"));

    let output_dir = dir.join("claimbook");
    let claims = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("claims")
        .arg(&source)
        .arg("--cert")
        .arg(&cert)
        .arg("--format")
        .arg("json")
        .arg("--out-dir")
        .arg(&output_dir)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei claims");
    assert!(
        claims.status.success(),
        "claims failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&claims.stdout),
        String::from_utf8_lossy(&claims.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(
        &std::fs::read(output_dir.join("claimbook.json")).expect("read Claim Book"),
    )
    .expect("parse Claim Book");
    for name in ["trusted_top", "TrustedBox::get"] {
        let claim = report["claims"]
            .as_array()
            .expect("claims array")
            .iter()
            .find(|claim| claim["atom"] == name)
            .unwrap_or_else(|| panic!("missing Claim Book entry for {name}"));
        assert_eq!(claim["grade"], "G1");
        assert_eq!(claim["freshness"], "fresh");
    }
}

#[test]
fn strict_rejects_a_certificate_whose_source_drifted() {
    let dir = fixture_dir("drift");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);
    std::fs::write(&source, DRIFTED_SOURCE).expect("write drifted source");

    let lenient = verify_cert(&cert, &source, false, false);
    assert!(
        lenient.status.success(),
        "without --strict a drifted certificate stays a warning\nstdout:\n{}",
        String::from_utf8_lossy(&lenient.stdout)
    );

    let strict = verify_cert(&cert, &source, false, true);
    assert!(
        !strict.status.success(),
        "--strict should reject a drifted certificate\nstdout:\n{}",
        String::from_utf8_lossy(&strict.stdout)
    );
    let stderr = String::from_utf8_lossy(&strict.stderr);
    assert!(
        stderr.contains("--strict: certificate"),
        "expected a --strict rejection message, got:\n{stderr}"
    );
}

#[test]
fn strict_rejects_a_certificate_without_a_certificate_hash() {
    let dir = fixture_dir("nohash");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);

    let raw = std::fs::read_to_string(&cert).expect("read certificate");
    let mut parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse certificate");
    parsed["certificate_hash"] = serde_json::Value::String(String::new());
    std::fs::write(&cert, parsed.to_string()).expect("write hashless certificate");

    let lenient = verify_cert(&cert, &source, false, false);
    assert!(
        lenient.status.success(),
        "without --strict an absent certificate_hash stays a warning\nstdout:\n{}",
        String::from_utf8_lossy(&lenient.stdout)
    );
    assert!(
        String::from_utf8_lossy(&lenient.stdout).contains("All verified: false"),
        "an absent certificate_hash cannot support an all-verified result\nstdout:\n{}",
        String::from_utf8_lossy(&lenient.stdout)
    );

    let strict = verify_cert(&cert, &source, false, true);
    assert!(
        !strict.status.success(),
        "--strict should reject a certificate with no re-derivable hash\nstdout:\n{}",
        String::from_utf8_lossy(&strict.stdout)
    );
    assert!(
        String::from_utf8_lossy(&strict.stderr).contains("certificate_hash absent"),
        "expected the absent-hash reason in stderr"
    );
}

#[test]
fn cross_version_certificate_hash_mismatch_is_not_all_verified_and_strict_fails_closed() {
    let dir = fixture_dir("cross_version_hash_mismatch");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);

    let raw = std::fs::read_to_string(&cert).expect("read certificate");
    let mut parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse certificate");
    parsed["atoms"][0]["proof_hash"] = serde_json::Value::String("0".repeat(64));
    parsed["mumei_version"] = serde_json::Value::String("0.0.0-test-old".to_string());
    std::fs::write(&cert, parsed.to_string()).expect("write cross-version mismatched certificate");

    let lenient = verify_cert(&cert, &source, false, false);
    assert!(
        lenient.status.success(),
        "without --strict a cross-version hash mismatch remains a warning\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&lenient.stdout),
        String::from_utf8_lossy(&lenient.stderr)
    );
    let lenient_stdout = String::from_utf8_lossy(&lenient.stdout);
    assert!(
        lenient_stdout.contains("Serialization may differ across versions"),
        "expected the cross-version warning\nstdout:\n{lenient_stdout}"
    );
    assert!(
        lenient_stdout.contains("All verified: false"),
        "unestablished certificate integrity must not support all-verified\nstdout:\n{lenient_stdout}"
    );

    let strict = verify_cert(&cert, &source, false, true);
    assert!(
        !strict.status.success(),
        "--strict must fail closed when certificate integrity cannot be established\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&strict.stdout),
        String::from_utf8_lossy(&strict.stderr)
    );
    assert!(
        String::from_utf8_lossy(&strict.stderr)
            .contains("certificate_hash cannot be compared across mumei versions"),
        "expected the cross-version integrity reason in stderr:\n{}",
        String::from_utf8_lossy(&strict.stderr)
    );
}

#[test]
fn verify_cert_reports_rejected_audits_and_strict_requires_audit_metadata() {
    let dir = fixture_dir("axiom_audit");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);

    patch_lean_verified(&cert, Some("passed"), Some(&["sorryAx"]));
    let rejected = verify_cert(&cert, &source, true, false);
    assert!(
        !rejected.status.success(),
        "a disallowed kernel axiom must fail verification\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    let rejected_stdout = String::from_utf8_lossy(&rejected.stdout);
    assert!(rejected_stdout.contains("axiom_rejected"));
    assert!(rejected_stdout.contains("kernel_axioms: [\"sorryAx\"]"));
    assert!(rejected_stdout.contains("axiom_audit: rejected"));

    patch_lean_verified(&cert, None, None);
    let lenient = verify_cert(&cert, &source, true, false);
    assert!(
        lenient.status.success(),
        "legacy unaudited certificates remain accepted without --strict\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&lenient.stdout),
        String::from_utf8_lossy(&lenient.stderr)
    );
    assert!(String::from_utf8_lossy(&lenient.stdout).contains("axiom_audit: unaudited"));

    let strict = verify_cert(&cert, &source, true, true);
    assert!(
        !strict.status.success(),
        "--strict must reject accepted unaudited Lean certificates\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&strict.stdout),
        String::from_utf8_lossy(&strict.stderr)
    );
    assert!(String::from_utf8_lossy(&strict.stderr).contains("unaudited"));
}

#[test]
fn verify_cert_reports_escalated_rejected_audit_only_with_opt_in() {
    let dir = fixture_dir("escalated_axiom_audit");
    let source = dir.join("main.mm");
    let cert = dir.join("main.proof.json");
    std::fs::write(&source, SOURCE).expect("write source");
    certify(&source, &cert);
    patch_escalated_rejected(&cert);

    let rejected = verify_cert(&cert, &source, true, false);
    assert_eq!(
        rejected.status.code(),
        Some(1),
        "an opted-in rejected audit must exit 1\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    let rejected_stdout = String::from_utf8_lossy(&rejected.stdout);
    assert!(rejected_stdout.contains("clamp_low: axiom_rejected"));
    assert!(rejected_stdout.contains("kernel_axioms: [\"sorryAx\"]"));
    assert!(rejected_stdout.contains("axiom_audit: rejected"));

    let unproven = verify_cert(&cert, &source, false, false);
    let unproven_stdout = String::from_utf8_lossy(&unproven.stdout);
    assert!(unproven_stdout.contains("clamp_low: unproven"));
    assert!(!unproven_stdout.contains("clamp_low: axiom_rejected"));
    assert!(unproven_stdout.contains("kernel_axioms: [\"sorryAx\"]"));
    assert!(unproven_stdout.contains("axiom_audit: rejected"));
}

fn write_source(dir: &Path, name: &str, source: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, source).expect("write source fixture");
    path
}

fn patch_policy_version(cert_path: &Path, version: u32) {
    let raw = std::fs::read_to_string(cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    cert.verifier_policy_version = version;
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write certificate");
}

#[test]
fn generated_certificate_records_current_verifier_policy_version() {
    let dir = fixture_dir("policy_recorded");
    let source_path = write_source(&dir, "input.mm", SOURCE);
    let cert_path = dir.join("input.proof-cert.json");
    certify(&source_path, &cert_path);
    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    assert_eq!(
        cert.verifier_policy_version,
        mumei_core::resolver::VERIFIER_POLICY_VERSION,
        "generated certificates must record the producing verifier policy version"
    );
}

#[test]
fn generated_source_certificate_records_identity_and_integrity() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mm");
    let output = dir.path().join("source.proof.json");
    let std = dir.path().join("std");
    std::fs::write(&source, SOURCE).unwrap();
    let generate = || {
        certify(&source, &output);
        serde_json::from_slice::<ProofCertificate>(&std::fs::read(&output).unwrap()).unwrap()
    };
    let fallback = generate().std_tree_digest.unwrap();
    std::fs::create_dir(&std).unwrap();
    let std_file = std.join("sample.mm");
    std::fs::write(&std_file, SOURCE).unwrap();
    assert_eq!(
        generate().std_tree_digest.as_deref(),
        Some(fallback.as_str())
    );
    std::fs::write(std.join("prelude.mm"), "// Local prelude").unwrap();
    let original = generate();
    let identity = original.core_build_identity.as_ref().unwrap();
    assert!(!identity.build_profile.is_empty());
    assert!(identity
        .target_triple
        .as_ref()
        .is_some_and(|triple| !triple.is_empty()));
    if let Some(commit) = &identity.git_commit {
        assert!(matches!(commit.len(), 40 | 64) && commit.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    let digest = original.std_tree_digest.as_ref().unwrap();
    assert!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(digest, &fallback);
    assert_eq!(
        check_certificate_hash(&original),
        CertificateHashCheck::Match
    );
    assert_eq!(generate().std_tree_digest, original.std_tree_digest);
    std::fs::write(std_file, DRIFTED_SOURCE).unwrap();
    assert_ne!(generate().std_tree_digest, original.std_tree_digest);

    let mut bad_identity = original.clone();
    bad_identity
        .core_build_identity
        .as_mut()
        .unwrap()
        .build_profile = "other".to_owned();
    let mut bad_tree = original;
    bad_tree.std_tree_digest = Some("0".repeat(64));
    for cert in [bad_identity, bad_tree] {
        assert!(matches!(
            check_certificate_hash(&cert),
            CertificateHashCheck::Mismatch { .. }
        ));
        std::fs::write(&output, serde_json::to_vec(&cert).unwrap()).unwrap();
        let result = verify_cert(&output, &source, false, false);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("certificate_hash"));
    }
}

#[test]
#[cfg(unix)]
fn source_certificate_leaves_symlinked_prelude_tree_unrecorded() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mm");
    let output = dir.path().join("source.proof.json");
    let std = dir.path().join("std");
    std::fs::write(&source, SOURCE).unwrap();
    std::fs::create_dir(&std).unwrap();
    let prelude = dir.path().join("prelude.mm");
    std::fs::write(&prelude, "// Symlink target").unwrap();
    std::os::unix::fs::symlink(prelude, std.join("prelude.mm")).unwrap();
    certify(&source, &output);
    let cert: ProofCertificate = serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();
    assert!(cert.std_tree_digest.is_none());
}

#[test]
fn legacy_source_certificate_keeps_original_hash() {
    let path = Path::new("tests/fixtures/proof-cert/legacy_policy_70.proof-cert.json");
    let cert: ProofCertificate = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert!(cert.core_build_identity.is_none());
    assert!(cert.std_tree_digest.is_none());
    assert_eq!(check_certificate_hash(&cert), CertificateHashCheck::Match);
    let output = verify_cert(path, Path::new(&cert.file), false, true);
    assert!(output.status.success(), "{output:?}");
}

fn run_with_toolchain_pin(cert: &Path, source: &Path, pin: Option<&Path>, json: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("verify-cert")
        .arg(cert)
        .arg(source)
        .arg("--strict")
        .current_dir(env!("CARGO_MANIFEST_DIR"));
    if let Some(pin) = pin {
        command.arg("--toolchain-pin").arg(pin);
    }
    if json {
        command.arg("--json");
    }
    command.output().unwrap()
}

fn pin_report(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!("expected one JSON report: {error}: {output:?}");
    })
}

#[test]
fn verify_cert_checks_every_toolchain_pin_against_the_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mm");
    let cert_path = dir.path().join("cert.json");
    let pin_path = dir.path().join("expected.json");
    std::fs::write(&source, SOURCE).unwrap();
    certify(&source, &cert_path);
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).unwrap()).unwrap();
    let core = cert.core_build_identity.as_mut().unwrap();
    core.git_commit = Some("a".repeat(40));
    core.target_triple = Some("x86_64-unknown-linux-gnu".to_owned());
    cert.std_tree_digest = Some("b".repeat(64));
    refresh_certificate_integrity(&mut cert);
    mumei_core::proof_cert::save_certificate(&cert, &cert_path).unwrap();

    let unchecked = run_with_toolchain_pin(&cert_path, &source, None, true);
    assert_eq!(unchecked.status.code(), Some(0), "{unchecked:?}");
    let report = pin_report(&unchecked);
    assert_eq!(report["pin_verification"]["status"], "unchecked");
    let observed = &report["observed_toolchain"];
    let core = cert.core_build_identity.as_ref().unwrap();
    assert_eq!(
        observed,
        &serde_json::json!({
            "mumei_version": cert.mumei_version,
            "z3_version": cert.z3_version,
            "verifier_policy_version": cert.verifier_policy_version,
            "core_git_commit": core.git_commit,
            "core_build_profile": core.build_profile,
            "core_target_triple": core.target_triple,
            "std_tree_digest": cert.std_tree_digest,
        }),
    );
    let mut pin = observed.clone();
    pin["schema"] = "mumei.toolchain-pin/v1".into();
    std::fs::write(&pin_path, pin.to_string()).unwrap();
    let matching = run_with_toolchain_pin(&cert_path, &source, Some(&pin_path), true);
    assert_eq!(matching.status.code(), Some(0), "{matching:?}");
    let report = pin_report(&matching);
    assert_eq!(report["pin_verification"]["status"], "matched");
    assert_eq!(
        report["pin_verification"]["mismatches"],
        serde_json::json!([])
    );

    std::fs::write(&source, DRIFTED_SOURCE).unwrap();
    let drifted = run_with_toolchain_pin(&cert_path, &source, Some(&pin_path), true);
    assert_eq!(drifted.status.code(), Some(1), "{drifted:?}");
    assert_eq!(
        pin_report(&drifted)["pin_verification"]["status"],
        "matched"
    );
    std::fs::write(&source, SOURCE).unwrap();

    let mut all_mismatches = pin.clone();
    for (field, expected) in [
        ("mumei_version", json!("expected-version")),
        ("z3_version", "0.0.1".into()),
        (
            "verifier_policy_version",
            (cert.verifier_policy_version + 1).into(),
        ),
        ("core_git_commit", "c".repeat(40).into()),
        ("core_build_profile", "different-profile".into()),
        ("core_target_triple", "aarch64-unknown-linux-gnu".into()),
        ("std_tree_digest", "d".repeat(64).into()),
    ] {
        let mut single = serde_json::json!({"schema": "mumei.toolchain-pin/v1"});
        single[field] = expected.clone();
        all_mismatches[field] = expected.clone();
        std::fs::write(&pin_path, single.to_string()).unwrap();
        let mismatch = run_with_toolchain_pin(&cert_path, &source, Some(&pin_path), true);
        assert_eq!(mismatch.status.code(), Some(1), "{field}: {mismatch:?}");
        let result = &pin_report(&mismatch)["pin_verification"];
        assert_eq!(result["status"], "mismatch", "{field}");
        assert_eq!(
            result["mismatches"],
            serde_json::json!([{"field": field, "expected": expected, "observed": observed[field]}]),
        );
    }

    std::fs::write(&pin_path, all_mismatches.to_string()).unwrap();
    let mismatch = run_with_toolchain_pin(&cert_path, &source, Some(&pin_path), true);
    assert_eq!(mismatch.status.code(), Some(1));
    assert_eq!(
        pin_report(&mismatch)["pin_verification"]["mismatches"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
    let human = run_with_toolchain_pin(&cert_path, &source, Some(&pin_path), false);
    assert_eq!(human.status.code(), Some(1));
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(text.contains("Toolchain pin verification: mismatch"));
    assert!(text.contains("core_build_profile: expected \"different-profile\", observed"));
}

#[test]
fn verify_cert_reports_unrecorded_toolchain_values_and_rejects_pins_for_them() {
    let cert_path = Path::new("tests/fixtures/proof-cert/legacy_policy_70.proof-cert.json");
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(cert_path).unwrap()).unwrap();
    let source = PathBuf::from(&cert.file);
    let dir = tempfile::tempdir().unwrap();
    let pin_path = dir.path().join("expected.json");
    let unpinned = run_with_toolchain_pin(cert_path, &source, None, false);
    assert_eq!(unpinned.status.code(), Some(0), "{unpinned:?}");
    let text = String::from_utf8(unpinned.stdout).unwrap();
    assert!(text.contains("Toolchain pin verification: unchecked"));
    assert!(text.contains("core_git_commit: unrecorded"));
    assert!(text.contains("std_tree_digest: unrecorded"));

    cert.verifier_policy_version = 0;
    cert.z3_version = " \t\u{85}\u{202f}".to_owned();
    refresh_certificate_integrity(&mut cert);
    let zero_policy = dir.path().join("zero-policy.json");
    mumei_core::proof_cert::save_certificate(&cert, &zero_policy).unwrap();
    for (cert, field, expected) in [
        (cert_path, "core_git_commit", "a".repeat(40).into()),
        (cert_path, "std_tree_digest", "b".repeat(64).into()),
        (zero_policy.as_path(), "verifier_policy_version", json!(0)),
        (zero_policy.as_path(), "z3_version", json!("4.14.1")),
    ] {
        let mut pin = serde_json::json!({"schema": "mumei.toolchain-pin/v1"});
        pin[field] = expected.clone();
        std::fs::write(&pin_path, pin.to_string()).unwrap();
        let output = run_with_toolchain_pin(cert, &source, Some(&pin_path), true);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report = pin_report(&output);
        assert_eq!(report["observed_toolchain"][field], serde_json::Value::Null);
        assert_eq!(
            report["pin_verification"]["mismatches"],
            serde_json::json!([{"field": field, "expected": expected, "observed": null}]),
        );
    }
}

#[test]
fn verify_cert_json_reports_unreadable_certificate_without_echoing_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mm");
    let cert = dir.path().join("cert.json");
    let pin = dir.path().join("pin.json");
    std::fs::write(&source, SOURCE).unwrap();
    std::fs::write(
        &pin,
        r#"{"schema":"mumei.toolchain-pin/v1","mumei_version":"0.7.5"}"#,
    )
    .unwrap();

    let check = || {
        let output = run_with_toolchain_pin(&cert, &source, Some(&pin), true);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            pin_report(&output),
            json!({
                "observed_toolchain": null,
                "pin_verification": {
                    "status": "unchecked",
                    "mismatches": [],
                    "error": "could not load proof certificate",
                },
            })
        );
        assert!(!String::from_utf8_lossy(&output.stderr).contains("FAKE_PRIVATE_CERT_DATA"));
    };
    check();
    std::fs::write(&cert, r#"{"atoms":"FAKE_PRIVATE_CERT_DATA"}"#).unwrap();
    check();
}

#[test]
fn verify_cert_json_keeps_dependency_progress_off_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mm");
    let cert = dir.path().join("cert.json");
    std::fs::write(&source, SOURCE).unwrap();
    certify(&source, &cert);

    std::fs::write(
        dir.path().join("mumei.toml"),
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nexample = { path = \"dep\" }\n",
    )
    .unwrap();
    let dep = dir.path().join("dep");
    std::fs::create_dir(&dep).unwrap();
    std::fs::write(dep.join("main.mm"), SOURCE.replace("clamp_low", "dep_low")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify-cert", "--json"])
        .arg(&cert)
        .arg(&source)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        pin_report(&output)["pin_verification"]["status"],
        "unchecked"
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("Dependency 'example': loaded"));
}

#[test]
fn verify_cert_rejects_invalid_toolchain_pin_files_without_echoing_input() {
    let cert = Path::new("tests/fixtures/proof-cert/legacy_policy_70.proof-cert.json");
    let certificate = mumei_core::proof_cert::load_certificate(cert).unwrap();
    let source = Path::new(&certificate.file);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pin.json");
    let reject = |pin: &Path| {
        let output = run_with_toolchain_pin(cert, source, Some(pin), true);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(pin_report(&output)["pin_verification"]["status"], "invalid");
        for stream in [output.stdout, output.stderr] {
            assert!(!String::from_utf8_lossy(&stream).contains("FAKE_PRIVATE_PIN_DATA"));
        }
    };
    reject(&path);
    reject(dir.path());
    for input in [
        "",
        r#"{"schema":"mumei.toolchain-pin/v1"}"#,
        r#"{"schema":{"mumei.toolchain-pin/v1":null},"verifier_policy_version":70}"#,
        r#"{"schema":"FAKE_PRIVATE_PIN_DATA","mumei_version":"0.7.5"}"#,
        r#"{"schema":"mumei.toolchain-pin/v1","mumei_version":"0.7.5","FAKE_PRIVATE_PIN_DATA":1}"#,
        r#"{"schema":"mumei.toolchain-pin/v1","mumei_version":null}"#,
        r#"{"schema":"mumei.toolchain-pin/v1","verifier_policy_version":70.0}"#,
        r#"{"schema":"mumei.toolchain-pin/v1","core_build_profile":" \t\u0085\u202f"}"#,
        r#"{"schema":"mumei.toolchain-pin/v1","std_tree_digest":"FAKE_PRIVATE_PIN_DATA"}"#,
        "{FAKE_PRIVATE_PIN_DATA",
    ] {
        std::fs::write(&path, input).unwrap();
        reject(&path);
    }
    let positional = json!([
        "mumei.toolchain-pin/v1",
        "0.7.5",
        "4.14.1",
        70,
        "a".repeat(40),
        "release",
        "x86_64-unknown-linux-gnu",
        "b".repeat(64)
    ]);
    std::fs::write(&path, positional.to_string()).unwrap();
    reject(&path);
    std::fs::File::create(&path)
        .unwrap()
        .set_len(64 * 1024 + 1)
        .unwrap();
    reject(&path);

    #[cfg(unix)]
    {
        std::fs::write(
            &path,
            r#"{"schema":"mumei.toolchain-pin/v1","verifier_policy_version":70}"#,
        )
        .unwrap();
        let link = dir.path().join("pin-link.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        reject(&link);
        let other = tempfile::tempdir().unwrap();
        let parent_link = other.path().join("pin-dir");
        std::os::unix::fs::symlink(dir.path(), &parent_link).unwrap();
        reject(&parent_link.join("pin.json"));
    }
}

#[test]
fn verify_cert_warns_on_unknown_generation_policy_version() {
    let dir = fixture_dir("policy_legacy");
    let source_path = write_source(&dir, "input.mm", SOURCE);
    let cert_path = dir.join("input.proof-cert.json");
    certify(&source_path, &cert_path);
    // 0 is the legacy/unknown generation marker: certificates predating the
    // field deserialize to it via serde default.
    patch_policy_version(&cert_path, 0);
    let output = verify_cert(&cert_path, &source_path, false, false);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("does not record a verifier policy version"),
        "legacy certificates must surface the unknown-generation warning\nstderr:\n{stderr}"
    );
}

#[test]
fn verify_cert_warns_on_stale_policy_version() {
    let dir = fixture_dir("policy_stale");
    let source_path = write_source(&dir, "input.mm", SOURCE);
    let cert_path = dir.join("input.proof-cert.json");
    certify(&source_path, &cert_path);
    patch_policy_version(
        &cert_path,
        mumei_core::resolver::VERIFIER_POLICY_VERSION - 1,
    );
    let output = verify_cert(&cert_path, &source_path, false, false);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("superseded verifier semantics"),
        "stale-policy certificates must surface the superseded-semantics warning\nstderr:\n{stderr}"
    );
}

const F64_MODE_SOURCE: &str = r#"
atom addf(x: f64, y: f64) -> f64
requires: true;
ensures: result == x + y;
body: x + y;
"#;

const INC_SMALL_SOURCE: &str = r#"
atom inc_small(x: i64) -> i64
requires: x >= 0 && x < 10;
ensures: result == x + 1;
body: x + 1;
"#;

const INC_U8_SOURCE: &str = r#"
atom inc_u8(x: u8) -> u8
requires: true;
ensures: result == x + 1;
body: x + 1;
"#;

fn certify_with_flags(source_path: &Path, cert_path: &Path, extra_args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(cert_path)
        .args(extra_args)
        .arg(source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"));
    command.output().expect("run mumei verify --proof-cert")
}

fn write_pin(dir: &Path, name: &str, pin: serde_json::Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(&pin).expect("encode pin"))
        .expect("write evidence pin");
    path
}

fn verify_cert_with_evidence_pin(cert_path: &Path, source_path: &Path, pin_path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify-cert")
        .arg(cert_path)
        .arg(source_path)
        .arg("--strict")
        .arg("--evidence-pin")
        .arg(pin_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify-cert --evidence-pin")
}

fn certificate_json(cert_path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(cert_path).expect("read certificate"))
        .expect("parse certificate")
}

#[test]
fn evidence_generation_records_f64_mode_split_and_pin_enforces_exact_model() {
    let dir = fixture_dir("f64_mode_split");
    let source = write_source(&dir, "f64test.mm", F64_MODE_SOURCE);
    let default_cert = dir.join("default.proof.json");
    let ieee_cert = dir.join("ieee.proof.json");

    let default_output = certify_with_flags(&source, &default_cert, &[]);
    assert!(
        default_output.status.success(),
        "default f64 verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&default_output.stdout),
        String::from_utf8_lossy(&default_output.stderr)
    );
    let ieee_output = certify_with_flags(&source, &ieee_cert, &["--ieee754-f64"]);
    assert!(
        !ieee_output.status.success(),
        "ieee754 probe unexpectedly verified\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&ieee_output.stdout),
        String::from_utf8_lossy(&ieee_output.stderr)
    );

    let default_json = certificate_json(&default_cert);
    let ieee_json = certificate_json(&ieee_cert);
    assert_eq!(
        default_json["atoms"][0]["proof_hash"], ieee_json["atoms"][0]["proof_hash"],
        "exported proof_hash remains an obligation/cache fingerprint"
    );
    assert_eq!(
        default_json["atoms"][0]["evidence_generation"]["semantic_model"]["f64_model"],
        "exact_rational"
    );
    assert_eq!(
        ieee_json["atoms"][0]["evidence_generation"]["semantic_model"]["f64_model"],
        "ieee754"
    );

    let pin = write_pin(
        &dir,
        "ieee.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"f64_model": "ieee754"}}
        }),
    );
    let default_recheck = verify_cert_with_evidence_pin(&default_cert, &source, &pin);
    assert!(
        !default_recheck.status.success(),
        "exact-rational green evidence satisfied an ieee754 pin\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&default_recheck.stdout),
        String::from_utf8_lossy(&default_recheck.stderr)
    );
    let stdout = String::from_utf8_lossy(&default_recheck.stdout);
    assert!(stdout.contains("semantic_model.f64_model"), "{stdout}");
    assert!(stdout.contains("semantic_model_mismatch"), "{stdout}");
}

#[test]
fn overflow_checked_green_evidence_is_distinguished_from_unchecked_green_evidence() {
    let dir = fixture_dir("overflow_green_green");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let default_cert = dir.join("default.proof.json");
    let checked_cert = dir.join("checked.proof.json");

    for (cert, args) in [
        (&default_cert, &[][..]),
        (&checked_cert, &["--check-i64-overflow"][..]),
    ] {
        let output = certify_with_flags(&source, cert, args);
        assert!(
            output.status.success(),
            "inc_small verification failed for {args:?}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let default_json = certificate_json(&default_cert);
    let checked_json = certificate_json(&checked_cert);
    assert_eq!(
        default_json["atoms"][0]["proof_hash"], checked_json["atoms"][0]["proof_hash"],
        "the ambiguity regression depends on the exported obligation hash remaining stable"
    );
    assert_eq!(
        default_json["atoms"][0]["evidence_generation"]["additional_checks"]
            ["fixed_width_overflow_check"],
        false
    );
    assert_eq!(
        checked_json["atoms"][0]["evidence_generation"]["additional_checks"]
            ["fixed_width_overflow_check"],
        true
    );

    let pin = write_pin(
        &dir,
        "overflow.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"additional_checks": {"fixed_width_overflow_check": "required"}}
        }),
    );
    let default_recheck = verify_cert_with_evidence_pin(&default_cert, &source, &pin);
    assert!(
        !default_recheck.status.success(),
        "unchecked green evidence satisfied an overflow-required pin"
    );
    let checked_recheck = verify_cert_with_evidence_pin(&checked_cert, &source, &pin);
    assert!(
        checked_recheck.status.success(),
        "overflow-checked green evidence did not satisfy the pin\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&checked_recheck.stdout),
        String::from_utf8_lossy(&checked_recheck.stderr)
    );
}

#[test]
fn fixed_width_overflow_metadata_applies_to_non_i64_types() {
    let dir = fixture_dir("overflow_non_i64");
    let source = write_source(&dir, "inc_u8.mm", INC_U8_SOURCE);
    let default_cert = dir.join("default.proof.json");
    let checked_cert = dir.join("checked.proof.json");

    let default_output = certify_with_flags(&source, &default_cert, &[]);
    assert!(
        default_output.status.success(),
        "default u8 verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&default_output.stdout),
        String::from_utf8_lossy(&default_output.stderr)
    );
    let checked_output = certify_with_flags(&source, &checked_cert, &["--check-i64-overflow"]);
    assert!(
        !checked_output.status.success(),
        "u8 overflow-checked probe unexpectedly verified\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&checked_output.stdout),
        String::from_utf8_lossy(&checked_output.stderr)
    );

    let checked_json = certificate_json(&checked_cert);
    let checks = &checked_json["atoms"][0]["evidence_generation"]["additional_checks"];
    assert_eq!(checks["fixed_width_overflow_check"], true);
    assert!(
        checks.get("check_i64_overflow").is_none(),
        "schema must use the non-i64-specific semantic name: {checks}"
    );
    assert_eq!(
        checked_json["atoms"][0]["status"], "failed",
        "the non-i64 regression keeps the red/unchecked distinction visible"
    );
}

#[test]
fn legacy_missing_evidence_generation_fails_closed_when_pin_is_supplied() {
    let dir = fixture_dir("legacy_missing_evidence");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("legacy.proof.json");
    let output = certify_with_flags(&source, &cert_path, &["--check-i64-overflow"]);
    assert!(output.status.success());

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    for atom in &mut cert.atoms {
        atom.evidence_generation = None;
    }
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write legacy-shaped certificate");

    let pinless = verify_cert(&cert_path, &source, false, true);
    assert!(
        pinless.status.success(),
        "pinless strict source freshness must still accept a legacy certificate\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&pinless.stdout),
        String::from_utf8_lossy(&pinless.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&pinless.stdout).contains("Evidence pin comparison"),
        "pinless verification must not manufacture an evidence-pin result"
    );

    let pin = write_pin(
        &dir,
        "strict.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {
                "semantic_model": {"integer_encoding": "int"},
                "additional_checks": {"fixed_width_overflow_check": "required"}
            }
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "legacy missing metadata satisfied a strict semantic/checking pin"
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(stdout.contains("unknown_generation_evidence"), "{stdout}");
}

#[test]
fn explicit_wildcard_keeps_run_wide_f64_mode_from_disqualifying_non_f64_evidence() {
    let dir = fixture_dir("f64_wildcard_relevance");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &["--ieee754-f64"]);
    assert!(output.status.success());
    assert_eq!(
        certificate_json(&cert_path)["atoms"][0]["evidence_generation"]["semantic_model"]
            ["f64_model"],
        "ieee754"
    );

    let wildcard_pin = write_pin(
        &dir,
        "wildcard.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int", "f64_model": "*"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &wildcard_pin);
    assert!(
        recheck.status.success(),
        "explicit f64 wildcard should accept non-f64 atom evidence\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );

    let exact_pin = write_pin(
        &dir,
        "exact.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int", "f64_model": "exact_rational"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &exact_pin);
    assert!(
        !recheck.status.success(),
        "an exact exact-rational expectation must not accept run-wide ieee754 metadata"
    );
}

#[test]
fn inconsistent_integer_encoding_metadata_is_rejected_before_any_pin() {
    let dir = fixture_dir("inconsistent_encoding_metadata");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inconsistent.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    cert.atoms[0]
        .evidence_generation
        .as_mut()
        .expect("generated metadata")
        .semantic_model
        .integer_encoding = ProofEncoding::Bv64;
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write inconsistent certificate");

    let recheck = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify-cert")
        .arg(&cert_path)
        .arg(&source)
        .arg("--strict")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run verify-cert");
    assert!(!recheck.status.success());
    let stderr = String::from_utf8_lossy(&recheck.stderr);
    assert!(
        stderr.contains("inconsistent integer encoding metadata"),
        "stdout:
{}
stderr:
{stderr}",
        String::from_utf8_lossy(&recheck.stdout)
    );
}

#[test]
fn verify_cert_json_combines_toolchain_and_evidence_pins_into_one_document() {
    let dir = fixture_dir("combined_pin_json");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let toolchain_pin = dir.join("toolchain.pin.json");
    let mumei_version = certificate_json(&cert_path)["mumei_version"]
        .as_str()
        .expect("certificate mumei version")
        .to_string();
    std::fs::write(
        &toolchain_pin,
        json!({"schema": "mumei.toolchain-pin/v1", "mumei_version": mumei_version}).to_string(),
    )
    .expect("write toolchain pin");
    let evidence_pin = write_pin(
        &dir,
        "evidence.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {
                "semantic_model": {"integer_encoding": "int", "f64_model": "exact_rational"},
                "additional_checks": {"fixed_width_overflow_check": "unconstrained"}
            }
        }),
    );

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify-cert")
        .arg(&cert_path)
        .arg(&source)
        .arg("--strict")
        .arg("--json")
        .arg("--toolchain-pin")
        .arg(&toolchain_pin)
        .arg("--evidence-pin")
        .arg(&evidence_pin)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run verify-cert with both pins");
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout must be one parseable JSON document");
    assert_eq!(report["pin_verification"]["status"], "matched");
    assert_eq!(report["evidence_pin_verification"]["status"], "matched");
    assert_eq!(report["evidence_pin_verification"]["consumable"], true);
    assert_eq!(
        report["evidence_pin_verification"]["blocking_checks"],
        json!([])
    );
}

#[test]
fn explicit_null_evidence_generation_is_malformed_not_legacy_absence() {
    let dir = fixture_dir("null_evidence_generation");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("null-metadata.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let mut raw = certificate_json(&cert_path);
    raw["atoms"][0]["evidence_generation"] = serde_json::Value::Null;
    std::fs::write(
        &cert_path,
        serde_json::to_string_pretty(&raw).expect("serialize certificate"),
    )
    .expect("write null-metadata certificate");

    let pin = write_pin(
        &dir,
        "wildcard.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "*"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(!recheck.status.success());
    let stderr = String::from_utf8_lossy(&recheck.stderr);
    assert!(
        stderr.contains("invalid JSON or schema"),
        "stdout:\n{}\nstderr:\n{stderr}",
        String::from_utf8_lossy(&recheck.stdout)
    );
}

#[test]
fn per_atom_bitvec_metadata_distinguishes_mixed_encoding_module() {
    let dir = fixture_dir("mixed_integer_encoding");
    let source = write_source(
        &dir,
        "mixed.mm",
        r#"
atom wrap_clause() -> i64
semantics: bitvec;
requires: true;
ensures: 9223372036854775807 + 1 < 0;
body: 0;

atom inc_small(x: i64) -> i64
requires: x >= 0 && x < 10;
ensures: result == x + 1;
body: x + 1;
"#,
    );
    let cert_path = dir.join("mixed.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(
        output.status.success(),
        "mixed-encoding verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let cert = certificate_json(&cert_path);
    let by_name = |name: &str| {
        cert["atoms"]
            .as_array()
            .expect("atoms array")
            .iter()
            .find(|atom| atom["name"] == name)
            .expect("atom certificate")
            .clone()
    };
    assert_eq!(by_name("wrap_clause")["encoding"], "bv64");
    assert_eq!(
        by_name("wrap_clause")["evidence_generation"]["semantic_model"]["integer_encoding"],
        "bv64"
    );
    assert_eq!(by_name("inc_small")["encoding"], "int");
    assert_eq!(
        by_name("inc_small")["evidence_generation"]["semantic_model"]["integer_encoding"],
        "int"
    );

    let run_wide_int_pin = write_pin(
        &dir,
        "run-wide-int.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &run_wide_int_pin);
    assert!(!recheck.status.success());

    let atom_override_pin = write_pin(
        &dir,
        "atom-override.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int"}},
            "atoms": {"wrap_clause": {"semantic_model": {"integer_encoding": "bv64"}}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &atom_override_pin);
    assert!(
        recheck.status.success(),
        "atom override should encode mixed integer semantics\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );
}

#[test]
fn run_wide_bitvec_flag_is_recorded_in_structured_integer_encoding_metadata() {
    let dir = fixture_dir("run_wide_bitvec_metadata");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("bitvec.proof.json");
    let output = certify_with_flags(&source, &cert_path, &["--bitvec-i64"]);
    assert!(
        output.status.success(),
        "bitvec verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let cert = certificate_json(&cert_path);
    assert_eq!(cert["atoms"][0]["encoding"], "bv64");
    assert_eq!(
        cert["atoms"][0]["evidence_generation"]["semantic_model"]["integer_encoding"],
        "bv64"
    );

    let bv64_pin = write_pin(
        &dir,
        "bv64.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "bv64"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &bv64_pin);
    assert!(
        recheck.status.success(),
        "bv64 evidence did not satisfy the exact bv64 pin\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );

    let int_pin = write_pin(
        &dir,
        "int.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &int_pin);
    assert!(
        !recheck.status.success(),
        "bv64 evidence satisfied an exact int pin"
    );
}

#[test]
fn vacuity_check_generation_metadata_satisfies_minimum_strength_pin() {
    let dir = fixture_dir("vacuity_metadata");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("vacuity.proof.json");
    let output = certify_with_flags(&source, &cert_path, &["--enable-vacuity-check"]);
    assert!(
        output.status.success(),
        "vacuity-enabled verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        certificate_json(&cert_path)["atoms"][0]["evidence_generation"]["assurance_checks"]
            ["vacuity_check"],
        true
    );

    let pin = write_pin(
        &dir,
        "vacuity.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"assurance_checks": {"vacuity_check": "required"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        recheck.status.success(),
        "vacuity-enabled evidence did not satisfy the assurance pin\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );
}

#[test]
fn explicitly_pinned_atom_missing_from_certificate_fails_closed() {
    let dir = fixture_dir("pinned_atom_missing");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let pin = write_pin(
        &dir,
        "missing-atom.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "*"}},
            "atoms": {"not_in_certificate": {"semantic_model": {"integer_encoding": "int"}}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "an explicit atom pin was satisfied vacuously when the atom was absent"
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(stdout.contains("pinned_atom_missing"), "{stdout}");
}

#[test]
fn invalid_evidence_pin_is_fail_closed_at_the_cli_boundary() {
    let dir = fixture_dir("invalid_evidence_pin_cli");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let pin = write_pin(
        &dir,
        "invalid.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"f64_model": "unsupported"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "an invalid evidence pin did not fail closed"
    );
    let stderr = String::from_utf8_lossy(&recheck.stderr);
    assert!(stderr.contains("--evidence-pin"), "{stderr}");
    assert!(stderr.contains("invalid evidence pin value"), "{stderr}");
}

#[test]
fn duplicate_certificate_atom_names_fail_closed_under_an_evidence_pin() {
    let dir = fixture_dir("duplicate_atom_evidence_pin");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    cert.atoms.push(cert.atoms[0].clone());
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write duplicate-atom certificate");

    let pin = write_pin(
        &dir,
        "pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "*"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "duplicate certificate atom identity satisfied an evidence pin"
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(stdout.contains("duplicate_atom_identity"), "{stdout}");
}

#[test]
fn empty_certificate_does_not_vacuously_satisfy_an_evidence_pin() {
    let dir = fixture_dir("empty_certificate_evidence_pin");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    cert.atoms.clear();
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write empty certificate");

    let pin = write_pin(
        &dir,
        "pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "an empty certificate vacuously satisfied an evidence pin"
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(stdout.contains("empty_certificate"), "{stdout}");
}

#[test]
fn matched_pin_is_not_consumable_when_certificate_integrity_fails() {
    let dir = fixture_dir("pin_match_integrity_blocked");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success());

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: ProofCertificate = serde_json::from_str(&raw).expect("deserialize certificate");
    cert.timestamp.push('Z');
    std::fs::write(
        &cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize certificate"),
    )
    .expect("write integrity-broken certificate");

    let pin = write_pin(
        &dir,
        "pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int"}}
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(!recheck.status.success());
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(
        stdout.contains("Evidence pin comparison: matched"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Evidence consumable under certificate verification: false"),
        "{stdout}"
    );
    assert!(stdout.contains("certificate_integrity"), "{stdout}");

    let json_recheck = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify-cert")
        .arg(&cert_path)
        .arg(&source)
        .arg("--strict")
        .arg("--json")
        .arg("--evidence-pin")
        .arg(&pin)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run verify-cert --json with broken integrity");
    assert!(!json_recheck.status.success());
    let report: serde_json::Value = serde_json::from_slice(&json_recheck.stdout)
        .expect("stdout must remain one parseable JSON document");
    assert_eq!(report["evidence_pin_verification"]["status"], "matched");
    assert_eq!(report["evidence_pin_verification"]["consumable"], false);
    assert!(report["evidence_pin_verification"]["blocking_checks"]
        .as_array()
        .expect("blocking checks array")
        .iter()
        .any(|check| check == "certificate_integrity"));
}

#[test]
fn fixed_width_overflow_check_remains_separate_from_bitvec_integer_encoding() {
    let dir = fixture_dir("bitvec_overflow_dimensions");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(
        &source,
        &cert_path,
        &["--bitvec-i64", "--check-i64-overflow"],
    );
    assert!(
        output.status.success(),
        "combined bitvec/overflow verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata = certificate_json(&cert_path)["atoms"][0]["evidence_generation"].clone();
    assert_eq!(metadata["semantic_model"]["integer_encoding"], "bv64");
    assert_eq!(
        metadata["additional_checks"]["fixed_width_overflow_check"],
        true
    );

    let pin = write_pin(
        &dir,
        "bitvec-overflow.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {
                "semantic_model": {"integer_encoding": "bv64"},
                "additional_checks": {"fixed_width_overflow_check": "required"}
            }
        }),
    );
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        recheck.status.success(),
        "orthogonal bitvec/overflow evidence did not satisfy its pin\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );
}

#[test]
fn matched_pin_is_not_consumable_when_certificate_verdict_summary_is_negative() {
    let dir = fixture_dir("negative_verdict_summary");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success(), "{output:?}");
    let pin = write_pin(
        &dir,
        "int.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int"}}
        }),
    );

    let mut cert: ProofCertificate =
        serde_json::from_str(&std::fs::read_to_string(&cert_path).expect("read certificate"))
            .expect("deserialize certificate");
    cert.all_verified = false;
    mumei_core::proof_cert::pin_reproducible_timestamp(&mut cert);
    mumei_core::proof_cert::save_certificate(&cert, &cert_path).expect("save certificate");

    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        recheck.status.success(),
        "a negative summary without another acceptance failure keeps the legacy exit semantics\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(
        stdout.contains("Evidence pin comparison: matched"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Evidence consumable under certificate verification: false"),
        "{stdout}"
    );
    assert!(
        stdout.contains("certificate_verdict_or_coverage"),
        "{stdout}"
    );
}

#[test]
fn matched_pin_is_not_consumable_when_source_content_freshness_fails() {
    let dir = fixture_dir("source_content_blocking");
    let source = write_source(&dir, "inc_small.mm", INC_SMALL_SOURCE);
    let cert_path = dir.join("inc_small.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(output.status.success(), "{output:?}");
    let pin = write_pin(
        &dir,
        "int.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int", "f64_model": "exact_rational"}}
        }),
    );

    std::fs::write(
        &source,
        INC_SMALL_SOURCE.replace("body: x + 1;", "body: x;"),
    )
    .expect("change certified source body");
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "strict verification must still fail when source content changes"
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(stdout.contains("inc_small: changed"), "{stdout}");
    assert!(
        stdout.contains("Evidence pin comparison: matched"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Evidence consumable under certificate verification: false"),
        "{stdout}"
    );
    assert!(stdout.contains("source_content_freshness"), "{stdout}");
}

#[test]
fn matched_pin_is_not_consumable_when_dependency_freshness_fails() {
    let dir = fixture_dir("dependency_freshness_blocking");
    let imported = write_source(&dir, "dependency.mm", "enum E { A(v: i64), B }\n");
    let source = write_source(
        &dir,
        "consumer.mm",
        "import \"./dependency.mm\";\n\
         atom choose(e: E) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: match e { E::A(v) => v, _ => 0 };\n",
    );
    let cert_path = dir.join("consumer.proof.json");
    let output = certify_with_flags(&source, &cert_path, &[]);
    assert!(
        output.status.success(),
        "dependency certificate generation failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let pin = write_pin(
        &dir,
        "int.pin.json",
        json!({
            "schema": "mumei.evidence-pin/v1",
            "defaults": {"semantic_model": {"integer_encoding": "int", "f64_model": "exact_rational"}}
        }),
    );

    std::fs::write(&imported, "enum E { A(v: i64), B, C }\n")
        .expect("change imported enum signature");
    let recheck = verify_cert_with_evidence_pin(&cert_path, &source, &pin);
    assert!(
        !recheck.status.success(),
        "strict verification must still fail when a dependency changes"
    );
    let stdout = String::from_utf8_lossy(&recheck.stdout);
    assert!(stdout.contains("choose: dependency_changed"), "{stdout}");
    assert!(
        stdout.contains("Evidence pin comparison: matched"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Evidence consumable under certificate verification: false"),
        "{stdout}"
    );
    assert!(stdout.contains("dependency_freshness"), "{stdout}");
}
