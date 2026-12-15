use mumei_core::proof_cert::{
    check_certificate_hash, refresh_certificate_integrity, CertificateHashCheck, EscalationReason,
    LeanResultMetadata, ProofCertificate,
};
use mumei_core::verification;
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
