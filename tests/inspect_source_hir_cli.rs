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
            "mumei_inspect_source_hir_{label}_{}_{}",
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, source: &str) {
        std::fs::write(self.path().join(name), source).expect("write fixture");
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(args)
            .current_dir(self.path())
            .output()
            .expect("run mumei")
    }

    fn inspect(&self, file: &str) -> Output {
        self.run(&["inspect-source-hir", file, "--format", "json"])
    }

    fn inspect_json(&self, file: &str) -> Value {
        let output = self.inspect(file);
        assert!(
            output.status.success(),
            "inspect-source-hir failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "invalid JSON ({error}):\n{}",
                String::from_utf8_lossy(&output.stdout)
            )
        })
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pure_source() -> &'static str {
    "type Nat = i64 where value >= 0;\n\
     atom clamp_positive(x: Nat, limit: i64) -> i64\n\
       requires: x >= 0 && limit >= 0;\n\
       ensures: result >= 0;\n\
       cover: x <= limit;\n\
       body: {\n\
         let excess = x - limit;\n\
         let zero = 0;\n\
         if excess > 0 {\n\
           x - excess\n\
         } else {\n\
           x + zero\n\
         }\n\
       }\n"
}

fn first_atom(report: &Value) -> &Value {
    &report["atoms"].as_array().expect("atoms array")[0]
}

#[test]
fn pure_scalar_fragment_reports_checked_edge_and_recheck_procedure() {
    let dir = TestDir::new("checked");
    dir.write("pure.mm", pure_source());
    let first = dir.inspect_json("pure.mm");
    let second = dir.inspect_json("pure.mm");
    assert_eq!(first, second);
    assert_eq!(
        first["schema_version"],
        "mumei.source-hir-correspondence/v1"
    );
    assert_eq!(first["profile"]["name"], "mumei.source-hir-pure-scalar/v1");
    assert!(first["boundary"]
        .as_str()
        .unwrap()
        .contains("not semantic equivalence"));
    assert_eq!(first["summary"]["checked"], 1);
    assert_eq!(first["summary"]["unsupported"], 0);

    let atom = first_atom(&first);
    assert_eq!(atom["status"], "checked");
    assert_eq!(atom["admission"]["status"], "in_profile");
    let check_names = atom["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|check| check["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        check_names,
        vec![
            "identity_binding",
            "signature",
            "refinement_domain",
            "contract_clauses",
            "body"
        ]
    );
    assert!(atom["checks"].as_array().unwrap().iter().all(
        |check| check["status"] == "pass" && check["mismatches"].as_array().unwrap().is_empty()
    ));
    assert_eq!(
        atom["identity"]["canonical_contract_hash_algorithm"],
        "sha256(canonical-contract-json-v1)"
    );
    assert_eq!(
        atom["identity"]["hir_fingerprint_scope"],
        "compiler_local_hir_representation_not_semantic_equivalence"
    );

    let edge = &atom["transformation_edge"];
    assert_eq!(edge["schema_version"], "mumei.transformation-edge/v1");
    assert_eq!(edge["status"], "checked");
    assert_eq!(edge["relation_kind"], "identity");
    assert_eq!(edge["projection"]["surface"], "source_hir_correspondence");
    assert_eq!(
        edge["from"]["sha256"],
        atom["identity"]["atom_content_hash"]
    );
    assert_eq!(edge["to"]["sha256"], atom["identity"]["hir_fingerprint"]);
    assert!(edge["edge_id"]
        .as_str()
        .unwrap()
        .contains(atom["identity"]["atom_content_hash"].as_str().unwrap()));
    assert!(edge["consumer_recheck"]["procedure"]
        .as_str()
        .unwrap()
        .contains("inspect-source-hir"));
    assert!(edge["evidence"].is_null());
    assert!(atom.get("semantic_equivalence").is_none());
    assert!(atom.get("solver_verdict").is_none());
}

#[test]
fn inspection_does_not_write_cache_or_evidence_files_into_the_input_directory() {
    let dir = TestDir::new("read_only");
    dir.write("pure.mm", pure_source());
    let report = dir.inspect_json("pure.mm");
    assert_eq!(report["summary"]["checked"], 1);
    let entries = std::fs::read_dir(dir.path())
        .expect("read test directory")
        .map(|entry| entry.expect("directory entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(entries, vec![std::ffi::OsString::from("pure.mm")]);
}

#[test]
fn outside_profile_array_fragment_exits_three_and_stays_unsupported() {
    let dir = TestDir::new("unsupported_array");
    dir.write(
        "array.mm",
        "atom pick(x: i64) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: { let xs = [x]; xs[0]; }\n",
    );
    let output = dir.inspect("array.mm");
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    let atom = first_atom(&report);
    assert_eq!(atom["status"], "unsupported");
    assert_eq!(atom["admission"]["status"], "outside_profile");
    assert!(atom["admission"]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason.as_str().unwrap().contains("array_expression")));
    assert_eq!(atom["checks"].as_array().unwrap().len(), 0);
    assert_eq!(atom["transformation_edge"]["status"], "unsupported");
    assert!(atom["transformation_edge"]["excluded_behavior"]
        .as_array()
        .unwrap()
        .iter()
        .any(|excluded| excluded.as_str().unwrap().contains("outside_profile")));
}

#[test]
fn control_flow_effect_and_metadata_features_are_not_partially_checked() {
    let dir = TestDir::new("unsupported_matrix");
    dir.write(
        "features.mm",
        "atom loopy(x: i64) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: { while x > 0 invariant: x >= 0 { x = x - 1 }; x; }\n\
         atom quantified(x: i64) -> i64\n\
         requires: forall(i, 0, x, i >= 0);\n\
         ensures: true;\n\
         body: x;\n\
         atom implicit(x: i64)\n\
         requires: true;\n\
         ensures: true;\n\
         body: x;\n",
    );
    let output = dir.inspect("features.mm");
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["summary"]["total_atoms"], 3);
    assert_eq!(report["summary"]["unsupported"], 3);
    assert_eq!(report["summary"]["checked"], 0);
    assert!(report["atoms"].as_array().unwrap().iter().all(|atom| {
        atom["status"] == "unsupported" && atom["checks"].as_array().unwrap().is_empty()
    }));
}

#[test]
fn unresolved_refined_type_is_unchecked_and_non_i64_scalar_is_unsupported() {
    let dir = TestDir::new("unchecked_and_width");
    dir.write(
        "types.mm",
        "atom unknown(x: Missing) -> i64
         requires: true;
         ensures: true;
         body: x;
         atom wide(x: u64) -> u64
         requires: true;
         ensures: true;
         body: x;
",
    );
    let output = dir.inspect("types.mm");
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["summary"]["unchecked"], 1);
    assert_eq!(report["summary"]["unsupported"], 1);
    let atoms = report["atoms"].as_array().unwrap();
    assert_eq!(atoms[0]["status"], "unchecked");
    assert_eq!(atoms[0]["transformation_edge"]["status"], "unchecked");
    assert!(atoms[0]["admission"]["unavailable_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason
            .as_str()
            .unwrap()
            .contains("type_declaration_unavailable")));
    assert_eq!(atoms[1]["status"], "unsupported");
    assert!(atoms[1]["admission"]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason.as_str().unwrap().contains("non_scalar_type")));
}

#[test]
fn unused_generic_atom_is_visible_as_unsupported_instead_of_disappearing() {
    let dir = TestDir::new("unused_generic");
    dir.write(
        "generic.mm",
        "atom id<T>(x: T) -> T
         requires: true;
         ensures: result == x;
         body: x;
",
    );
    let output = dir.inspect("generic.mm");
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["summary"]["total_atoms"], 1);
    assert_eq!(report["summary"]["unsupported"], 1);
    let atom = first_atom(&report);
    assert_eq!(atom["identity"]["name"], "id");
    assert!(atom["admission"]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason.as_str().unwrap().contains("generic_or_where_bound")));
}

#[test]
fn simple_bool_and_refinement_chain_are_inside_the_scalar_domain() {
    let dir = TestDir::new("bool_refined");
    dir.write(
        "bool.mm",
        "type NonNegative = i64 where value >= 0;\n\
         type SmallNonNegative = NonNegative where value < 10;\n\
         atom both(x: SmallNonNegative, flag: bool) -> bool\n\
         requires: x >= 0 && x < 10;\n\
         ensures: result == true;\n\
         body: if flag { true } else { x < 10 }\n",
    );
    let output = dir.inspect("bool.mm");
    assert!(
        output.status.success(),
        "stdout {}\nstderr {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["summary"]["checked"], 1);
    let atom = first_atom(&report);
    assert_eq!(atom["status"], "checked");
    assert!(atom["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["name"] == "refinement_domain")
        .is_some_and(|check| check["status"] == "pass"));
}

#[test]
fn imported_refined_type_resolution_is_used_without_listing_imported_atoms() {
    let dir = TestDir::new("imported_refined");
    dir.write(
        "lib.mm",
        "type Nat = i64 where value >= 0;\n\
         atom helper(x: i64) -> i64\n\
         requires: true;\n\
         ensures: true;\n\
         body: x;\n",
    );
    dir.write(
        "main.mm",
        "import \"lib\" as lib;\n\
         atom positive(x: Nat) -> i64\n\
         requires: x >= 0;\n\
         ensures: result >= 0;\n\
         body: x;\n",
    );
    let report = dir.inspect_json("main.mm");
    assert_eq!(report["summary"]["total_atoms"], 1);
    assert_eq!(report["summary"]["checked"], 1);
    let atom = first_atom(&report);
    assert_eq!(atom["identity"]["name"], "positive");
    assert_eq!(atom["status"], "checked");
    assert!(atom["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["name"] == "refinement_domain")
        .is_some_and(|check| check["status"] == "pass"));
}

#[test]
fn comparison_chain_and_parentheses_normalize_without_false_mismatch() {
    let dir = TestDir::new("normalization");
    dir.write(
        "normal.mm",
        "atom bounded(x: i64) -> i64\n\
         requires: 0 <= x && x < 10;\n\
         ensures: (result == x);\n\
         body: (x);\n",
    );
    let output = dir.inspect("normal.mm");
    assert!(
        output.status.success(),
        "stdout {}\nstderr {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(first_atom(&report)["status"], "checked");
}

#[test]
fn nested_if_blocks_with_lets_are_checked_inside_the_profile() {
    let dir = TestDir::new("nested_if_blocks");
    dir.write(
        "nested.mm",
        "atom choose(x: i64) -> i64
         requires: true;
         ensures: result >= 0;
         body: if x > 0 {
           let positive = x;
           positive
         } else {
           let zero = 0;
           zero
         }
",
    );
    let output = dir.inspect("nested.mm");
    assert!(
        output.status.success(),
        "stdout {}
stderr {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(first_atom(&report)["status"], "checked");
}

#[test]
fn scalar_impl_method_uses_qualified_canonical_identity_without_false_mismatch() {
    let dir = TestDir::new("impl_method");
    dir.write(
        "impl.mm",
        "struct Marker { value: i64 }
         impl Marker {
           atom twice(x: i64) -> i64
             requires: x >= 0;
             ensures: result >= 0;
             body: x + x;
         }
",
    );
    let report = dir.inspect_json("impl.mm");
    let atom = first_atom(&report);
    assert_eq!(atom["identity"]["name"], "Marker::twice");
    assert_eq!(atom["status"], "checked");
    assert!(atom["checks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|check| check["status"] == "pass"));
    assert!(atom["transformation_edge"]["edge_id"]
        .as_str()
        .unwrap()
        .contains("Marker::twice"));
}

#[test]
fn text_format_reports_summary_and_uses_fail_closed_exit_code() {
    let dir = TestDir::new("text");
    dir.write(
        "outside.mm",
        "atom implicit(x: i64)\n\
         requires: true;\n\
         ensures: true;\n\
         body: x;\n",
    );
    let output = dir.run(&["inspect-source-hir", "outside.mm"]);
    assert_eq!(output.status.code(), Some(3));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("source-HIR correspondence inspection"));
    assert!(stdout.contains("outside profile"));
    assert!(
        stdout.contains("summary: 1 total, 0 checked, 0 unchecked, 1 unsupported, 0 inconsistent")
    );
}

#[test]
fn file_without_atoms_is_inconclusive_instead_of_vacuously_checked() {
    let dir = TestDir::new("no_atoms");
    dir.write(
        "types.mm",
        "type Nat = i64 where value >= 0;
",
    );
    let output = dir.inspect("types.mm");
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).expect("json report");
    assert_eq!(report["summary"]["total_atoms"], 0);
    assert_eq!(report["summary"]["checked"], 0);
}

#[test]
fn directory_input_is_usage_error() {
    let dir = TestDir::new("directory");
    let output = dir.run(&["inspect-source-hir", ".", "--format", "json"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a directory"));
}

#[test]
fn malformed_input_is_input_error_not_correspondence_success() {
    let dir = TestDir::new("malformed");
    dir.write("bad.mm", "atom broken(x: i64) -> i64\n  inputs: x\n");
    let output = dir.inspect("bad.mm");
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).is_empty());
}

#[test]
fn hash_identities_are_sha256_and_do_not_claim_semantic_equivalence() {
    let dir = TestDir::new("hash_boundaries");
    dir.write("pure.mm", pure_source());
    let report = dir.inspect_json("pure.mm");
    let atom = first_atom(&report);
    let identity = &atom["identity"];
    for field in [
        "atom_content_hash",
        "canonical_contract_hash",
        "hir_fingerprint",
    ] {
        let value = identity[field].as_str().expect("hash string");
        assert_eq!(value.len(), 64, "{field}");
        assert!(value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));
    }
    assert!(identity["canonical_contract_hash_scope"]
        .as_str()
        .unwrap()
        .ends_with("not_semantic_equivalence"));
    assert!(identity["hir_fingerprint_scope"]
        .as_str()
        .unwrap()
        .ends_with("not_semantic_equivalence"));
    assert!(!report["boundary"].as_str().unwrap().contains("proof acceptance, termination evidence, runtime correctness evidence, or certificate validation; semantic equivalence established"));
}
