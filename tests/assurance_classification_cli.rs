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
            "mumei_assurance_{label}_{}_{}",
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, source: &str) {
        std::fs::write(self.path().join("input.mm"), source).expect("write fixture");
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(args)
            .current_dir(self.path())
            .output()
            .expect("run mumei")
    }

    fn verify_certificate(&self, extra: &[&str]) -> (Output, Value) {
        let cert = self.path().join("input.proof.json");
        let _ = std::fs::remove_file(&cert);
        let mut args = vec![
            "verify",
            "input.mm",
            "--proof-cert",
            "--output",
            cert.to_str().expect("utf-8 certificate path"),
            "--report-dir",
            self.path().to_str().expect("utf-8 report path"),
        ];
        args.extend_from_slice(extra);
        let output = self.run(&args);
        let value: Value = serde_json::from_slice(&std::fs::read(&cert).unwrap_or_else(|error| {
            panic!(
                "certificate missing at {} ({error})\nstdout:\n{}\nstderr:\n{}",
                cert.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        }))
        .expect("valid certificate JSON");
        (output, value)
    }

    fn verify_certificate_with_store(&self, store: &Path, extra: &[&str]) -> (Output, Value) {
        let cert = self.path().join("input.proof.json");
        let _ = std::fs::remove_file(&cert);
        let mut args = vec![
            "verify",
            "input.mm",
            "--proof-cert",
            "--output",
            cert.to_str().expect("utf-8 certificate path"),
            "--report-dir",
            self.path().to_str().expect("utf-8 report path"),
            "--proof-store",
        ];
        args.extend_from_slice(extra);
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(&args)
            .current_dir(self.path())
            .env("MUMEI_PROOF_STORE", store)
            .output()
            .expect("run mumei");
        let value: Value = serde_json::from_slice(&std::fs::read(&cert).unwrap_or_else(|error| {
            panic!(
                "certificate missing at {} ({error})\nstdout:\n{}\nstderr:\n{}",
                cert.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        }))
        .expect("valid certificate JSON");
        (output, value)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn atom_assurance(atom: &Value) -> &Value {
    &atom["assurance_classification"]
}

fn certificate_atom<'a>(certificate: &'a Value, name: &str) -> &'a Value {
    certificate["atoms"]
        .as_array()
        .expect("atoms array")
        .iter()
        .find(|atom| atom["name"] == name)
        .unwrap_or_else(|| panic!("missing atom {name}: {certificate}"))
}

#[test]
fn verified_cover_reports_schema_identity_progress_and_honest_outside_model_boundaries() {
    let dir = TestDir::new("cover_success");
    dir.write(
        "atom pick(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x;\n\
         cover \"positive\": x > 0;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let atom = certificate_atom(&certificate, "pick");
    let classification = atom_assurance(atom);
    assert_eq!(
        classification["schema"],
        "mumei.assurance-classification/v2"
    );
    assert_eq!(
        classification["boundary"],
        "evidence classification only; it does not upgrade solver verdicts, establish semantic equivalence, validate certificates, or model runtime resource exhaustion and panic/abort behavior; termination=proven is limited to schema-versioned structural loop-free non-recursive static-call closure evidence and excludes OS/runtime/time/resource behavior"
    );
    assert_eq!(classification["partial_correctness"]["status"], "proven");
    assert_eq!(classification["termination"]["status"], "proven");
    assert_eq!(
        classification["termination"]["basis"],
        "mumei.structural-termination/loop-free-static-dag/v1"
    );
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("does not cover panic/abort"));
    assert_eq!(classification["success_witness"]["status"], "exists");
    assert_eq!(classification["vacuity"]["status"], "not_checked");
    assert_eq!(
        classification["resource_exhaustion"]["status"],
        "outside_model"
    );
    assert_eq!(classification["panic_abort"]["status"], "outside_model");
    assert_eq!(classification["covers"][0]["status"], "reached");
    assert_eq!(classification["covers"][0]["basis"], "solver_model_witness");
    assert_eq!(
        classification["atom_identity"]["canonical_contract_hash_algorithm"],
        "sha256(canonical-contract-json-v1)"
    );
    assert_eq!(
        classification["atom_identity"]["canonical_contract_hash_scope"],
        "elaborated_representation_not_semantic_equivalence"
    );
    assert_eq!(
        classification["atom_identity"]["content_hash"],
        atom["content_hash"]
    );
    assert_eq!(
        classification["atom_identity"]["proof_hash"],
        atom["proof_hash"]
    );
    assert_eq!(
        classification["atom_identity"]["canonical_contract_hash"]
            .as_str()
            .expect("canonical hash")
            .len(),
        64
    );

    let inspect = dir.run(&["inspect-contract", "input.mm", "--format", "json"]);
    assert!(inspect.status.success());
    let inspect: Value = serde_json::from_slice(&inspect.stdout).expect("inspect JSON");
    assert_eq!(
        classification["atom_identity"]["canonical_contract_hash"],
        inspect["atoms"][0]["canonical_contract_hash"]
    );

    let recheck = dir.run(&["verify-cert", "input.proof.json", "input.mm"]);
    assert!(
        recheck.status.success(),
        "verify-cert failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&recheck.stdout),
        String::from_utf8_lossy(&recheck.stderr)
    );
}

#[test]
fn impl_method_identity_matches_inspect_contract_canonical_hash() {
    let dir = TestDir::new("impl_method_identity");
    dir.write(
        "struct Counter { value: i64 }
         impl Counter {
             atom get(self: Counter) -> i64
                 requires: true;
                 ensures: result == self.value;
                 body: self.value;
         }
",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed
stdout:
{}
stderr:
{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let classification = atom_assurance(certificate_atom(&certificate, "Counter::get"));
    let inspect = dir.run(&["inspect-contract", "input.mm", "--format", "json"]);
    assert!(inspect.status.success());
    let inspect: Value = serde_json::from_slice(&inspect.stdout).expect("inspect JSON");
    let inspected = inspect["atoms"]
        .as_array()
        .expect("atoms array")
        .iter()
        .find(|atom| atom["name"] == "Counter::get")
        .expect("inspected impl method");
    assert_eq!(
        classification["atom_identity"]["canonical_contract_hash"],
        inspected["canonical_contract_hash"]
    );
}

#[test]
fn contradictory_spec_is_vacuous_and_success_witness_impossible_without_false_counterexample() {
    let dir = TestDir::new("contradiction");
    dir.write(
        "atom impossible(x: i64) -> i64\n\
         requires: false;\n\
         ensures: result == x;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(1));
    let classification = atom_assurance(certificate_atom(&certificate, "impossible"));
    assert_eq!(
        classification["partial_correctness"]["status"],
        "not_checked"
    );
    assert_eq!(
        classification["partial_correctness"]["basis"],
        "contradictory_spec_before_proof"
    );
    assert_eq!(classification["success_witness"]["status"], "impossible");
    assert_eq!(classification["vacuity"]["status"], "vacuous");
    assert_eq!(classification["vacuity"]["basis"], "contradictory_requires");
}

#[test]
fn contradictory_postcondition_is_impossible_but_not_vacuity_evidence() {
    let dir = TestDir::new("ensures_contradiction");
    dir.write(
        "atom impossible_post(x: i64) -> i64\n\
         requires: true;\n\
         ensures: false;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(1));
    let classification = atom_assurance(certificate_atom(&certificate, "impossible_post"));
    assert_eq!(
        classification["partial_correctness"]["status"],
        "not_checked"
    );
    assert_eq!(classification["success_witness"]["status"], "impossible");
    assert_eq!(classification["vacuity"]["status"], "not_checked");
    assert_eq!(
        classification["vacuity"]["basis"],
        "spec_validation_failed_before_vacuity"
    );
}

#[test]
fn unreachable_cover_is_progress_failure_not_postcondition_counterexample() {
    let dir = TestDir::new("cover_unreachable");
    dir.write(
        "atom pick(x: i64) -> i64\n\
         requires: x == 0;\n\
         ensures: result == x;\n\
         cover \"positive\": x > 0;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(1));
    let classification = atom_assurance(certificate_atom(&certificate, "pick"));
    assert_eq!(classification["covers"][0]["status"], "unreachable");
    assert_eq!(
        classification["covers"][0]["basis"],
        "solver_unsat_reachability"
    );
    assert_eq!(classification["partial_correctness"]["status"], "unknown");
    assert_eq!(
        classification["partial_correctness"]["basis"],
        "progress_failure_without_postcondition_counterexample"
    );
    assert_eq!(classification["success_witness"]["status"], "not_checked");
}

#[test]
fn unlowered_cover_is_unknown_and_does_not_upgrade_success_witness() {
    let dir = TestDir::new("cover_unknown");
    dir.write(
        "atom bit(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x;\n\
         cover \"low-bit\": (x & 1) == 1;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(3));
    let classification = atom_assurance(certificate_atom(&certificate, "bit"));
    assert_eq!(classification["covers"][0]["status"], "unknown");
    assert_eq!(classification["success_witness"]["status"], "unknown");
    assert_eq!(
        classification["partial_correctness"]["status"],
        "not_checked"
    );
}

#[test]
fn killed_mutation_controls_are_scoped_non_vacuity_evidence() {
    let dir = TestDir::new("vacuity_not_vacuous");
    dir.write(
        "atom add(x: i64, y: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + y;\n\
         body: x + y;\n",
    );
    let (output, certificate) = dir.verify_certificate(&["--enable-vacuity-check"]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let classification = atom_assurance(certificate_atom(&certificate, "add"));
    assert_eq!(classification["vacuity"]["status"], "not_vacuous");
    assert_eq!(
        classification["vacuity"]["basis"],
        "mutation_negative_control"
    );
    assert!(classification["vacuity"]["detail"]
        .as_str()
        .expect("vacuity detail")
        .contains("not a universal non-vacuity proof"));

    let (cached_output, cached_certificate) = dir.verify_certificate(&["--enable-vacuity-check"]);
    assert!(
        cached_output.status.success(),
        "cached verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&cached_output.stdout),
        String::from_utf8_lossy(&cached_output.stderr)
    );
    let cached_atom = certificate_atom(&cached_certificate, "add");
    assert_eq!(cached_atom["verification_reuse"], "project_cache");
    let cached = atom_assurance(cached_atom);
    assert_eq!(cached["vacuity"]["status"], "not_vacuous");
    assert_eq!(
        cached["atom_identity"]["canonical_contract_hash"],
        classification["atom_identity"]["canonical_contract_hash"]
    );
}

#[test]
fn proof_store_reuse_preserves_vacuity_assurance_metadata() {
    let first = TestDir::new("vacuity_store_first");
    let second = TestDir::new("vacuity_store_second");
    let source = "atom add(x: i64, y: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + y;\n\
         body: x + y;\n";
    first.write(source);
    second.write(source);
    let store = first.path().join("proof-store");

    let (initial_output, _) =
        first.verify_certificate_with_store(&store, &["--enable-vacuity-check"]);
    assert!(
        initial_output.status.success(),
        "initial verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&initial_output.stdout),
        String::from_utf8_lossy(&initial_output.stderr)
    );

    let (reused_output, certificate) =
        second.verify_certificate_with_store(&store, &["--enable-vacuity-check"]);
    assert!(
        reused_output.status.success(),
        "reused verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&reused_output.stdout),
        String::from_utf8_lossy(&reused_output.stderr)
    );
    let atom = certificate_atom(&certificate, "add");
    assert_eq!(atom["reused_from_store"], true);
    let classification = atom_assurance(atom);
    assert_eq!(classification["vacuity"]["status"], "not_vacuous");
    assert_eq!(
        classification["vacuity"]["basis"],
        "mutation_negative_control"
    );
}

#[test]
fn surviving_mutation_control_is_vacuity_not_partial_correctness_rejection() {
    let dir = TestDir::new("vacuity_vacuous");
    dir.write(
        "atom weak(x: i64) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: x + 1;\n",
    );
    let (output, certificate) = dir.verify_certificate(&["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(1));
    let classification = atom_assurance(certificate_atom(&certificate, "weak"));
    assert_eq!(classification["vacuity"]["status"], "vacuous");
    assert_eq!(
        classification["vacuity"]["basis"],
        "mutation_negative_control"
    );
    assert_eq!(
        classification["partial_correctness"]["status"],
        "not_checked"
    );
    assert_eq!(
        classification["partial_correctness"]["basis"],
        "vacuity_control_failed_before_proof"
    );
}

#[test]
fn spec_validation_failure_is_not_false_partial_correctness_rejection() {
    let dir = TestDir::new("division_safety");
    dir.write(
        "atom divide(x: i64, y: i64) -> i64
         requires: true;
         ensures: result == x / y;
         body: x;
",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(1));
    let classification = atom_assurance(certificate_atom(&certificate, "divide"));
    assert_eq!(
        classification["partial_correctness"]["status"],
        "not_checked"
    );
    assert_eq!(
        classification["partial_correctness"]["basis"],
        "spec_validation_failed_before_proof"
    );
    assert_eq!(classification["vacuity"]["status"], "not_checked");
    assert_eq!(
        classification["vacuity"]["basis"],
        "spec_validation_failed_before_vacuity"
    );
    assert_eq!(classification["success_witness"]["status"], "not_checked");
}

#[test]
fn termination_measure_failure_is_unknown_not_partial_correctness_rejection() {
    let dir = TestDir::new("termination_failure");
    dir.write(
        "atom down(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x;\n\
         decreases: x;\n\
         body: down(x);\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(1));
    let classification = atom_assurance(certificate_atom(&certificate, "down"));
    assert_eq!(classification["termination"]["status"], "unknown");
    assert_eq!(
        classification["termination"]["basis"],
        "termination_check_inconclusive_or_rejected"
    );
    assert_eq!(classification["partial_correctness"]["status"], "unknown");
    assert_eq!(
        classification["partial_correctness"]["basis"],
        "termination_obligation_inconclusive"
    );
}

#[test]
fn solver_resource_limit_is_inconclusive_and_runtime_resources_stay_outside_model() {
    let dir = TestDir::new("solver_resource_limit");
    let source = format!(
        "atom deep_arith(x: i64) -> i64\n\
         requires: x >= 0 && x < 1000;\n\
         ensures: result >= x;\n\
         body: {}x{};\n",
        "(".repeat(500),
        " + 1)".repeat(500)
    );
    dir.write(&source);
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(3));
    let atom = certificate_atom(&certificate, "deep_arith");
    assert_eq!(atom["z3_check_result"], "resource_limit");
    let classification = atom_assurance(atom);
    assert_eq!(classification["partial_correctness"]["status"], "unknown");
    assert_eq!(
        classification["partial_correctness"]["basis"],
        "solver_inconclusive"
    );
    assert_eq!(
        classification["resource_exhaustion"]["status"],
        "outside_model"
    );
    assert_eq!(
        classification["resource_exhaustion"]["basis"],
        "runtime_resources_not_modeled"
    );
    assert_eq!(classification["termination"]["status"], "proven");
    assert_ne!(
        classification["termination"]["status"],
        classification["partial_correctness"]["status"]
    );
    assert_ne!(classification["success_witness"]["status"], "exists");
}

#[test]
fn trusted_cover_remains_not_checked() {
    let dir = TestDir::new("trusted_cover");
    dir.write(
        "trusted atom external(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         cover \"positive\": x > 0;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let classification = atom_assurance(certificate_atom(&certificate, "external"));
    assert_eq!(classification["partial_correctness"]["status"], "trusted");
    assert_eq!(classification["covers"][0]["status"], "not_checked");
    assert_eq!(classification["success_witness"]["status"], "not_checked");
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("trusted_or_assumed_boundary:trusted_atom"));
}

#[test]
fn transitive_loop_free_static_call_closure_is_positive_structural_evidence() {
    let dir = TestDir::new("termination_positive_transitive");
    dir.write(
        "atom leaf(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n\
         atom root(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: leaf(x);\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for name in ["leaf", "root"] {
        let classification = atom_assurance(certificate_atom(&certificate, name));
        assert_eq!(classification["termination"]["status"], "proven");
        assert_eq!(
            classification["termination"]["basis"],
            "mumei.structural-termination/loop-free-static-dag/v1"
        );
    }
    let root = atom_assurance(certificate_atom(&certificate, "root"));
    assert!(root["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("transitive_static_call_closure=leaf"));
}

#[test]
fn imported_dotted_static_call_closure_is_positive_structural_evidence() {
    let dir = TestDir::new("termination_positive_imported_dotted");
    std::fs::write(
        dir.path().join("dep.mm"),
        "atom leaf(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n",
    )
    .expect("write dependency fixture");
    dir.write(
        "import \"dep\" as dep;\n\
         atom root(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: dep.leaf(x);\n",
    );
    let dependency_output = dir.run(&["verify", "--proof-cert", "dep.mm"]);
    assert!(
        dependency_output.status.success(),
        "dependency verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&dependency_output.stdout),
        String::from_utf8_lossy(&dependency_output.stderr)
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let classification = atom_assurance(certificate_atom(&certificate, "root"));
    assert_eq!(classification["termination"]["status"], "proven");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("transitive_static_call_closure=dep::leaf"));
}

#[test]
fn missing_import_certificate_is_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_missing_import_certificate");
    std::fs::write(
        dir.path().join("dep.mm"),
        "atom leaf(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n",
    )
    .expect("write dependency fixture");
    dir.write(
        "import \"dep\" as dep;\n\
         atom root(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: dep.leaf(x);\n",
    );
    let (_output, certificate) = dir.verify_certificate(&[]);
    let classification = atom_assurance(certificate_atom(&certificate, "root"));
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("unproven_import_boundary"));
}

#[test]
fn imported_dotted_transitive_loop_is_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_imported_dotted_transitive_loop");
    std::fs::write(
        dir.path().join("dep.mm"),
        "atom looping(n: i64) -> i64\n\
         requires: n >= 0;\n\
         ensures: result == 0;\n\
         body: {\n\
           while n > 0 invariant: n >= 0 decreases: n {\n\
             n = n - 1;\n\
           }\n\
           n\n\
         };\n\
         atom leaf(n: i64) -> i64\n\
         requires: n >= 0;\n\
         ensures: result == 0;\n\
         body: looping(n);\n",
    )
    .expect("write dependency fixture");
    dir.write(
        "import \"dep\" as dep;\n\
         atom root(n: i64) -> i64\n\
         requires: n >= 0;\n\
         ensures: result == 0;\n\
         body: dep.leaf(n);\n",
    );
    let dependency_output = dir.run(&["verify", "--proof-cert", "dep.mm"]);
    assert!(
        dependency_output.status.success(),
        "dependency verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&dependency_output.stdout),
        String::from_utf8_lossy(&dependency_output.stderr)
    );
    let (_output, certificate) = dir.verify_certificate(&[]);
    let classification = atom_assurance(certificate_atom(&certificate, "root"));
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("loop"));
}

#[test]
fn loops_are_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_loop_negative");
    dir.write(
        "atom count(n: i64) -> i64\n\
         requires: n >= 0;\n\
         ensures: result == 0;\n\
         body: {\n\
           while n > 0 invariant: n >= 0 decreases: n {\n\
             n = n - 1;\n\
           }\n\
           n\n\
         };\n",
    );
    let (_output, certificate) = dir.verify_certificate(&[]);
    let classification = atom_assurance(certificate_atom(&certificate, "count"));
    assert_ne!(classification["termination"]["status"], "proven");
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("loop"));
}

#[test]
fn recursion_and_call_cycles_are_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_cycle_negative");
    dir.write(
        "atom a(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: b(x);\n\
         atom b(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: a(x);\n",
    );
    let (_output, certificate) = dir.verify_certificate(&[]);
    for name in ["a", "b"] {
        let classification = atom_assurance(certificate_atom(&certificate, name));
        assert_ne!(classification["termination"]["status"], "proven");
    }
}

#[test]
fn callback_parameter_colliding_with_a_static_name_is_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_callback_shadow");
    dir.write(
        "atom leaf(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n\
         \n\
         atom root(leaf: atom_ref(i64) -> i64, x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: leaf(x);\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let atom = certificate_atom(&certificate, "root");
    assert_eq!(atom["status"], "verified");
    let classification = atom_assurance(atom);
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("dynamic_or_first_class_call"));
}

#[test]
fn primitive_name_collision_is_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_primitive_collision");
    dir.write(
        "atom len(xs: [i64]) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: 0;\n\
         atom root(xs: [i64]) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: len(xs);\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let classification = atom_assurance(certificate_atom(&certificate, "root"));
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("unresolved_or_uninspectable_call:len"));
}

#[test]
fn unresolved_dependencies_are_not_structural_termination_evidence() {
    let dir = TestDir::new("termination_unknown_dependency");
    dir.write(
        "atom root(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: missing(x);\n",
    );
    let (_output, certificate) = dir.verify_certificate(&[]);
    let classification = atom_assurance(certificate_atom(&certificate, "root"));
    assert_eq!(classification["termination"]["status"], "not_claimed");
    assert!(classification["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("unresolved_or_uninspectable_call:missing"));
}

#[test]
fn structural_termination_does_not_upgrade_failed_partial_correctness() {
    let dir = TestDir::new("termination_partial_failure_independence");
    dir.write(
        "atom wrong(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + 1;\n\
         body: x;\n",
    );
    let (output, certificate) = dir.verify_certificate(&[]);
    assert_eq!(output.status.code(), Some(1));
    let atom = certificate_atom(&certificate, "wrong");
    assert_eq!(atom["status"], "failed");
    let classification = atom_assurance(atom);
    assert_eq!(classification["termination"]["status"], "proven");
    assert_eq!(classification["partial_correctness"]["status"], "rejected");
    assert_ne!(classification["success_witness"]["status"], "exists");
    assert_ne!(classification["partial_correctness"]["status"], "proven");
}
