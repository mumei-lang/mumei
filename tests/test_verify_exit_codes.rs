//! Exit-code contract of `mumei verify` (see docs/CLI.md "Exit codes").
//!
//! `0` / `1` are verdicts; `3` / `4` / `5` mean the verifier reached no
//! verdict (inconclusive solver, unreadable input, internal failure) and must
//! be distinguishable from a caught counterexample without parsing the summary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const EXIT_VERIFIED: i32 = 0;
const EXIT_REJECTED: i32 = 1;
const EXIT_USAGE_ERROR: i32 = 2;
const EXIT_INCONCLUSIVE: i32 = 3;
const EXIT_INPUT_ERROR: i32 = 4;
const EXIT_INTERNAL_ERROR: i32 = 5;

const VERIFIED_SRC: &str = r#"
atom inc(x: Int) -> Int {
  ensures: result == x + 1;
  body: { x + 1 }
}
"#;

const REJECTED_SRC: &str = r#"
atom inc(x: Int) -> Int {
  ensures: result == x + 2;
  body: { x + 1 }
}
"#;

const UNKNOWN_SRC: &str = r#"
atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
body: { 0 };
"#;

/// Z3 finds a model, but the counterexample replay flags it as spurious: the
/// body calls a `trusted` atom whose result Z3 treats as unconstrained, so the
/// model is not a confirmed violation of the Mumei semantics.
const SPURIOUS_SRC: &str = r#"
trusted atom mystery(x: i64) -> i64
requires: true;
ensures: true;
body: { 0 };

atom uses_mystery(x: i64) -> i64
requires: x >= 0;
ensures: result >= 0;
body: { mystery(x) };
"#;

fn temp_dir(name: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mumei_exit_codes_{name}_{}_{}",
        std::process::id(),
        nonce
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, source).expect("write fixture");
    path
}

fn verify(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify: {err}"))
}

fn combined_output(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn assert_exit(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "unexpected exit code\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn confirmed_body_violations_without_a_specific_failure_type_are_refuted() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source, diagnostic) in [
        (
            "array.mm",
            "atom bad() -> i64 ensures: result >= 0; body: { let a = [1, 2, 3]; a[3] };",
            "Out-of-Bounds",
        ),
        (
            "refinement.mm",
            "type Pos = i64 where v > 0; atom bad() -> Pos ensures: true; body: 0;",
            "refinement is not satisfied",
        ),
    ] {
        write(dir.path(), name, source);
        let output = verify(dir.path(), &["--json", name]);
        assert_exit(&output, EXIT_REJECTED);
        let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(payload["outcome_class"], "refuted", "{payload:#}");
        assert!(payload["raw_reason"].as_str().unwrap().contains(diagnostic));
    }
}

#[test]
fn verified_program_exits_zero() {
    let dir = temp_dir("verified");
    write(&dir, "ok.mm", VERIFIED_SRC);
    assert_exit(&verify(&dir, &["ok.mm"]), EXIT_VERIFIED);
}

const UNPROVEN_DEPENDENCY: &str = r#"
atom dep(x: i64) -> i64
ensures: result == x + 1;
body: x;
"#;

const DEPENDENT_ATOM: &str = r#"
atom caller(x: i64) -> i64
ensures: result == x + 1;
body: dep(x);
"#;

mod std_proof_support;

#[test]
fn sorted_map_verifies_with_a_bounded_array_certificate() {
    let (proof, bundle) = std_proof_support::bundle_for("container/bounded_array");
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("std/container/sorted_map.mm");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(proof.path())
        .env("MUMEI_PROOF_BUNDLE", bundle)
        .args(["verify", "--json"])
        .arg(source)
        .output()
        .expect("verify sorted_map with its import certificate");
    assert_exit(&output, EXIT_VERIFIED);
}

#[test]
fn std_certificate_generator_retries_imports_with_generated_evidence() {
    let tree = tempfile::tempdir().unwrap();
    let tree = tree.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::create_dir_all(tree.join("std/container")).unwrap();
    for source in [
        "std/core.mm",
        "std/container/bounded_array.mm",
        "std/container/sorted_map.mm",
    ] {
        std::fs::copy(repo.join(source), tree.join(source)).unwrap();
    }
    write(tree, "std/invalid.mm", "atom invalid(");
    let output = Command::new("python3")
        .arg(repo.join("scripts/generate_std_certs.py"))
        .args(["--mumei-bin", env!("CARGO_BIN_EXE_mumei")])
        .args(["--certs-dir", "certs", "--bundle", "bundle.json"])
        .current_dir(tree)
        .output()
        .expect("generate std certificates");
    assert_exit(&output, EXIT_VERIFIED);
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(log.contains("std/container/sorted_map.mm: exit 3"), "{log}");
    assert!(log.contains("std/container/sorted_map.mm: exit 0"), "{log}");
    assert!(log.contains("std/invalid.mm: exit 4"), "{log}");
    assert!(!tree.join("certs/invalid.proof.json").exists());
    let cert: serde_json::Value = serde_json::from_slice(
        &std::fs::read(tree.join("certs/container/sorted_map.proof.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(cert["all_verified"], true);
}

#[test]
fn uncertified_import_cannot_make_a_caller_successful() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "caller.mm",
        &format!("import \"dep\";\n{DEPENDENT_ATOM}"),
    );
    assert_exit(&verify(dir, &["dep.mm"]), EXIT_REJECTED);

    for _ in 0..2 {
        let output = verify(dir, &["--json", "caller.mm"]);
        assert_exit(&output, EXIT_INCONCLUSIVE);
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "unverifiable");
        assert_eq!(json["exit_code"], EXIT_INCONCLUSIVE);
        assert!(json["diagnostics"].to_string().contains("dep"));
    }

    write(
        dir,
        "unused.mm",
        &format!("import \"dep\";\n{VERIFIED_SRC}"),
    );
    assert_exit(&verify(dir, &["unused.mm"]), EXIT_VERIFIED);
}

#[test]
fn uncertified_prelude_contract_is_not_accepted_even_in_strict_mode() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    std::fs::create_dir(dir.join("std")).unwrap();
    write(dir, "std/prelude.mm", UNPROVEN_DEPENDENCY);
    write(dir, "caller.mm", DEPENDENT_ATOM);
    let output = verify(dir, &["--json", "caller.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "unverifiable");
    assert!(json["diagnostics"].to_string().contains("dep"));

    let strict = verify(dir, &["--strict-imports", "--json", "caller.mm"]);
    assert_exit(&strict, EXIT_INPUT_ERROR);
    let json: serde_json::Value = serde_json::from_slice(&strict.stdout).unwrap();
    assert_eq!(json["status"], "input_error");
    assert!(json["diagnostics"].to_string().contains("prelude"));

    write(dir, "unused.mm", VERIFIED_SRC);
    assert_exit(
        &verify(dir, &["--strict-imports", "unused.mm"]),
        EXIT_VERIFIED,
    );
}

#[test]
fn strict_prelude_import_certificate_is_required_only_when_used() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    std::fs::create_dir(dir.join("std")).unwrap();
    write(dir, "std/local.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "std/prelude.mm",
        "import \"local\";\natom from_prelude(x: i64) -> i64\nensures: result == x + 1;\nbody: dep(x);\n",
    );
    write(dir, "unused.mm", VERIFIED_SRC);
    assert_exit(
        &verify(dir, &["--strict-imports", "unused.mm"]),
        EXIT_VERIFIED,
    );

    for callee in ["dep", "from_prelude"] {
        write(
            dir,
            "used.mm",
            &DEPENDENT_ATOM.replace("dep(x)", &format!("{callee}(x)")),
        );
        let output = verify(dir, &["--strict-imports", "--json", "used.mm"]);
        assert_exit(&output, EXIT_INPUT_ERROR);
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "input_error");
        assert_eq!(json["diagnostics"][0]["code"], "unproven_prelude");
        assert!(json["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains(callee));
    }

    write(
        dir,
        "explicit.mm",
        &format!("import \"std/local\";\n{VERIFIED_SRC}"),
    );
    let output = verify(dir, &["--strict-imports", "--json", "explicit.mm"]);
    assert_exit(&output, EXIT_INPUT_ERROR);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["diagnostics"][0]["code"], "input_error");
    assert!(json["diagnostics"][0]["message"]
        .as_str()
        .unwrap()
        .contains("no proof certificate"));
}

#[test]
fn rejection_takes_precedence_over_uncertified_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    std::fs::create_dir(dir.join("std")).unwrap();
    write(dir, "std/prelude.mm", UNPROVEN_DEPENDENCY);
    for (body, ensures, exit, status) in [
        ("dep()", "result == x + 1", EXIT_REJECTED, "failed"),
        ("dep(x)", "result != x + 1", EXIT_REJECTED, "failed"),
        (
            "if x > 0 { dep(x) }",
            "result == x + 1",
            EXIT_INPUT_ERROR,
            "input_error",
        ),
    ] {
        write(
            dir,
            "caller.mm",
            &format!("atom caller(x: i64) -> i64\nensures: {ensures};\nbody: {body};\n"),
        );
        for args in [
            vec!["--json", "caller.mm"],
            vec!["--strict-imports", "--json", "caller.mm"],
        ] {
            let output = verify(dir, &args);
            assert_exit(&output, exit);
            let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(json["status"], status);
            assert_eq!(json["exit_code"], exit);
            assert!(!json["diagnostics"].to_string().contains("unproven_import"));
        }
    }
}

#[test]
fn uncertified_aliased_import_is_reported_by_transitive_callers() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "caller.mm",
        r#"
import "dep" as lib;
atom intermediate(x: i64) -> i64
ensures: result == x + 1;
body: lib.dep(x);

atom downstream(x: i64) -> i64
ensures: result == x + 1;
body: intermediate(x);

atom unrelated(x: i64) -> i64
ensures: result == x;
body: x;
"#,
    );
    let output = verify(dir, &["--json", "caller.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "unverifiable");
    assert_eq!(json["unverifiable"], 2);
    assert_eq!(json["verified"], 1);
    for name in ["intermediate", "downstream"] {
        assert!(json["diagnostics"].as_array().unwrap().iter().any(|d| {
            d["atom"] == name
                && d["code"] == "unproven_import"
                && d["message"].as_str().unwrap().contains("lib::dep")
        }));
    }
}

#[test]
fn removed_prelude_certificate_is_not_hidden_by_a_warm_cache() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    std::fs::create_dir(dir.join("std")).unwrap();
    write(
        dir,
        "std/prelude.mm",
        &UNPROVEN_DEPENDENCY.replace("body: x;", "body: x + 1;"),
    );
    assert_exit(
        &verify(
            dir,
            &[
                "--proof-cert",
                "--output",
                "std/.proof-cert.json",
                "std/prelude.mm",
            ],
        ),
        EXIT_VERIFIED,
    );
    write(dir, "caller.mm", DEPENDENT_ATOM);
    assert_exit(
        &verify(dir, &["--strict-imports", "caller.mm"]),
        EXIT_VERIFIED,
    );
    std::fs::remove_file(dir.join("std/.proof-cert.json")).unwrap();
    assert_exit(&verify(dir, &["caller.mm"]), EXIT_INCONCLUSIVE);
}

#[test]
fn uncertified_import_cannot_be_hidden_behind_an_atom_reference() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "caller.mm",
        r#"
import "dep";
atom caller(x: i64) -> i64
ensures: result == result;
body: { let cb = atom_ref(dep); call(cb, x) };
"#,
    );
    let output = verify(dir, &["--json", "caller.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "unverifiable");
    assert_eq!(json["diagnostics"][0]["code"], "unproven_import");
}

#[test]
fn uncertified_import_in_a_resource_invariant_is_reported_at_acquire() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "resource.mm",
        r#"
import "dep";
resource counter { value: i64 } priority: 1 mode: exclusive invariant: dep(counter.value) > counter.value;

atom caller() -> i64
ensures: result == 1;
body: { acquire counter { 1 } };

atom unrelated() -> i64
ensures: result == 1;
body: 1;
"#,
    );
    let output = verify(dir, &["--json", "resource.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "unverifiable");
    assert_eq!(json["verified"], 1);
    assert_eq!(json["unverifiable"], 1);
    assert_eq!(json["diagnostics"][0]["atom"], "caller");
    assert_eq!(json["diagnostics"][0]["code"], "unproven_import");
}

#[test]
fn reacquiring_a_resource_inside_its_invariant_terminates_the_import_scan() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "resource.mm",
        r#"
import "dep";
resource counter { value: i64 } priority: 1 mode: exclusive invariant: { acquire counter { dep(counter.value) > counter.value } };
atom caller() -> i64
ensures: result == 1;
body: { acquire counter { 1 } };
"#,
    );
    let output = verify(dir, &["--json", "resource.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["diagnostics"][0]["code"], "unproven_import");
}

#[test]
fn uncertified_import_in_type_associated_clauses_is_not_hidden() {
    for (tag, source, atom) in [
        (
            "struct_invariant",
            r#"import "dep";
struct Box { x: i64, invariant: dep(self.x) > self.x }
atom use_box(b: Box) -> i64
ensures: result == result;
body: b.x;
"#,
            "use_box",
        ),
        (
            "nested_struct_invariant",
            r#"import "dep";
struct Inner { x: i64, invariant: dep(self.x) > self.x }
struct Outer { inner: Inner }
atom use_outer(o: Outer) -> i64
ensures: result == result;
body: o.inner.x;
"#,
            "use_outer",
        ),
        (
            "struct_field_constraint",
            r#"import "dep";
struct Box { x: i64 where dep(v) > v }
atom use_box(b: Box) -> i64
ensures: result == result;
body: b.x;
"#,
            "use_box",
        ),
        (
            "struct_literal_invariant",
            r#"import "dep";
struct Box { x: i64, invariant: dep(self.x) == dep(self.x) }
atom use_literal(x: i64) -> i64
ensures: result == x;
body: { let b = Box { x: x }; b.x };
"#,
            "use_literal",
        ),
        (
            "refined_type_constraint",
            r#"import "dep";
type DepPositive = i64 where dep(v) > v;
atom use_refined(x: DepPositive) -> i64
ensures: result == result;
body: x;
"#,
            "use_refined",
        ),
        (
            "enum_payload_refined_type",
            r#"import "dep";
type DepPositive = i64 where dep(v) > v;
enum Boxed { Empty, Full(v: DepPositive) }
atom use_enum(e: Boxed) -> i64
ensures: result == result;
body: match e {
    Boxed::Empty => 0,
    Boxed::Full(v) => v
};
"#,
            "use_enum",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
        write(dir, "caller.mm", source);
        let output = verify(dir, &["--json", "caller.mm"]);
        assert_exit(&output, EXIT_INCONCLUSIVE);
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "unverifiable", "{tag}: {json:#}");
        assert!(
            json["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| {
                    diagnostic["atom"] == atom && diagnostic["code"] == "unproven_import"
                }),
            "{tag}: missing unproven_import for {atom}\n{json:#}"
        );
    }
}

#[test]
fn default_generated_proof_certificate_is_accepted_for_an_import() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(
        dir,
        "dep.mm",
        &UNPROVEN_DEPENDENCY.replace("body: x;", "body: x + 1;"),
    );
    assert_exit(&verify(dir, &["--proof-cert", "dep.mm"]), EXIT_VERIFIED);
    assert!(dir.join("dep.proof.json").exists());
    assert!(!dir.join(".proof-cert.json").exists());
    assert!(!dir.join("proof_certificate.json").exists());
    write(
        dir,
        "caller.mm",
        &format!("import \"dep\";\n{DEPENDENT_ATOM}"),
    );
    for args in [
        vec!["--json", "caller.mm"],
        vec!["--strict-imports", "--json", "caller.mm"],
    ] {
        let output = verify(dir, &args);
        assert_exit(&output, EXIT_VERIFIED);
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "success");
    }
}

#[test]
fn bounded_verify_preserves_certificate_backed_import_trust() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(
        dir,
        "dep.mm",
        &UNPROVEN_DEPENDENCY.replace("body: x;", "body: x + 1;"),
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .arg("verify")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
    };
    assert_exit(&run(&["--proof-cert", "dep.mm"]), EXIT_VERIFIED);
    assert!(dir.join("dep.proof.json").is_file());
    write(
        dir,
        "caller.mm",
        &format!("import \"dep\";\n{DEPENDENT_ATOM}"),
    );

    let bounded_verify = |strict: bool| {
        let mut args = vec!["--json", "--verifier-resource-limit", "5000", "caller.mm"];
        if strict {
            args.push("--strict-imports");
        }
        run(&args)
    };
    let output = bounded_verify(true);
    assert_exit(&output, EXIT_VERIFIED);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "success");
    assert_eq!(json["exit_code"], EXIT_VERIFIED);
    assert_eq!(
        json["verifier_resource"]["checks"],
        serde_json::json!({
            "caller": { "limit": 5000, "exhausted": false, "unknown_retry_fired": false }
        })
    );

    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    let output = bounded_verify(false);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "unverifiable");
    assert_eq!(json["exit_code"], EXIT_INCONCLUSIVE);
    assert!(json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| { entry["atom"] == "caller" && entry["code"] == "unproven_import" }));
    let output = bounded_verify(true);
    assert_exit(&output, EXIT_INPUT_ERROR);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["exit_code"], EXIT_INPUT_ERROR);
    assert!(
        json["diagnostics"].as_array().unwrap().iter().any(|entry| {
            entry["message"].as_str().is_some_and(|message| {
                message.contains("atom 'dep' failed certificate verification")
            })
        }),
        "{json:#}"
    );
}

#[test]
fn malformed_directory_certificate_still_shadows_a_default_source_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(
        dir,
        "dep.mm",
        &UNPROVEN_DEPENDENCY.replace("body: x;", "body: x + 1;"),
    );
    assert_exit(&verify(dir, &["--proof-cert", "dep.mm"]), EXIT_VERIFIED);
    write(
        dir,
        "caller.mm",
        &format!("import \"dep\";\n{DEPENDENT_ATOM}"),
    );
    assert_exit(&verify(dir, &["caller.mm"]), EXIT_VERIFIED);

    write(dir, ".proof-cert.json", "not a certificate");
    let output = verify(dir, &["--json", "caller.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    assert!(combined_output(&output).contains("could not be parsed"));
}

#[test]
fn sibling_imports_find_their_own_local_certificates() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(
        dir,
        "a.mm",
        "atom a() -> i64 ensures: result == 2; body: 2;",
    );
    write(
        dir,
        "b.mm",
        "atom b() -> i64 ensures: result == 3; body: 3;",
    );
    for (source, cert) in [
        ("a.mm", ".proof-cert.json"),
        ("b.mm", "proof_certificate.json"),
    ] {
        assert_exit(
            &verify(dir, &["--proof-cert", "--output", cert, source]),
            EXIT_VERIFIED,
        );
    }
    write(
        dir,
        "caller.mm",
        r#"import "a"; import "b";
atom caller() -> i64 ensures: result == 5; body: a() + b();"#,
    );
    assert_exit(&verify(dir, &["caller.mm"]), EXIT_VERIFIED);
    write(dir, ".proof-cert.json", "not a certificate");
    let output = verify(dir, &["--json", "caller.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    assert!(combined_output(&output).contains("could not be parsed"));
}

#[test]
fn trusted_body_does_not_create_an_unproven_import_dependency() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    write(
        dir,
        "body.mm",
        r#"import "dep";
trusted atom caller(x: i64) -> i64 ensures: result == x; body: dep(x);"#,
    );
    write(
        dir,
        "contract.mm",
        r#"import "dep";
trusted atom caller(x: i64) -> i64 ensures: result == dep(x); body: x;"#,
    );
    let output = verify(dir, &["--json", "body.mm"]);
    assert_exit(&output, EXIT_VERIFIED);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "trusted");
    let output = verify(dir, &["--json", "contract.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    assert!(combined_output(&output).contains("unproven_import"));
}

#[test]
fn local_lambda_shadows_an_import_without_hiding_real_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, "dep.mm", UNPROVEN_DEPENDENCY);
    for (file, body, expected) in [
        ("shadow.mm", "let dep = |a| a + 1\n dep(x)", EXIT_VERIFIED),
        (
            "lambda_body.mm",
            "let dep = |a| dep(a)\n dep(x)",
            EXIT_INCONCLUSIVE,
        ),
        (
            "rebound.mm",
            "let dep = |a| a + 1\n dep = 0\n dep(x)",
            EXIT_INCONCLUSIVE,
        ),
    ] {
        write(
            dir,
            file,
            &format!(
                "import \"dep\";\natom caller(x: i64) -> i64 ensures: result == x + 1; body: {{ {body} }};"
            ),
        );
        let output = verify(dir, &["--json", file]);
        assert_exit(&output, expected);
        if expected == EXIT_INCONCLUSIVE {
            assert!(combined_output(&output).contains("unproven_import"));
        }
    }
}

#[test]
fn counterexample_rejection_keeps_exit_code_one() {
    let dir = temp_dir("rejected");
    write(&dir, "bad.mm", REJECTED_SRC);
    let output = verify(&dir, &["bad.mm"]);
    assert_exit(&output, EXIT_REJECTED);
    let combined = combined_output(&output);
    assert!(
        combined.contains("1 failed"),
        "rejection summary should still report the failed obligation:\n{combined}"
    );
}

#[test]
fn json_summarizes_multiple_inconclusive_atoms_that_write_reports() {
    let mixed_ensures = UNKNOWN_SRC.replace("!= z * z * z;", "!= z * z * z && result > 0;");
    for (source, extra_args, expected_class, expected_failure_type) in [
        (mixed_ensures.as_str(), &[][..], "timeout", None),
        (
            UNKNOWN_SRC,
            &["--verifier-resource-limit", "10000"][..],
            "resource_limit",
            Some("resource_limit"),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let source = format!("{source}{}", source.replace("fermat3", "fermat3_again"));
        write(dir.path(), "case.mm", &source);
        let mut args = vec!["--json", "--report-dir", ".", "case.mm"];
        args.extend_from_slice(extra_args);
        let output = verify(dir.path(), &args);
        assert_exit(&output, EXIT_INCONCLUSIVE);
        let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let report: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("report.json")).expect("last atom writes a report"),
        )
        .unwrap();
        assert_eq!(report["atom"], "fermat3_again", "{report}");
        assert_eq!(report["status"], "inconclusive", "{report}");
        assert_eq!(payload["status"], "inconclusive", "{payload}");
        assert_eq!(payload["exit_code"], EXIT_INCONCLUSIVE, "{payload}");
        assert_eq!(payload["outcome_class"], expected_class, "{payload}");
        assert_eq!(payload["failed"], 2, "{payload}");
        for count in ["verified", "unverifiable", "skipped", "skipped_clauses"] {
            assert_eq!(payload[count], 0, "{count}: {payload}");
        }
        assert_eq!(
            payload["failure_type"].as_str(),
            expected_failure_type,
            "{payload}"
        );
        let diagnostics = payload["diagnostics"].as_array().expect("run diagnostics");
        for name in ["fermat3", "fermat3_again"] {
            assert!(
                diagnostics.iter().any(|entry| entry["atom"] == name),
                "{payload}"
            );
        }
        let feedback = payload["structured_feedback"]
            .as_array()
            .expect("run feedback");
        assert_eq!(feedback.len(), 2, "{payload}");
        for entry in feedback {
            assert_eq!(entry["outcome_class"], expected_class, "{entry}");
            assert_eq!(
                entry["error_type"].as_str(),
                expected_failure_type,
                "{entry}"
            );
        }
    }
}

#[test]
fn json_run_status_matches_exit_code_in_both_atom_orders() {
    let dir = tempfile::tempdir().unwrap();
    let budget = format!(
        "atom deep_arith(x: i64) -> i64 requires: x >= 0 && x < 1000; ensures: result >= x; body: {{ {}x{} }};",
        "(".repeat(500),
        " + 1)".repeat(500)
    );
    let atoms = [
        ("pass", VERIFIED_SRC.replace("inc", "good"), EXIT_VERIFIED, "passed"),
        ("refuted", REJECTED_SRC.to_string(), EXIT_REJECTED, "refuted"),
        ("budget", budget, EXIT_INCONCLUSIVE, "resource_limit"),
        ("timeout", UNKNOWN_SRC.to_string(), EXIT_INCONCLUSIVE, "timeout"),
        (
            "finite",
            "atom ff_zero_eq_zero(p: i64) -> i64 requires: p > 0; ensures: ff_eq(result, 0, p); body: ff_zero(p);".to_string(),
            EXIT_INCONCLUSIVE,
            "unsupported_fragment",
        ),
        (
            "encoding",
            "atom missing(x: Int) -> Int { ensures: result == absent; body: { x } }".to_string(),
            EXIT_REJECTED,
            "encoding_error",
        ),
    ];
    for (i, (name, source, exit, class)) in atoms.iter().enumerate() {
        for (j, (other, other_source, other_exit, other_class)) in atoms.iter().enumerate() {
            let case = dir.path().join(format!("{name}-{other}"));
            std::fs::create_dir(&case).unwrap();
            let source = if i == j {
                source.clone()
            } else {
                format!("{source}\n{other_source}")
            };
            write(&case, "case.mm", &source);
            let output = verify(&case, &["--json", "--report-dir", ".", "case.mm"]);
            let expected_exit = if [*exit, *other_exit].contains(&EXIT_REJECTED) {
                EXIT_REJECTED
            } else {
                (*exit).max(*other_exit)
            };
            assert_exit(&output, expected_exit);
            let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let expected_status = match expected_exit {
                EXIT_VERIFIED => "success",
                EXIT_REJECTED => "failed",
                EXIT_INCONCLUSIVE => "inconclusive",
                _ => unreachable!(),
            };
            assert_eq!(payload["status"], expected_status, "{name}/{other}");
            assert_eq!(payload["exit_code"], expected_exit, "{name}/{other}");
            if i == j {
                assert_eq!(payload["outcome_class"], *class, "{name}");
            } else {
                let feedbacks = payload["atom_feedback"]
                    .as_array()
                    .or_else(|| payload["structured_feedback"].as_array())
                    .expect("mixed atoms retain per-atom feedback");
                let classes: Vec<_> = [*class, *other_class]
                    .into_iter()
                    .filter(|class| *class != "passed")
                    .collect();
                assert_eq!(feedbacks.len(), classes.len(), "{name}/{other}");
                for (entry, class) in feedbacks.iter().zip(classes) {
                    assert_eq!(entry["outcome_class"], class, "{name}/{other}");
                    assert_eq!(entry["status"], "verification_failed", "{name}/{other}");
                }
            }
            if expected_exit == EXIT_INCONCLUSIVE {
                assert_ne!(
                    payload["failure_type"], "postcondition_violated",
                    "{name}/{other}"
                );
            }
            if *name == "timeout" || *other == "timeout" {
                let unknown_diagnostic = payload["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|entry| {
                        entry["tags"]
                            .as_array()
                            .is_some_and(|tags| tags.iter().any(|tag| tag == "z3_unknown"))
                    })
                    .expect("solver-unknown diagnostic");
                assert!(
                    unknown_diagnostic.get("failure_type").is_none(),
                    "{name}/{other}"
                );
            }
            if *exit == EXIT_INCONCLUSIVE && *other == "refuted" {
                let report: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(case.join("report.json")).unwrap())
                        .unwrap();
                assert!(report["counterexample"].is_object(), "{name}/{other}");
                assert_eq!(
                    payload["counterexample"], report["counterexample"],
                    "{name}/{other}"
                );
                assert_eq!(
                    payload["failure_type"], "postcondition_violated",
                    "{name}/{other}"
                );
            }
            if *other == "budget" {
                let report: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(case.join("report.json")).unwrap())
                        .unwrap();
                assert_eq!(report["status"], "failed");
                assert_eq!(report["failure_type"], "constraint_budget_exceeded");
                if expected_exit == EXIT_REJECTED {
                    assert_ne!(
                        payload["failure_type"], "constraint_budget_exceeded",
                        "{name}/{other}"
                    );
                }
            }
        }
    }
}

#[test]
fn skipped_temporal_merge_probe_is_inconclusive_unless_refuted() {
    let dir = tempfile::tempdir().unwrap();
    for (file, padding, other_branch, cover, exit, status) in [
        ("small.mm", 0, "", "", EXIT_REJECTED, "failed"),
        (
            "conflict.mm",
            270,
            "",
            "",
            EXIT_INCONCLUSIVE,
            "inconclusive",
        ),
        (
            "compatible.mm",
            270,
            "perform File.close(x);",
            "",
            EXIT_VERIFIED,
            "success",
        ),
        (
            "both_budgets.mm",
            1100,
            "",
            "",
            EXIT_INCONCLUSIVE,
            "inconclusive",
        ),
        (
            "refuted.mm",
            270,
            "",
            "cover: x > 0 && x < 0;",
            EXIT_REJECTED,
            "failed",
        ),
    ] {
        let locals = (0..padding)
            .map(|i| format!("let padding_{i} = 0;\n"))
            .collect::<String>();
        write(
            dir.path(),
            file,
            &format!(
                r#"
effect File
    states: [Closed, Open];
    initial: Closed;
    transition open: Closed -> Open;
    transition close: Open -> Closed;
atom merge(x: i64) -> i64
    ensures: result == 0;
    effects: [File];
    {cover}
    body: {{
        {locals}
        perform File.open(x);
        let branch = if x > 0 {{ perform File.close(x); 0 }} else {{ {other_branch} 0 }};
        0
    }};
"#
            ),
        );
        let output = if file == "both_budgets.mm" {
            verify(
                dir.path(),
                &[
                    "--json",
                    "--escalate-lean",
                    "--proof-cert",
                    "--output",
                    "both.json",
                    file,
                ],
            )
        } else if file == "conflict.mm" {
            verify(
                dir.path(),
                &["--json", "--proof-cert", "--output", "cert.json", file],
            )
        } else {
            verify(dir.path(), &["--json", file])
        };
        assert_exit(&output, exit);
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], status, "{file}");
        match file {
            "small.mm" => assert!(combined_output(&output).contains("Z3 UNSAT")),
            "both_budgets.mm" => {
                assert_eq!(json["outcome_class"], "resource_limit");
                assert_eq!(json["escalation_candidates"].as_u64().unwrap_or(0), 0);
                let warnings = json["warnings"].to_string();
                assert!(
                    warnings.contains("temporal_merge_budget_exceeded"),
                    "{warnings}"
                );
                assert!(warnings.contains("1001 constraints"), "{warnings}");
                let cert: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(dir.path().join("both.json")).unwrap())
                        .unwrap();
                assert_eq!(cert["atoms"][0]["z3_check_result"], "skipped");
                assert!(cert["atoms"][0]["escalation_reason"].is_null());
            }
            "conflict.mm" => {
                assert_eq!(json["outcome_class"], "resource_limit");
                let diagnostics = json["warnings"].to_string();
                for detail in ["File", "Closed", "Open", "Z3 probe skipped"] {
                    assert!(diagnostics.contains(detail), "{diagnostics}");
                }
                let cert: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(dir.path().join("cert.json")).unwrap())
                        .unwrap();
                assert_eq!(cert["atoms"][0]["z3_check_result"], "skipped");
                assert!(cert["atoms"][0]["escalation_reason"].is_null());
            }
            "refuted.mm" => {
                assert!(combined_output(&output).contains("is unreachable"));
                assert!(json["warnings"]
                    .to_string()
                    .contains("temporal_merge_budget_exceeded"));
            }
            _ => assert!(!combined_output(&output).contains("Z3 probe skipped")),
        }
    }
}

#[test]
fn solver_unknown_without_counterexample_is_inconclusive() {
    let dir = temp_dir("inconclusive");
    write(&dir, "unknown.mm", UNKNOWN_SRC);
    let output = verify(&dir, &["unknown.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let combined = combined_output(&output);
    assert!(
        combined.contains("1 failed"),
        "summary counts stay unchanged; only the exit code differs:\n{combined}"
    );
}

#[test]
fn rejection_of_an_atom_named_like_a_solver_result_is_still_a_rejection() {
    // The semantics check rejects the atom before Z3 runs; its error quotes the
    // atom name, which must not be mistaken for a solver result.
    for name in ["timeout", "spurious_candidate"] {
        let dir = temp_dir(&format!("named_{name}"));
        write(
            &dir,
            "named.mm",
            &format!(
                "atom {name}(x: i64) -> i64\nrequires: x >= 0;\nensures: result >= 0;\nsemantics: bogus;\nbody: {{ x }};\n"
            ),
        );
        let output = verify(&dir, &["named.mm"]);
        assert_exit(&output, EXIT_REJECTED);
    }
}

#[test]
fn spurious_counterexample_candidate_is_inconclusive() {
    let dir = temp_dir("spurious");
    write(&dir, "spurious.mm", SPURIOUS_SRC);
    let output = verify(&dir, &["spurious.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let combined = combined_output(&output);
    assert!(
        combined.contains("Spurious counterexample detected"),
        "fixture must exercise the spurious-candidate path:\n{combined}"
    );
    assert!(
        combined.contains("1 failed"),
        "summary counts stay unchanged; only the exit code differs:\n{combined}"
    );
}

#[test]
fn spurious_candidate_json_payload_is_inconclusive() {
    let dir = temp_dir("spurious_json");
    write(&dir, "spurious.mm", SPURIOUS_SRC);
    let output = verify(&dir, &["--json", "spurious.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let payload: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("--json prints a JSON payload");
    assert_eq!(payload["exit_code"], serde_json::json!(EXIT_INCONCLUSIVE));
    assert_eq!(payload["status"], serde_json::json!("inconclusive"));
    assert_eq!(payload["failed"], serde_json::json!(1));
    assert_eq!(payload["outcome_class"], "unknown");
    assert!(payload["raw_reason"]
        .as_str()
        .is_some_and(|reason| reason.contains("Spurious counterexample")));
    let tags = payload["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter(|diag| diag["atom"] == "uses_mystery")
        .flat_map(|diag| diag["tags"].as_array().cloned().unwrap_or_default())
        .collect::<Vec<_>>();
    assert!(
        tags.contains(&serde_json::json!("z3_spurious_candidate")),
        "the per-atom diagnostic keeps its spurious_candidate tag: {tags:?}"
    );
}

#[test]
fn counterexample_without_spurious_detection_is_still_a_rejection() {
    // The same model is reported as a plain counterexample when the replay
    // check is switched off, so the exit code follows the detector's verdict.
    let dir = temp_dir("spurious_disabled");
    write(&dir, "spurious.mm", SPURIOUS_SRC);
    let output = verify(&dir, &["--disable-spurious-detection", "spurious.mm"]);
    assert_exit(&output, EXIT_REJECTED);
}

#[test]
fn unreadable_input_is_an_input_error() {
    let dir = temp_dir("missing");
    assert_exit(&verify(&dir, &["does_not_exist.mm"]), EXIT_INPUT_ERROR);
    let output = verify(
        &dir,
        &[
            "--json",
            "--emit",
            "structured-feedback",
            "--output",
            "feedback.json",
            "does_not_exist.mm",
        ],
    );
    assert_exit(&output, EXIT_INPUT_ERROR);
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let feedback: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("feedback.json")).unwrap()).unwrap();
    assert_eq!(payload["outcome_class"], "encoding_error");
    assert_eq!(feedback["outcome_class"], payload["outcome_class"]);
    assert_eq!(feedback["raw_reason"], payload["raw_reason"]);
}

#[test]
fn empty_directory_is_an_input_error() {
    let dir = temp_dir("empty_dir");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).expect("create empty dir");
    assert_exit(&verify(&dir, &["empty"]), EXIT_INPUT_ERROR);
}

#[test]
fn directory_run_reports_the_most_severe_outcome() {
    let dir = temp_dir("directory");

    let verified_only = dir.join("verified");
    std::fs::create_dir_all(&verified_only).expect("create dir");
    write(&verified_only, "ok.mm", VERIFIED_SRC);
    assert_exit(&verify(&dir, &["verified"]), EXIT_VERIFIED);

    let inconclusive = dir.join("inconclusive");
    std::fs::create_dir_all(&inconclusive).expect("create dir");
    write(&inconclusive, "ok.mm", VERIFIED_SRC);
    write(&inconclusive, "unknown.mm", UNKNOWN_SRC);
    assert_exit(&verify(&dir, &["inconclusive"]), EXIT_INCONCLUSIVE);

    // A rejection dominates an inconclusive sibling: the directory *is* wrong.
    let rejected = dir.join("rejected");
    std::fs::create_dir_all(&rejected).expect("create dir");
    write(&rejected, "bad.mm", REJECTED_SRC);
    write(&rejected, "unknown.mm", UNKNOWN_SRC);
    assert_exit(&verify(&dir, &["rejected"]), EXIT_REJECTED);

    let spurious = dir.join("spurious");
    std::fs::create_dir_all(&spurious).expect("create dir");
    write(&spurious, "ok.mm", VERIFIED_SRC);
    write(&spurious, "spurious.mm", SPURIOUS_SRC);
    assert_exit(&verify(&dir, &["spurious"]), EXIT_INCONCLUSIVE);

    let spurious_and_rejected = dir.join("spurious_and_rejected");
    std::fs::create_dir_all(&spurious_and_rejected).expect("create dir");
    write(&spurious_and_rejected, "bad.mm", REJECTED_SRC);
    write(&spurious_and_rejected, "spurious.mm", SPURIOUS_SRC);
    assert_exit(&verify(&dir, &["spurious_and_rejected"]), EXIT_REJECTED);
}

#[test]
fn unsupported_emit_targets_are_usage_errors_not_verdicts() {
    let dir = temp_dir("bad_emit");
    write(&dir, "ok.mm", VERIFIED_SRC);
    assert_exit(
        &verify(&dir, &["--emit", "not-a-target", "ok.mm"]),
        EXIT_USAGE_ERROR,
    );
    assert_exit(
        &verify(&dir, &["--no-emit", "not-a-target", "ok.mm"]),
        EXIT_USAGE_ERROR,
    );
}

#[test]
fn unreadable_cross_spec_file_is_an_input_error() {
    let dir = temp_dir("cross_spec_missing");
    write(&dir, "ok.mm", VERIFIED_SRC);
    assert_exit(
        &verify(&dir, &["--cross-spec-files", "does_not_exist.mm", "ok.mm"]),
        EXIT_INPUT_ERROR,
    );
}

/// A stub `mumei-lean` bridge that echoes the bundle back unchanged, i.e.
/// discharges nothing. Mirrors the shape used in test_escalation_bundle_emit.
fn write_noop_bridge(dir: &Path) -> PathBuf {
    let bridge_repo = dir.join("mumei-lean");
    let scripts = bridge_repo.join("scripts");
    std::fs::create_dir_all(&scripts).expect("create stub bridge dir");
    std::fs::write(
        scripts.join("bridge.py"),
        r#"
import argparse, json
from pathlib import Path
p = argparse.ArgumentParser()
p.add_argument("--escalation-bundle", required=True)
p.add_argument("--lean-cert-out", required=True)
p.add_argument("--out-dir")
a = p.parse_args()
payload = json.loads(Path(a.escalation_bundle).read_text())
payload["lean_cert_schema_version"] = "1.0-lean"
Path(a.lean_cert_out).write_text(json.dumps(payload))
"#,
    )
    .expect("write stub bridge");
    bridge_repo
}

#[test]
fn undischarged_lean_escalation_candidate_is_inconclusive() {
    let dir = temp_dir("open_escalation");
    let bridge_repo = write_noop_bridge(&dir);
    write(&dir, "unknown.mm", UNKNOWN_SRC);
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--escalate-lean")
        .arg("--proof-cert")
        .arg("--output")
        .arg("unknown.proof.json")
        .arg("unknown.mm")
        .env("MUMEI_LEAN_PATH", &bridge_repo)
        .current_dir(&dir)
        .output()
        .expect("run mumei verify --escalate-lean");
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let combined = combined_output(&output);
    assert!(
        combined.contains("still open"),
        "summary should say the Lean candidate is still open:\n{combined}"
    );
}

#[test]
fn undischarged_spurious_escalation_candidate_is_inconclusive() {
    let dir = temp_dir("spurious_escalation");
    let bridge_repo = write_noop_bridge(&dir);
    write(&dir, "spurious.mm", SPURIOUS_SRC);
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--escalate-lean")
        .arg("--proof-cert")
        .arg("--output")
        .arg("spurious.proof.json")
        .arg("spurious.mm")
        .env("MUMEI_LEAN_PATH", &bridge_repo)
        .current_dir(&dir)
        .output()
        .expect("run mumei verify --escalate-lean");
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let combined = combined_output(&output);
    assert!(
        combined.contains("spurious_candidate"),
        "fixture must be escalated as a spurious candidate:\n{combined}"
    );
    assert!(
        combined.contains("still open"),
        "summary should say the Lean candidate is still open:\n{combined}"
    );
}

#[test]
fn artifact_write_failure_is_an_internal_error() {
    let dir = temp_dir("artifact_failure");
    write(&dir, "ok.mm", VERIFIED_SRC);
    // `--output` points at a path whose parent is a regular file, so the
    // certificate cannot be written even though the program verified.
    write(&dir, "blocker", "");
    assert_exit(
        &verify(
            &dir,
            &["--proof-cert", "--output", "blocker/cert.json", "ok.mm"],
        ),
        EXIT_INTERNAL_ERROR,
    );
}

const LAW_UNKNOWN_SRC: &str = r#"
trait Cubic {
    fn f(a: Self, b: Self, c: Self) -> bool;
    law fermat: f(x, y, z) == true;
}

impl Cubic for i64 {
    fn f(a: i64, b: i64, c: i64) -> bool { a <= 0 || b <= 0 || c <= 0 || a * a * a + b * b * b != c * c * c }
}

atom inc(x: Int) -> Int {
  ensures: result == x + 1;
  body: { x + 1 }
}
"#;

#[test]
fn trait_law_solver_unknown_is_inconclusive_not_verified() {
    let dir = temp_dir("law_unknown");
    write(&dir, "law.mm", LAW_UNKNOWN_SRC);
    let output = verify(&dir, &["law.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    assert!(
        combined_output(&output).contains("Z3 returned unknown"),
        "law failure must be reported as an unknown, not a counterexample"
    );
}

#[test]
fn missing_z3_cli_still_verifies_via_linked_libz3() {
    // Verification talks to the linked libz3, not a `z3` executable, so an
    // empty PATH must not be treated as "solver not found".
    let dir = temp_dir("missing_z3");
    write(&dir, "ok.mm", VERIFIED_SRC);
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("ok.mm")
        .env("PATH", dir.as_os_str())
        .current_dir(&dir)
        .output()
        .expect("run mumei verify without z3 on PATH");
    assert_exit(&output, EXIT_VERIFIED);
    assert!(!combined_output(&output).contains("Z3 solver not found"));
}

#[test]
fn json_payload_reports_the_exit_code_it_returns() {
    let dir = temp_dir("json_outcome");
    write(&dir, "law.mm", LAW_UNKNOWN_SRC);
    let output = verify(&dir, &["--json", "law.mm"]);
    assert_exit(&output, EXIT_INCONCLUSIVE);
    let payload: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("--json prints a JSON payload");
    assert_eq!(payload["exit_code"], serde_json::json!(EXIT_INCONCLUSIVE));
    assert_eq!(payload["status"], serde_json::json!("inconclusive"));

    write(&dir, "ok.mm", VERIFIED_SRC);
    write(&dir, "blocker", "");
    let output = verify(
        &dir,
        &[
            "--json",
            "--proof-cert",
            "--output",
            "blocker/cert.json",
            "ok.mm",
        ],
    );
    assert_exit(&output, EXIT_INTERNAL_ERROR);
    let payload: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("--json prints a JSON payload");
    assert_eq!(payload["status"], serde_json::json!("internal_error"));
    assert_eq!(payload["exit_code"], serde_json::json!(EXIT_INTERNAL_ERROR));
    assert_eq!(payload["infra_errors"], serde_json::json!(1));
}

#[test]
fn json_input_error_still_emits_a_summary_payload() {
    let dir = temp_dir("json_missing");
    let output = verify(&dir, &["--json", "does_not_exist.mm"]);
    assert_exit(&output, EXIT_INPUT_ERROR);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let payload: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("stdout is one JSON document");
    assert_eq!(payload["status"], serde_json::json!("input_error"));
    assert_eq!(payload["exit_code"], serde_json::json!(EXIT_INPUT_ERROR));
    assert_eq!(payload["verified"], serde_json::json!(0));
    assert!(payload["diagnostics"][0]["message"].is_string());
}

#[test]
fn unparsable_source_is_an_input_error() {
    // Top-level text that is not an item used to be skipped token by token,
    // so the file "verified" with zero items.
    for (name, source) in [("prose", "this is not valid mumei\n"), ("braces", "}}}\n")] {
        let dir = temp_dir(&format!("unparsable_{name}"));
        write(&dir, "bad.mm", source);
        let output = verify(&dir, &["bad.mm"]);
        assert_exit(&output, EXIT_INPUT_ERROR);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("at top level"), "{stderr}");
    }

    let dir = temp_dir("comment_only");
    write(&dir, "comment.mm", "// nothing to verify yet\n");
    assert_exit(&verify(&dir, &["comment.mm"]), EXIT_VERIFIED);
}

#[test]
fn effect_constraint_dsl_names_are_not_imported_atom_dependencies() {
    for (name, capability_decl, param, perform) in [
        (
            "effect",
            "",
            "path: Str",
            "perform Safe.read(\"/tmp/data.txt\");",
        ),
        (
            "capability",
            "type Cap = capability Safe(path: Str) where starts_with(path, \"/tmp/\");",
            "cap: Cap, path: Str",
            "perform cap.read(\"/tmp/data.txt\");",
        ),
    ] {
        let dir = temp_dir(&format!("effect_constraint_namespace_{name}"));
        write(
            &dir,
            "dep.mm",
            "atom starts_with(path: Str, prefix: Str) -> bool\nensures: result == true;\nbody: true;\n",
        );
        write(
            &dir,
            "caller.mm",
            &format!(
                "import \"dep\";\n\
                 effect Safe(path: Str) where starts_with(path, \"/tmp/\");\n\
                 {capability_decl}\n\
                 atom use_effect({param}) -> i64\n\
                 effects: [Safe(path)];\n\
                 ensures: result == result;\n\
                 body: {{\n\
                     {perform}\n\
                     1\n\
                 }};\n"
            ),
        );
        let output = verify(&dir, &["caller.mm"]);
        assert_exit(&output, EXIT_VERIFIED);
    }
}
