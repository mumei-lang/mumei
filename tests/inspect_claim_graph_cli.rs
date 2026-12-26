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

    fn run_owned(&self, args: &[String]) -> Output {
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn build_runtime_observation_fixture(
    dir: &TestDir,
    source_text: &str,
) -> (PathBuf, PathBuf, String, PathBuf, String) {
    let source = dir.write("runtime-module.mm", source_text);
    let bundle = dir.path().join("runtime-bundle");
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
    let record = bundle.join(mumei_core::native_bundle::RECORD_FILE);
    let build_id =
        mumei_core::native_bundle::sha256(&std::fs::read(&record).expect("read native record"));
    let accept = dir.run_owned(&[
        "native-bundle".to_owned(),
        "accept-observations".to_owned(),
        bundle.to_str().unwrap().to_owned(),
        source.to_str().unwrap().to_owned(),
        "--expected-build-id".to_owned(),
        build_id.clone(),
        "--json".to_owned(),
    ]);
    assert!(
        accept.status.success(),
        "native observation acceptance failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&accept.stdout),
        String::from_utf8_lossy(&accept.stderr)
    );
    let descriptor = dir.write(
        "runtime-observation.json",
        std::str::from_utf8(&accept.stdout).expect("acceptance descriptor UTF-8"),
    );
    let descriptor_sha256 = mumei_core::native_bundle::sha256(&std::fs::read(&descriptor).unwrap());
    (source, record, build_id, descriptor, descriptor_sha256)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn inspect_with_runtime_observation(
    dir: &TestDir,
    source: &Path,
    record: &Path,
    build_id: &str,
    descriptor: &Path,
    descriptor_sha256: &str,
) -> Output {
    dir.run_owned(&[
        "inspect-claim-graph".to_owned(),
        source.to_str().unwrap().to_owned(),
        "--format".to_owned(),
        "json".to_owned(),
        "--native-bundle-record".to_owned(),
        record.to_str().unwrap().to_owned(),
        build_id.to_owned(),
        "--runtime-observation".to_owned(),
        descriptor.to_str().unwrap().to_owned(),
        descriptor_sha256.to_owned(),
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

    let mut expected =
        include_str!("fixtures/refinement-claim-graph/scalar_report.json").to_owned();
    let fixture_file = serde_json::from_value::<String>(
        serde_json::from_str::<Value>(&expected).unwrap()["file"].clone(),
    )
    .unwrap();
    expected = expected.replace(
        &format!(
            "\"file\": {}",
            serde_json::to_string(&fixture_file).unwrap()
        ),
        &format!(
            "\"file\": {}",
            serde_json::to_string(source.to_str().unwrap()).unwrap()
        ),
    );
    expected = expected.replace(
        "\"edges_by_status\": {\n      \"checked\": 1,\n      \"assumed\": 1,\n      \"unchecked\": 7,\n      \"unsupported\": 0,\n      \"inconsistent\": 0\n    }",
        "\"edges_by_status\": {\n      \"assumed\": 1,\n      \"checked\": 1,\n      \"inconsistent\": 0,\n      \"unchecked\": 7,\n      \"unsupported\": 0\n    }",
    );
    if !expected.ends_with('\n') {
        expected.push('\n');
    }
    let raw = dir.run(&[
        "inspect-claim-graph",
        source.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(
        raw.status.success(),
        "inspect-claim-graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&raw.stdout),
        String::from_utf8_lossy(&raw.stderr)
    );
    assert_eq!(raw.stdout, expected.as_bytes());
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn write_json_value(dir: &TestDir, name: &str, value: &Value) -> (PathBuf, String) {
    let bytes = serde_json::to_vec_pretty(value).unwrap();
    let path = dir.write(name, std::str::from_utf8(&bytes).unwrap());
    let digest = mumei_core::native_bundle::sha256(&bytes);
    (path, digest)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME_MODULE_SOURCE: &str =
    "atom main() -> i64 requires: true; ensures: result == 7; body: 7;\n\
atom helper() -> i64 requires: true; ensures: result == 3; body: 3;\n";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn matching_runtime_observation_checks_only_the_module_entry_atom() {
    let dir = TestDir::new("runtime-observation-matching");
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, RUNTIME_MODULE_SOURCE);

    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &descriptor_path,
        &descriptor_sha256,
    );
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let record: Value = serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
    let runtime_input = &report["runtime_observation"];
    assert_eq!(runtime_input["record_path"], record_path.to_str().unwrap());
    assert_eq!(runtime_input["build_id"], build_id);
    assert_eq!(
        runtime_input["descriptor_path"],
        descriptor_path.to_str().unwrap()
    );
    assert_eq!(runtime_input["descriptor_sha256"], descriptor_sha256);
    assert_eq!(
        runtime_input["object_sha256"],
        record["files"]["object"]["sha256"]
    );
    assert_eq!(runtime_input["symbol"], "main");

    let atoms = report["atoms"].as_array().unwrap();
    let main = atoms.iter().find(|atom| atom["name"] == "main").unwrap();
    let main_edge = &main["edges"][8];
    assert_eq!(main_edge["status"], "checked");
    assert_eq!(main_edge["source"], "native_runtime_observation");
    assert_eq!(
        main_edge["bounded_profile"],
        "mumei.runtime-observation.pinned-single-invocation/v1"
    );
    assert_eq!(
        main_edge["input_domain"],
        "one no-argument invocation with closed stdin, empty environment, executable-directory working directory, 30000 ms timeout and 65536-byte per-channel cap, on some host of the descriptor's recorded os/arch"
    );
    assert_eq!(
        main_edge["evidence"],
        serde_json::json!({
            "kind": "native_runtime_observation",
            "sha256": descriptor_sha256,
            "entry": "main",
        })
    );
    assert_eq!(
        main_edge["excluded_behavior"],
        serde_json::json!([
            "other arguments, inputs, environments or invocations",
            "historical execution",
            "ABI, process and runtime semantics beyond the exit status, stdout and stderr digests",
            "producer authenticity of the acceptance descriptor",
        ])
    );
    assert_eq!(
        main_edge["assumptions"],
        serde_json::json!([
            "the acceptance descriptor was emitted by mumei native-bundle accept-observations and is unsigned",
            "loader, operating system and hardware are trusted",
            "a single finite observation is not a deductive proof of the atom contract",
        ])
    );
    let helper = atoms.iter().find(|atom| atom["name"] == "helper").unwrap();
    assert_eq!(helper["edges"][8]["status"], "unchecked");
    assert_eq!(
        helper["edges"][8]["reason"],
        "runtime observation is process-level and binds only the entry atom main"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn matching_runtime_observation_checks_a_single_native_bundle_record() {
    let dir = TestDir::new("runtime-observation-single");
    let source_text = "atom main() -> i64 requires: true; ensures: result == 7; body: 7;";
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, source_text);
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &descriptor_path,
        &descriptor_sha256,
    );
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["atoms"][0]["name"], "main");
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "checked");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn symlinked_runtime_source_keeps_graph_and_unchecks_runtime_edge() {
    let dir = TestDir::new("runtime-observation-symlink");
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, RUNTIME_MODULE_SOURCE);
    let target = dir.write("runtime-source-target.mm", RUNTIME_MODULE_SOURCE);
    std::fs::remove_file(&source).unwrap();
    std::os::unix::fs::symlink(&target, &source).unwrap();

    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &descriptor_path,
        &descriptor_sha256,
    );
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let main = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "main")
        .unwrap();
    assert_eq!(main["edges"][8]["status"], "unchecked");
    assert_eq!(
        main["edges"][8]["reason"],
        "current source cannot be read under native bundle source limits"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn bom_added_after_build_makes_runtime_observation_source_stale() {
    let dir = TestDir::new("runtime-observation-bom-stale");
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, RUNTIME_MODULE_SOURCE);
    std::fs::write(&source, format!("\u{feff}{RUNTIME_MODULE_SOURCE}")).unwrap();

    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &descriptor_path,
        &descriptor_sha256,
    );
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let main = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "main")
        .unwrap();
    assert_eq!(main["edges"][8]["status"], "unchecked");
    assert_eq!(
        main["edges"][8]["reason"],
        "native bundle record source is stale"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn invalid_runtime_descriptors_remain_unchecked() {
    let dir = TestDir::new("runtime-observation-descriptor-gates");
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, RUNTIME_MODULE_SOURCE);
    let original: Value =
        serde_json::from_slice(&std::fs::read(&descriptor_path).unwrap()).unwrap();

    let mut missing_fingerprint = original.clone();
    missing_fingerprint
        .as_object_mut()
        .unwrap()
        .remove("evidence_fingerprint");
    let (missing_path, missing_sha) =
        write_json_value(&dir, "missing-fingerprint.json", &missing_fingerprint);
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &missing_path,
        &missing_sha,
    );
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");
    assert_eq!(
        report["atoms"][0]["edges"][8]["reason"],
        "observation descriptor is not bound to this native bundle record"
    );

    let mut wrong_fingerprint = original.clone();
    wrong_fingerprint["evidence_fingerprint"] =
        serde_json::json!("0000000000000000000000000000000000000000000000000000000000000000");
    let (wrong_path, wrong_sha) =
        write_json_value(&dir, "wrong-fingerprint.json", &wrong_fingerprint);
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &wrong_path,
        &wrong_sha,
    );
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");

    let mut unrecorded = original.clone();
    unrecorded["pin_envelope"] = serde_json::json!("unrecorded");
    let (unrecorded_path, unrecorded_sha) = write_json_value(&dir, "unrecorded.json", &unrecorded);
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &unrecorded_path,
        &unrecorded_sha,
    );
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");

    let bundle = record_path.parent().unwrap();
    let per_channel = dir.run_owned(&[
        "native-bundle".to_owned(),
        "accept-exit-status".to_owned(),
        bundle.to_str().unwrap().to_owned(),
        source.to_str().unwrap().to_owned(),
        "--expected-build-id".to_owned(),
        build_id.clone(),
        "--json".to_owned(),
    ]);
    assert!(
        per_channel.status.success(),
        "per-channel acceptance failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&per_channel.stdout),
        String::from_utf8_lossy(&per_channel.stderr)
    );
    let per_channel_value: Value = serde_json::from_slice(&per_channel.stdout).unwrap();
    assert!(!per_channel_value
        .as_object()
        .unwrap()
        .contains_key("evidence_fingerprint"));
    let per_channel_path = dir.write(
        "per-channel.json",
        std::str::from_utf8(&per_channel.stdout).unwrap(),
    );
    let per_channel_sha =
        mumei_core::native_bundle::sha256(&std::fs::read(&per_channel_path).unwrap());
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &per_channel_path,
        &per_channel_sha,
    );
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");

    assert_ne!(descriptor_sha256, missing_sha);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn stale_runtime_observation_and_bad_pins_fail_closed() {
    let dir = TestDir::new("runtime-observation-stale-and-bad-pins");
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, RUNTIME_MODULE_SOURCE);
    std::fs::write(
        &source,
        RUNTIME_MODULE_SOURCE
            .replace("result == 7", "result == 8")
            .replace("body: 7", "body: 8"),
    )
    .unwrap();
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &descriptor_path,
        &descriptor_sha256,
    );
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let main = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "main")
        .unwrap();
    assert_eq!(main["edges"][8]["status"], "unchecked");
    assert_eq!(
        main["edges"][8]["reason"],
        "native bundle record source is stale"
    );

    let wrong_record_id = "0000000000000000000000000000000000000000000000000000000000000000";
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        wrong_record_id,
        &descriptor_path,
        &descriptor_sha256,
    );
    assert_eq!(output.status.code(), Some(4));

    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &descriptor_path,
        wrong_record_id,
    );
    assert_eq!(output.status.code(), Some(4));

    let output = dir.run_owned(&[
        "inspect-claim-graph".to_owned(),
        source.to_str().unwrap().to_owned(),
        "--format".to_owned(),
        "json".to_owned(),
        "--runtime-observation".to_owned(),
        descriptor_path.to_str().unwrap().to_owned(),
        descriptor_sha256,
    ]);
    assert_eq!(output.status.code(), Some(4));

    let invalid_descriptor = dir.write("invalid-descriptor.json", "{");
    let invalid_sha =
        mumei_core::native_bundle::sha256(&std::fs::read(&invalid_descriptor).unwrap());
    let output = inspect_with_runtime_observation(
        &dir,
        &source,
        &record_path,
        &build_id,
        &invalid_descriptor,
        &invalid_sha,
    );
    assert_eq!(output.status.code(), Some(4));

    let missing_record = dir.path().join("missing-native-bundle.json");
    let output = dir.run_owned(&[
        "inspect-claim-graph".to_owned(),
        source.to_str().unwrap().to_owned(),
        "--format".to_owned(),
        "json".to_owned(),
        "--native-bundle-record".to_owned(),
        missing_record.to_str().unwrap().to_owned(),
        build_id,
    ]);
    assert_eq!(output.status.code(), Some(4));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn runtime_observation_build_must_match_chain_coverage_build() {
    let dir = TestDir::new("runtime-observation-chain-build");
    let (source, record_path, build_id, descriptor_path, descriptor_sha256) =
        build_runtime_observation_fixture(&dir, RUNTIME_MODULE_SOURCE);
    let bundle = record_path.parent().unwrap();
    let matrix_output = dir.run_owned(&[
        "native-bundle".to_owned(),
        "chain-coverage".to_owned(),
        bundle.to_str().unwrap().to_owned(),
        source.to_str().unwrap().to_owned(),
        "--expected-build-id".to_owned(),
        build_id.clone(),
    ]);
    assert!(
        matrix_output.status.success(),
        "chain coverage failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&matrix_output.stdout),
        String::from_utf8_lossy(&matrix_output.stderr)
    );
    let mut matrix: Value = serde_json::from_slice(&matrix_output.stdout).unwrap();
    matrix["native_bundle_build_id"] =
        serde_json::json!("0000000000000000000000000000000000000000000000000000000000000000");
    let (matrix_path, matrix_sha) = write_json_value(&dir, "wrong-build-matrix.json", &matrix);
    let output = dir.run_owned(&[
        "inspect-claim-graph".to_owned(),
        source.to_str().unwrap().to_owned(),
        "--format".to_owned(),
        "json".to_owned(),
        "--chain-coverage".to_owned(),
        matrix_path.to_str().unwrap().to_owned(),
        matrix_sha,
        "--native-bundle-record".to_owned(),
        record_path.to_str().unwrap().to_owned(),
        build_id,
        "--runtime-observation".to_owned(),
        descriptor_path.to_str().unwrap().to_owned(),
        descriptor_sha256,
    ]);
    assert!(
        output.status.success(),
        "claim graph failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["atoms"][0]["edges"][8]["status"], "unchecked");
    assert_eq!(
        report["atoms"][0]["edges"][8]["reason"],
        "runtime observation build differs from chain-coverage build"
    );
}
