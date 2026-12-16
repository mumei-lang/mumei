use serde_json::Value;
use std::{
    path::PathBuf,
    process::{Command, Output},
};

const LIST_SOURCE: &str = include_str!("../std/list.mm");

const CALLERS: &str = r#"
import "std/list" as list;

atom min_index_caller(arr: [i64], n: i64)
requires: n >= 1 && len(arr) >= n;
ensures: arr[result] <= arr[0];
body: {
    list.fold_min_index(arr, n)
};

atom max_index_caller(arr: [i64], n: i64)
requires: n >= 1 && len(arr) >= n;
ensures: arr[result] >= arr[0];
body: {
    list.fold_max_index(arr, n)
};
"#;

struct Run {
    dir: PathBuf,
    output: Output,
    certificate: Option<Value>,
    text: String,
}

impl Run {
    fn code(&self) -> Option<i32> {
        self.output.status.code()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fold_index_source() -> &'static str {
    let start = LIST_SOURCE
        .find("atom fold_min_index")
        .expect("fold_min_index in std/list.mm");
    let end = LIST_SOURCE[start..]
        .find("// --- FoldAll")
        .map(|offset| start + offset)
        .expect("fold_all_gte follows the index folds");
    &LIST_SOURCE[start..end]
}

fn replace_once(source: &str, from: &str, to: &str) -> String {
    assert_eq!(
        source.matches(from).count(),
        1,
        "expected one occurrence of {from:?}"
    );
    source.replacen(from, to, 1)
}

mod std_proof_support;

fn verify(name: &str, source: &str, args: &[&str]) -> Run {
    let dir = std::env::temp_dir().join(format!(
        "mumei_std_fold_index_{}_{}_{}",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let home = dir.join("home");
    let cache = home.join(".cache");
    std::fs::create_dir_all(&cache).expect("create isolated HOME");
    let fixture = dir.join("main.mm");
    let certificate_path = dir.join("proof.json");
    std::fs::write(&fixture, source).expect("write Mumei fixture");

    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command.env_remove("MUMEI_PROOF_BUNDLE");
    let proof = source
        .contains("import \"std/list\"")
        .then(|| std_proof_support::bundle_for("list"));
    if let Some((_, bundle)) = &proof {
        command.env("MUMEI_PROOF_BUNDLE", bundle);
    }
    let output = command
        .arg("verify")
        .arg("--json")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&certificate_path)
        .args(args)
        .arg(&fixture)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &cache)
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_STD_PATH")
        .env_remove("MUMEI_VERIFICATION_TIMEOUT_MS")
        .current_dir(&dir)
        .output()
        .expect("run mumei verify");
    let certificate = std::fs::read(&certificate_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Run {
        dir,
        output,
        certificate,
        text,
    }
}

fn certificate_atom<'a>(run: &'a Run, name: &str) -> &'a Value {
    run.certificate
        .as_ref()
        .and_then(|certificate| certificate["atoms"].as_array())
        .and_then(|atoms| atoms.iter().find(|atom| atom["name"] == name))
        .unwrap_or_else(|| panic!("missing certificate for {name}:\n{}", run.text))
}

fn assert_atom_verified(run: &Run, name: &str) {
    assert_eq!(run.code(), Some(0), "expected verified:\n{}", run.text);
    assert_eq!(
        certificate_atom(run, name)["status"],
        "verified",
        "{}",
        run.text
    );
    assert_eq!(
        certificate_atom(run, name)["z3_check_result"],
        "unsat",
        "{}",
        run.text
    );
}

fn assert_atom_rejected(run: &Run, name: &str) {
    assert_eq!(run.code(), Some(1), "expected rejection:\n{}", run.text);
    assert_ne!(
        certificate_atom(run, name)["status"],
        "verified",
        "{}",
        run.text
    );
}

#[test]
fn std_list_verifies_the_min_and_max_index_contracts() {
    let run = verify("std_list", LIST_SOURCE, &[]);
    assert_atom_verified(&run, "fold_min_index");
    assert_atom_verified(&run, "fold_max_index");
}

#[test]
fn min_and_max_index_contracts_propagate_to_callers() {
    let run = verify("callers", CALLERS, &[]);
    assert_atom_verified(&run, "min_index_caller");
    assert_atom_verified(&run, "max_index_caller");
}

#[test]
fn hand_body_mutants_of_both_index_folds_are_rejected() {
    let source = fold_index_source();
    let mutants = [
        (
            "min_non_strict",
            "arr[i] < arr[min_idx]",
            "arr[i] <= arr[min_idx]",
            "fold_min_index",
        ),
        (
            "min_reversed",
            "arr[i] < arr[min_idx]",
            "arr[i] > arr[min_idx]",
            "fold_min_index",
        ),
        (
            "min_no_update",
            "if arr[i] < arr[min_idx] { min_idx = i } else { min_idx = min_idx };",
            "min_idx = min_idx;",
            "fold_min_index",
        ),
        (
            "min_bad_initial_index",
            "let min_idx = 0;",
            "let min_idx = 1;",
            "fold_min_index",
        ),
        (
            "min_empty_case_zero",
            "if n == 0 { 0 - 1 }\n    else {\n        let min_idx = 0;",
            "if n == 0 { 0 }\n    else {\n        let min_idx = 0;",
            "fold_min_index",
        ),
        (
            "max_non_strict",
            "arr[i] > arr[max_idx]",
            "arr[i] >= arr[max_idx]",
            "fold_max_index",
        ),
        (
            "max_reversed",
            "arr[i] > arr[max_idx]",
            "arr[i] < arr[max_idx]",
            "fold_max_index",
        ),
        (
            "max_empty_case_zero",
            "if n == 0 { 0 - 1 }\n    else {\n        let max_idx = 0;",
            "if n == 0 { 0 }\n    else {\n        let max_idx = 0;",
            "fold_max_index",
        ),
    ];

    for (name, original, replacement, atom) in mutants {
        let mutant = replace_once(source, original, replacement);
        let run = verify(name, &mutant, &[]);
        assert_atom_rejected(&run, atom);
    }
}

#[test]
fn min_and_max_index_contracts_pass_the_vacuity_check() {
    let run = verify("vacuity", fold_index_source(), &["--enable-vacuity-check"]);
    assert_atom_verified(&run, "fold_min_index");
    assert_atom_verified(&run, "fold_max_index");
    assert!(
        !run.text.contains("Specification is vacuous"),
        "unexpected vacuity result:\n{}",
        run.text
    );
}
