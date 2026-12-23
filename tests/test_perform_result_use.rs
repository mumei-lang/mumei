use std::process::{Command, Output};

fn verify(source: &str, bitvec_i64: bool) -> Output {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let fixture = root.path().join("perform_result_use.mm");
    std::fs::write(&fixture, source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command.arg("verify");
    if bitvec_i64 {
        command.arg("--bitvec-i64");
    }
    command
        .arg(&fixture)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_PROOF_BUNDLE")
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn assert_verify(source: &str) {
    for bitvec_i64 in [false, true] {
        let output = verify(source, bitvec_i64);
        assert!(
            output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

fn assert_reject(source: &str, diagnostic: &str) {
    for bitvec_i64 in [false, true] {
        let output = verify(source, bitvec_i64);
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
        assert!(
            text(&output).contains(diagnostic),
            "bitvec_i64={bitvec_i64}, expected '{diagnostic}': {}",
            text(&output)
        );
    }
}

fn file_read_atom(body: &str) -> String {
    format!(
        "effect FileRead(offset: i64);

atom read_twice(offset: i64) -> i64
  effects: [FileRead(offset)];
  requires: true;
  ensures: true;
  body: {body}
"
    )
}

#[test]
fn discarded_custom_effect_perform_still_verifies() {
    let source = file_read_atom(
        "{
        perform FileRead.read(1);
        0
    }",
    );
    assert_verify(&source);
}

#[test]
fn discarded_custom_effect_perform_inside_nested_scope_still_verifies() {
    let source = file_read_atom(
        "{
        {
            perform FileRead.read(1)
        };
        0
    }",
    );
    assert_verify(&source);
}

#[test]
fn discarded_custom_effect_perform_inside_discarded_branch_still_verifies() {
    let source = file_read_atom(
        "{
        if offset == 0 {
            perform FileRead.read(1)
        } else {
            0
        };
        0
    }",
    );
    assert_verify(&source);
}

#[test]
fn custom_effect_perform_result_is_rejected_as_atom_result() {
    let source = file_read_atom("perform FileRead.read(1);");
    assert_reject(
        &source,
        "uses the result of custom effect 'FileRead.read' as a value",
    );
}

#[test]
fn custom_effect_perform_result_is_rejected_when_bound() {
    let source = file_read_atom(
        "{
        let first = perform FileRead.read(1);
        first
    }",
    );
    assert_reject(
        &source,
        "uses the result of custom effect 'FileRead.read' as a value",
    );
}

#[test]
fn aliasing_regression_is_rejected_before_result_equality_can_be_proved() {
    let source = file_read_atom(
        "{
        let first = perform FileRead.read(1);
        let second = perform FileRead.read(2);
        if first == second { 0 } else { 1 }
    }",
    );
    assert_reject(
        &source,
        "uses the result of custom effect 'FileRead.read' as a value",
    );
}

#[test]
fn branch_result_use_is_rejected() {
    let source = file_read_atom(
        "if offset == 0 {
            perform FileRead.read(1)
        } else {
            0
        }",
    );
    assert_reject(
        &source,
        "uses the result of custom effect 'FileRead.read' as a value",
    );
}

#[test]
fn match_guard_use_is_rejected() {
    let source = file_read_atom(
        "match offset {
            a if perform FileRead.read(a) == 0 => 0,
            _ => 1
        }",
    );
    assert_reject(
        &source,
        "uses the result of custom effect 'FileRead.read' as a value",
    );
}

#[test]
fn replayable_nondeterministic_perform_result_still_verifies() {
    let source = "effect Random;

atom roll(seed: i64) -> i64
  effects: [Random];
  requires: true;
  ensures: true;
  body: perform Random.next(seed);
";
    assert_verify(source);
}
