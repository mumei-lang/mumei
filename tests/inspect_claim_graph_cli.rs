use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "mumei_inspect_claim_graph_{label}_{}_{}",
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.path().join(name);
        std::fs::write(&path, source).expect("write fixture");
        path
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(args)
            .current_dir(self.path())
            .output()
            .expect("run mumei")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scalar_source() -> &'static str {
    include_str!("fixtures/refinement-claim-graph/scalar.mm")
}

fn inspect_json(dir: &TestDir, source: &Path) -> Value {
    let output = dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(
        output.status.success(),
        "inspect-claim-graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid JSON report")
}

fn generate_certificate(
    dir: &TestDir,
    source: &Path,
) -> (PathBuf, mumei_core::proof_cert::ProofCertificate) {
    let certificate = dir.path().join("proof-cert.json");
    let output = dir.run(&[
        "verify",
        source.to_str().unwrap(),
        "--json",
        "--proof-cert",
        "--output",
        certificate.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let cert = serde_json::from_slice(
        &std::fs::read(&certificate).expect("read generated proof certificate"),
    )
    .expect("parse generated proof certificate");
    (certificate, cert)
}

fn inspect_with_proof_cert(
    dir: &TestDir,
    source: &Path,
    certificate: &Path,
    digest: &str,
) -> Output {
    dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "json",
        "--proof-cert",
        certificate.to_str().unwrap(),
        digest,
    ])
}

#[test]
fn json_report_contains_boundary_trusted_base_and_nine_edges() {
    let dir = TestDir::new("json");
    let source = dir.write("scalar.mm", scalar_source());
    let report = inspect_json(&dir, &source);

    assert_eq!(report["schema"], "mumei.refinement-claim-graph/v1");
    assert_eq!(
        report["boundary"].as_str().unwrap(),
        mumei_core::refinement_claim_graph::REFINEMENT_CLAIM_GRAPH_BOUNDARY
    );
    assert_eq!(report["trusted_base"].as_array().unwrap().len(), 5);
    assert_eq!(report["summary"]["total_atoms"], 1);
    let atom = &report["atoms"][0];
    assert_eq!(atom["name"], "inc");
    assert_eq!(atom["core_semantics"]["in_subset"], true);
    let edges = atom["edges"].as_array().unwrap();
    assert_eq!(edges.len(), 9);
    assert_eq!(edges[0]["status"], "checked");
    assert_eq!(edges[0]["source"], "source_hir_correspondence");
    assert_eq!(edges[1]["status"], "assumed");
    assert_eq!(edges[2]["status"], "unchecked");
    assert_eq!(atom["weakest"]["verification"], "unchecked");
    assert_eq!(atom["weakest"]["execution"], "unchecked");
    assert_eq!(report["chain_coverage"], Value::Null);
    assert!(!report.as_object().unwrap().contains_key("proof_cert"));
    let mut pre_proof_cert: Value = serde_json::from_str(include_str!(
        "fixtures/refinement-claim-graph/scalar_report.json"
    ))
    .unwrap();
    pre_proof_cert["file"] = source.to_str().unwrap().into();
    assert_eq!(report, pre_proof_cert);
}

#[test]
fn text_report_lists_edges_and_weakest_statuses() {
    let dir = TestDir::new("text");
    let source = dir.write("scalar.mm", scalar_source());
    let output = dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "text",
    ]);
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("schema: mumei.refinement-claim-graph/v1"));
    assert!(text.contains("source_atom -> hir  checked  (source_hir_correspondence)"));
    assert!(text.contains("weakest: verification=unchecked, execution=unchecked"));
}

#[test]
fn malformed_input_exits_with_input_error() {
    let dir = TestDir::new("malformed");
    let source = dir.write("bad.mm", "this is not a valid atom");
    let output = dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(
        output.status.code(),
        Some(4),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn wrong_chain_coverage_digest_exits_with_input_error() {
    let dir = TestDir::new("wrong-digest");
    let source = dir.write("scalar.mm", scalar_source());
    let matrix = dir.write("matrix.json", "{}");
    let output = dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "json",
        "--chain-coverage",
        matrix.to_str().unwrap(),
        "0000000000000000000000000000000000000000000000000000000000000000",
    ]);
    assert_eq!(
        output.status.code(),
        Some(4),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn pinned_chain_coverage_matrix_supplies_the_matching_claim_edges() {
    let dir = TestDir::new("chain-coverage");
    let source = dir.write(
        "scalar.mm",
        "atom main() -> i64 requires: true; ensures: result == 7; body: 7;",
    );
    let bundle = dir.path().join("bundle");
    let build = dir.run(&[
        "native-bundle",
        "build",
        source.to_str().unwrap(),
        "-o",
        bundle.to_str().unwrap(),
    ]);
    assert!(
        build.status.success(),
        "native bundle build failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let build_id = mumei_core::native_bundle::sha256(
        &std::fs::read(bundle.join(mumei_core::native_bundle::RECORD_FILE)).unwrap(),
    );
    let matrix_output = dir.run(&[
        "native-bundle",
        "chain-coverage",
        bundle.to_str().unwrap(),
        source.to_str().unwrap(),
        "--expected-build-id",
        &build_id,
    ]);
    assert!(
        matrix_output.status.success(),
        "chain coverage failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&matrix_output.stdout),
        String::from_utf8_lossy(&matrix_output.stderr)
    );
    let mut matrix: Value = serde_json::from_slice(&matrix_output.stdout).unwrap();
    let checked_cell = &mut matrix["atoms"]["main"]["llvm_tv"];
    checked_cell["status"] = serde_json::json!("verified");
    checked_cell["reason"] = serde_json::json!("verified for the pinned test domain");
    checked_cell["evidence"] = serde_json::json!({
        "kind": "llvm_tv",
        "sha256": "0000000000000000000000000000000000000000000000000000000000000008",
        "entry": "main_source_to_llvm_user_body"
    });
    checked_cell["profile"] = serde_json::json!("mumei.test-claim-graph-profile/v1");
    checked_cell["domain"] = serde_json::json!({"requires": "true"});
    let matrix_text = serde_json::to_string(&matrix).unwrap();
    let matrix_digest = mumei_core::native_bundle::sha256(matrix_text.as_bytes());
    let matrix_path = dir.write("coverage.json", &matrix_text);
    let report_output = dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "json",
        "--chain-coverage",
        matrix_path.to_str().unwrap(),
        &matrix_digest,
    ]);
    assert!(
        report_output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&report_output.stdout),
        String::from_utf8_lossy(&report_output.stderr)
    );
    let report: Value = serde_json::from_slice(&report_output.stdout).unwrap();
    assert_eq!(
        report["chain_coverage"]["path"],
        matrix_path.to_str().unwrap()
    );
    assert_eq!(report["chain_coverage"]["sha256"], matrix_digest);
    let atom = &report["atoms"][0];
    let edges = atom["edges"].as_array().unwrap();
    for (cell, from, to) in [
        ("hir_mir", "hir", "mir"),
        ("llvm_tv", "source_atom", "llvm_ir"),
        ("native_acceptance", "llvm_ir", "object_code"),
        ("machine_lift", "source_atom", "machine_code"),
        (
            "independent_semantics",
            "machine_code",
            "instruction_observables",
        ),
    ] {
        let matrix_status = matrix["atoms"]["main"][cell].as_object().unwrap()["status"]
            .as_str()
            .unwrap();
        let edge = edges
            .iter()
            .find(|edge| edge["from"] == from && edge["to"] == to)
            .expect("claim edge for matrix cell");
        if cell == "llvm_tv" {
            assert_eq!(matrix_status, "verified", "{cell}");
            assert_eq!(edge["status"], "checked", "{cell}");
            assert_eq!(edge["input_domain"], "{\"requires\":\"true\"}");
            assert_eq!(
                edge["assumptions"],
                serde_json::json!([
                    "matrix_producer_authenticity_unverified",
                    "pinned_evidence_producer_authenticity_unverified"
                ])
            );
            assert_eq!(edge["excluded_behavior"], serde_json::json!([]));
        } else {
            assert_eq!(matrix_status, "unchecked", "{cell}");
            assert_eq!(edge["status"], "unchecked", "{cell}");
        }
        assert_eq!(edge["source"], "chain_coverage_matrix", "{cell}");
    }
}

#[test]
fn pinned_proof_certificate_without_dual_check_leaves_kernel_edge_unchecked() {
    let dir = TestDir::new("proof-cert-absent");
    let source = dir.write("scalar.mm", scalar_source());
    let (certificate, _) = generate_certificate(&dir, &source);
    let bytes = std::fs::read(&certificate).unwrap();
    let digest = mumei_core::native_bundle::sha256(&bytes);

    let output = inspect_with_proof_cert(&dir, &source, &certificate, &digest);
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["proof_cert"]["path"], certificate.to_str().unwrap());
    assert_eq!(report["proof_cert"]["sha256"], digest);
    let kernel = &report["atoms"][0]["edges"][2];
    assert_eq!(kernel["status"], "unchecked");
    assert!(kernel["reason"].as_str().unwrap().contains("absent"));
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");
}

#[test]
fn pinned_current_dual_check_projects_assumed_kernel_edge() {
    let dir = TestDir::new("proof-cert-dual-check");
    let source = dir.write("scalar.mm", scalar_source());
    let (certificate, mut cert) = generate_certificate(&dir, &source);
    let atom = &mut cert.atoms[0];
    atom.lean_dual_check = Some(mumei_core::proof_cert::LeanResultMetadata {
        status: "lean_verified".to_owned(),
        theorem_name: "inc_recheck".to_owned(),
        translator_version: mumei_core::verification::LEAN_TRANSLATOR_VERSION.to_owned(),
        bridge_lemma_hash: mumei_core::verification::LEAN_BRIDGE_LEMMA_HASH.to_owned(),
        kernel_axioms: Some(vec!["propext".to_owned()]),
        axiom_audit: Some("passed".to_owned()),
        ..mumei_core::proof_cert::LeanResultMetadata::default()
    });
    mumei_core::proof_cert::refresh_certificate_integrity(&mut cert);
    let bytes = serde_json::to_vec_pretty(&cert).unwrap();
    std::fs::write(&certificate, &bytes).unwrap();
    let digest = mumei_core::native_bundle::sha256(&bytes);

    let output = inspect_with_proof_cert(&dir, &source, &certificate, &digest);
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let kernel = &report["atoms"][0]["edges"][2];
    assert_eq!(kernel["status"], "assumed");
    assert!(kernel["reason"].as_str().unwrap().contains("inc_recheck"));
    assert_eq!(
        kernel["bounded_profile"],
        format!(
            "lean translator {}/{}",
            mumei_core::verification::LEAN_TRANSLATOR_VERSION,
            mumei_core::verification::LEAN_BRIDGE_LEMMA_HASH
        )
    );
    assert_eq!(kernel["evidence"]["kind"], "proof_cert");
    assert_eq!(kernel["evidence"]["sha256"], digest);
    assert_eq!(kernel["evidence"]["entry"], "inc");
    assert_eq!(
        kernel["assumptions"],
        serde_json::json!([
            "Lean translator correspondence between the solver obligation and the Lean theorem is trusted (see mumei-lean translator-profile-boundary audit)",
            "Lean kernel and allowed axioms (axiom audit passed)"
        ])
    );
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");
}

#[test]
fn pinned_matching_kernel_statement_projects_checked_edge() {
    const STATEMENT: &str = "def incResult (x : Int) : Int :=\n  x + 1\n\ntheorem inc_recheck (x : Int) (result : Int) (h_body : result = incResult x) :\n    (x > 0) → (result > x)";
    let dir = TestDir::new("proof-cert-kernel-statement");
    let source = dir.write("scalar.mm", scalar_source());
    let (certificate, mut cert) = generate_certificate(&dir, &source);
    cert.atoms[0].lean_dual_check = Some(mumei_core::proof_cert::LeanResultMetadata {
        status: "lean_verified".to_owned(),
        theorem_name: "inc_recheck".to_owned(),
        translator_version: mumei_core::verification::LEAN_TRANSLATOR_VERSION.to_owned(),
        bridge_lemma_hash: mumei_core::verification::LEAN_BRIDGE_LEMMA_HASH.to_owned(),
        kernel_axioms: Some(vec!["propext".to_owned()]),
        axiom_audit: Some("passed".to_owned()),
        kernel_statement: Some(STATEMENT.to_owned()),
        ..mumei_core::proof_cert::LeanResultMetadata::default()
    });
    mumei_core::proof_cert::refresh_certificate_integrity(&mut cert);
    let bytes = serde_json::to_vec_pretty(&cert).unwrap();
    std::fs::write(&certificate, &bytes).unwrap();
    let digest = mumei_core::native_bundle::sha256(&bytes);

    let output = inspect_with_proof_cert(&dir, &source, &certificate, &digest);
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let kernel = &report["atoms"][0]["edges"][2];
    assert_eq!(kernel["status"], "checked");
    assert_eq!(
        kernel["bounded_profile"],
        "mumei.kernel-statement-correspondence.int-scalar/v1"
    );
    assert_eq!(
        kernel["reason"],
        "kernel theorem statement structurally corresponds to the canonical obligation within mumei.kernel-statement-correspondence.int-scalar/v1"
    );
    assert_eq!(kernel["evidence"]["kind"], "kernel_statement");
    assert_eq!(
        kernel["evidence"]["sha256"],
        mumei_core::proof_cert::compute_sha256(STATEMENT)
    );
    assert_eq!(kernel["evidence"]["entry"], "inc");
    assert_eq!(report["atoms"][0]["edges"][1]["status"], "assumed");
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");
}

#[test]
fn wrong_proof_certificate_digest_exits_with_input_error() {
    let dir = TestDir::new("proof-cert-wrong-digest");
    let source = dir.write("scalar.mm", scalar_source());
    let (certificate, _) = generate_certificate(&dir, &source);

    let output = inspect_with_proof_cert(
        &dir,
        &source,
        &certificate,
        "0000000000000000000000000000000000000000000000000000000000000000",
    );
    assert_eq!(
        output.status.code(),
        Some(4),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn stale_proof_certificate_leaves_kernel_edge_unchecked() {
    let dir = TestDir::new("proof-cert-stale");
    let source = dir.write("scalar.mm", scalar_source());
    let (certificate, _) = generate_certificate(&dir, &source);
    let bytes = std::fs::read(&certificate).unwrap();
    let digest = mumei_core::native_bundle::sha256(&bytes);
    std::fs::write(
        &source,
        scalar_source().replace("result > x", "result > x + 1"),
    )
    .unwrap();

    let output = inspect_with_proof_cert(&dir, &source, &certificate, &digest);
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let kernel = &report["atoms"][0]["edges"][2];
    assert_eq!(kernel["status"], "unchecked");
    assert!(kernel["reason"].as_str().unwrap().contains("changed"));
}
