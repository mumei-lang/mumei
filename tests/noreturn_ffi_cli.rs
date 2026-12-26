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
            "mumei_noreturn_ffi_{label}_{}_{}",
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
        self.write_file("input.mm", source);
    }

    fn write_file(&self, name: &str, source: &str) {
        std::fs::write(self.path().join(name), source).expect("write fixture");
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(args)
            .current_dir(self.path())
            .output()
            .expect("run mumei")
    }

    fn verify_json(&self, extra: &[&str]) -> (Output, Value) {
        let mut args = vec!["verify", "input.mm", "--json"];
        args.extend_from_slice(extra);
        let output = self.run(&args);
        let payload = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "invalid verify JSON ({error})\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (output, payload)
    }

    fn verify_json_with_certificate(&self, extra: &[&str]) -> (Output, Value, Value) {
        let certificate_path = self.path().join("proof-cert.json");
        let certificate_path = certificate_path.to_str().expect("utf-8 certificate path");
        let mut args = vec![
            "verify",
            "input.mm",
            "--json",
            "--proof-cert",
            "--output",
            certificate_path,
        ];
        args.extend_from_slice(extra);
        let output = self.run(&args);
        let payload = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "invalid verify JSON ({error})\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        let certificate =
            serde_json::from_slice(&std::fs::read(certificate_path).unwrap_or_else(|error| {
                panic!(
                    "certificate missing ({error})\nstdout:\n{}\nstderr:\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
            }))
            .expect("valid proof certificate JSON");
        (output, payload, certificate)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn certificate_atom<'a>(certificate: &'a Value, name: &str) -> &'a Value {
    certificate["atoms"]
        .as_array()
        .expect("atoms array")
        .iter()
        .find(|atom| atom["name"] == name)
        .unwrap_or_else(|| panic!("missing atom {name}: {certificate}"))
}

const ABORT_EXTERN: &str = r#"extern "C" {
    fn abort() -> void requires: true; ensures: true;
    fn exit(status: i64) -> void requires: true; ensures: true;
}
"#;

fn test_atom(name: &str, body: &str) -> String {
    format!(
        "atom {name}(x: i64) -> i64\nrequires: x >= 0 && x < 100;\nensures: result == x;\nbody: {body};\n"
    )
}

#[test]
fn branch_joins_and_nonrecursive_helpers_fail_as_vacuous() {
    for (label, helpers, params, body, externs) in [
        ("if_join", "", "", "if x > 0 { abort(); x } else { exit(1); x }", "`abort` or `exit`"),
        ("match_join", "", "", "match x { 0 => { abort(); x }, _ => { abort(); x } }", "abort"),
        ("enum_join", "enum Choice { Left, Right }\n", ", choice: Choice", "match choice { Choice::Left => { abort(); x }, Choice::Right => { abort(); x } }", "abort"),
        ("helper_join", "atom stop(x: i64) -> i64\nrequires: true; ensures: true; body: { abort(); x };\n", "", "stop(x)", "abort"),
        ("relay_join", "atom stop(x: i64) -> i64\nrequires: true; ensures: true; body: { abort(); x };\natom relay(x: i64) -> i64\nrequires: true; ensures: true; body: stop(x);\n", "", "relay(x)", "abort"),
    ] {
        let dir = TestDir::new(label);
        let root = test_atom("root", body).replace("root(x: i64)", &format!("root(x: i64{params})"));
        dir.write(&format!("{ABORT_EXTERN}{helpers}{root}"));

        let (output, payload, certificate) = dir.verify_json_with_certificate(&[]);
        assert_eq!(output.status.code(), Some(1), "{label}: {payload:#}");
        assert_eq!(payload["exit_code"], 1, "{label}");
        assert_eq!(payload["outcome_class"], "vacuous", "{label}");
        let diagnostic = payload["diagnostics"].as_array().unwrap().iter().find(|diagnostic| {
            diagnostic["atom"] == "root" && diagnostic["code"] == "unconditional_noreturn_ffi_call"
        }).unwrap_or_else(|| panic!("{label}: {payload:#}"));
        assert_eq!(diagnostic["severity"], "error");
        assert!(diagnostic["message"].as_str().unwrap().contains(externs), "{diagnostic}");
        let root = certificate_atom(&certificate, "root");
        assert_ne!(root["status"], "verified", "{label}");
        assert_eq!(root["assurance_classification"]["panic_abort"]["status"], "allowed", "{label}");
    }
}

#[test]
fn conditional_positions_warn_without_rejecting_the_return_point() {
    for (label, body) in [
        ("partial_match", "match x { 0 => { abort(); x }, _ => x }"),
        ("guard", "match x { _ if { abort(); x > 0 } => x, _ => x }"),
        ("while_body", "{ let i = 0; while i < x invariant: i >= 0 && i <= x decreases: x - i { abort(); i = i + 1 }; x }"),
        ("and_rhs", "{ let b = x > 0 && { abort(); true }; x }"),
        ("or_rhs", "{ let b = x > 0 || { abort(); true }; x }"),
    ] {
        let dir = TestDir::new(label);
        dir.write(&format!("{ABORT_EXTERN}{}", test_atom("root", body)));
        let (output, payload) = dir.verify_json(&[]);
        assert_eq!(output.status.code(), Some(0), "{label}: {payload:#}");
        assert_eq!(payload["exit_code"], 0, "{label}");
        assert_may_noreturn(&payload);
    }
}

fn assert_may_noreturn(payload: &Value) {
    let diagnostics = payload["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic["atom"] == "root"
                && diagnostic["code"] == "noreturn_ffi_call"
                && diagnostic["severity"] == "warning"),
        "{payload:#}"
    );
    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic["atom"] == "root"
                && diagnostic["code"] == "unconditional_noreturn_ffi_call"),
        "{payload:#}"
    );
}

#[test]
fn recursive_helpers_do_not_propagate_must_noreturn() {
    for (label, helpers) in [
        (
            "self_cycle",
            test_atom(
                "stop",
                "{ if x > 0 { stop(x - 1) } else { x }; abort(); x }",
            ),
        ),
        (
            "mutual_cycle",
            format!(
                "{}{}",
                test_atom(
                    "stop",
                    "{ if x > 0 { relay(x - 1) } else { x }; abort(); x }"
                ),
                test_atom("relay", "stop(x)")
            ),
        ),
    ] {
        let dir = TestDir::new(label);
        dir.write(&format!(
            "{ABORT_EXTERN}{helpers}{}",
            test_atom("root", "stop(x)")
        ));
        let (output, payload) = dir.verify_json(&[]);
        assert_eq!(output.status.code(), Some(1), "{label}: {payload:#}");
        assert_eq!(payload["exit_code"], 1, "{label}");
        assert_may_noreturn(&payload);
    }
}

#[test]
fn immediate_noreturn_call_fails_as_vacuous_with_proof_certificate() {
    let dir = TestDir::new("immediate_abort");
    dir.write(
        r#"extern "C" {
    fn abort() -> void
        requires: true;
        ensures: true;
}

atom immediate_abort(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x + 1;
    cover "positive": x > 0;
    body: {
        abort();
        x + 1
    };
"#,
    );

    let (output, payload, certificate) =
        dir.verify_json_with_certificate(&["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(1), "{payload:#}");
    assert_eq!(payload["exit_code"], 1);
    assert_eq!(payload["outcome_class"], "vacuous");
    let diagnostic = payload["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .find(|diagnostic| diagnostic["code"] == "unconditional_noreturn_ffi_call")
        .unwrap_or_else(|| panic!("missing no-return diagnostic: {payload:#}"));
    assert_eq!(
        diagnostic["failure_type"],
        "unconditional_noreturn_ffi_call"
    );
    assert!(diagnostic["message"]
        .as_str()
        .expect("diagnostic message")
        .contains("return point is unreachable"));
    let atom = certificate_atom(&certificate, "immediate_abort");
    assert_ne!(atom["status"], "verified");
    assert_eq!(
        atom["assurance_classification"]["panic_abort"]["status"],
        "allowed"
    );
    let text_output = dir.run(&["verify", "input.mm"]);
    assert_eq!(text_output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&text_output.stderr).contains("return point is unreachable"));
}

#[test]
fn conditional_noreturn_call_warns_and_downgrades_cover_assurance() {
    let dir = TestDir::new("conditional_abort");
    dir.write(
        r#"extern "C" {
    fn abort() -> void
        requires: true;
        ensures: true;
}

atom conditional_abort(x: i64) -> i64
    requires: x >= 0 && x < 100;
    ensures: result == x;
    cover "positive": x > 0;
    body: {
        if x > 50 {
            abort();
            x
        } else {
            x
        }
    };
"#,
    );

    let (output, payload, certificate) = dir.verify_json_with_certificate(&[]);
    assert_eq!(output.status.code(), Some(0), "{payload:#}");
    assert_eq!(payload["exit_code"], 0);
    assert_eq!(payload["outcome_class"], "passed");
    assert!(payload["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .any(|diagnostic| diagnostic["code"] == "noreturn_ffi_call"
            && diagnostic["severity"] == "warning"));
    let atom = certificate_atom(&certificate, "conditional_abort");
    let assurance = &atom["assurance_classification"];
    assert_eq!(assurance["panic_abort"]["status"], "allowed");
    assert_eq!(assurance["success_witness"]["status"], "unknown");
    assert_eq!(
        assurance["success_witness"]["basis"],
        "cover_witness_assumes_ffi_return"
    );
    let text_output = dir.run(&["verify", "input.mm"]);
    assert_eq!(text_output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&text_output.stderr).contains("known no-return extern call(s)"));
}

#[test]
fn puts_extern_does_not_emit_a_noreturn_warning() {
    let dir = TestDir::new("puts");
    dir.write(
        r#"extern "C" {
    fn puts(value: i64) -> i64
        requires: true;
        ensures: true;
}

atom call_puts(x: i64) -> i64
    requires: true;
    ensures: result == x;
    body: {
        puts(x);
        x
    };
"#,
    );

    let (output, payload) = dir.verify_json(&[]);
    assert_eq!(output.status.code(), Some(0), "{payload:#}");
    assert_eq!(payload["exit_code"], 0);
    assert!(!payload["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .any(|diagnostic| diagnostic["code"] == "noreturn_ffi_call"));
}

#[test]
fn aliased_qualified_noreturn_calls_fail_as_vacuous() {
    let dir = TestDir::new("qualified_abort");
    dir.write_file(
        "noreturn_ffi_alias_probe_externs.mm",
        include_str!("fixtures/noreturn_ffi_alias_probe_externs.mm"),
    );

    for (source, atom_name) in [
        (
            include_str!("fixtures/noreturn_ffi_alias_probe_colons.mm"),
            "qualified_abort_colons",
        ),
        (
            include_str!("fixtures/noreturn_ffi_alias_probe_dots.mm"),
            "qualified_abort_dots",
        ),
    ] {
        dir.write(source);
        let (output, payload) = dir.verify_json(&[]);
        assert_eq!(output.status.code(), Some(1), "{payload:#}");
        assert_eq!(payload["exit_code"], 1);
        assert_eq!(payload["outcome_class"], "vacuous");
        let diagnostic = payload["diagnostics"]
            .as_array()
            .expect("diagnostics array")
            .iter()
            .find(|diagnostic| diagnostic["code"] == "unconditional_noreturn_ffi_call")
            .unwrap_or_else(|| panic!("missing no-return diagnostic: {payload:#}"));
        assert_eq!(diagnostic["atom"], atom_name);
        assert_eq!(
            diagnostic["failure_type"],
            "unconditional_noreturn_ffi_call"
        );
        assert!(diagnostic["message"]
            .as_str()
            .unwrap_or_default()
            .contains("`abort`"));
    }
}
