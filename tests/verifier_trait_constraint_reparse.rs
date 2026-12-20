use std::process::{Command, Output};

const SOURCE: &str = include_str!("fixtures/verifier_trait_constraint_reparse.mm");
const REJECTING_REQUIRES: &str = "requires: actual == -1;";
const TRAIT_OBLIGATION: &str =
    "Call to 'choose': trait method parameter constraint 'v >= 0' not satisfied for argument 0";

fn verify(source: &str) -> (Output, String) {
    let dir = tempfile::tempdir().expect("create isolated verification directory");
    std::fs::write(dir.path().join("case.mm"), source).expect("write fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "case.mm", "--report-dir", "."])
        .current_dir(dir.path())
        .output()
        .expect("verify fixture");
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output, text)
}

#[test]
fn substituted_constraint_accepts_the_boundary() {
    let (output, text) = verify(SOURCE);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(!text.contains(TRAIT_OBLIGATION), "{text}");
}

#[test]
fn substituted_constraint_rejects_the_value_below_the_boundary() {
    let source = SOURCE.replace("requires: actual == 0;", REJECTING_REQUIRES);
    let (output, text) = verify(&source);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(text.contains(TRAIT_OBLIGATION), "{text}");
}

#[test]
fn same_named_trait_method_without_a_matching_impl_adds_no_constraint() {
    let source = SOURCE
        .replace("requires: actual == 0;", REJECTING_REQUIRES)
        .replace("impl Nonnegative for i64", "impl Nonnegative for bool")
        .replace(
            "fn choose(value: i64) -> i64",
            "fn choose(value: bool) -> bool",
        );
    let (output, text) = verify(&source);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(!text.contains(TRAIT_OBLIGATION), "{text}");
}
