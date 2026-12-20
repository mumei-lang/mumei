use std::process::Command;

const SOURCE: &str = include_str!("fixtures/verifier_trait_constraint_reparse.mm");
const REJECTING_REQUIRES: &str = "requires: actual == -1;";
const TRAIT_OBLIGATION: &str =
    "Call to 'choose': trait method parameter constraint 'v >= 0' not satisfied for argument 0";

fn verify(source: &str, expected_exit: i32) -> String {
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
    assert_eq!(output.status.code(), Some(expected_exit), "{text}");
    if expected_exit == 0 {
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("report.json")).expect("report"))
                .expect("valid verification report");
        assert_eq!(report["atom"], "use_choice", "{report}");
        assert_eq!(report["status"], "success", "{report}");
    }
    text
}

#[test]
fn substituted_constraint_accepts_the_boundary() {
    let text = verify(SOURCE, 0);
    assert!(!text.contains(TRAIT_OBLIGATION), "{text}");
}

#[test]
fn substituted_constraint_rejects_the_value_below_the_boundary() {
    let source = SOURCE.replace("requires: actual == 0;", REJECTING_REQUIRES);
    let text = verify(&source, 1);
    assert!(text.contains(TRAIT_OBLIGATION), "{text}");
}

#[test]
fn substituted_constraint_uses_the_call_path_condition() {
    let source = SOURCE
        .replace("requires: actual == 0;", "requires: true;")
        .replace(
            "body: { choose(actual) };",
            "body: { if actual >= 0 { choose(actual) } else { 0 } };",
        );
    let text = verify(&source, 0);
    assert!(!text.contains(TRAIT_OBLIGATION), "{text}");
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
    let text = verify(&source, 0);
    assert!(!text.contains(TRAIT_OBLIGATION), "{text}");
}
