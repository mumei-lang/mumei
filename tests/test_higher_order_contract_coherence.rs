use serde_json::Value;
use std::process::{Command, Output};

const FIXTURE: &str = include_str!("fixtures/higher_order_contract_coherence.mm");

fn run(command: &str, source: &str) -> Output {
    let root = tempfile::tempdir().unwrap();
    let fixture = root.path().join("callback.mm");
    std::fs::write(&fixture, source).unwrap();
    let mut process = Command::new(env!("CARGO_BIN_EXE_mumei"));
    process.current_dir(root.path()).arg(command).arg(&fixture);
    if command == "inspect-contract" {
        process.args(["--format", "json"]);
    }
    process.output().unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn compatible_callback_retains_each_component() {
    let verified = run("verify", FIXTURE);
    assert!(verified.status.success(), "{}", text(&verified));

    let inspected = run("inspect-contract", FIXTURE);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let caller = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap();
    let transfer = &caller["higher_order_transfers"][0];
    assert_eq!(transfer["status"], "metadata_coherent");
    assert_eq!(transfer["expected"]["owner"], "apply");
    assert_eq!(transfer["actual"]["owner"], "publish");
    for key in ["requires", "ensures"] {
        assert_eq!(transfer["expected"][key]["origin"], "annotation");
        assert_eq!(transfer["actual"][key]["origin"], "declaration");
        let id = &transfer["actual"][key]["query_id"];
        assert!(id.is_string(), "{transfer}");
        assert_eq!(*id, transfer["expected"][key]["query_id"]);
    }
    for side in ["expected", "actual"] {
        assert_eq!(transfer[side]["effects"], serde_json::json!(["Audit"]));
        assert_eq!(transfer[side]["ownership"], serde_json::json!(["value"]));
        assert_eq!(transfer[side]["termination_status"], "not_declared");
        assert_eq!(transfer[side]["cancellation"], "not_declared");
    }
}

#[test]
fn default_and_explicit_true_share_a_query_but_not_provenance() {
    for (clause, origin) in [("", "default"), ("    requires: true;\n", "declaration")] {
        let source = FIXTURE.replacen("    requires: n >= 0;\n", clause, 1);
        let inspected = run("inspect-contract", &source);
        assert!(inspected.status.success(), "{}", text(&inspected));
        let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
        let caller = report["atoms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|atom| atom["name"] == "run")
            .unwrap();
        let actual = &caller["higher_order_transfers"][0]["actual"]["requires"];
        assert_eq!(actual["origin"], origin);
        assert_eq!(actual["query"], serde_json::json!(["bool", true]));
    }
}

#[test]
fn duplicate_callback_contract_is_ambiguous() {
    let source = FIXTURE.replace(
        "    contract(f):",
        "    contract(f): requires: true;\n    contract(f):",
    );
    let output = run("verify", &source);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("ambiguous callback contract"),
        "{}",
        text(&output)
    );
}

#[test]
fn caller_bindings_do_not_discharge_the_callback_guarantee() {
    let source = FIXTURE
        .replacen("    ensures: result == n;\n", "", 1)
        .replace(
            "atom run(x: i64) -> i64\n    requires: x >= 0;",
            "atom run(x: i64, __sub_result: i64, __sub_n: i64) -> i64\n    requires: x >= 0 && __sub_result == __sub_n;",
        );
    let output = run("verify", &source);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Contract subsumption failed"),
        "{}",
        text(&output)
    );
}

#[test]
fn incompatible_branches_do_not_verify() {
    for (name, old, new, reason) in [
        (
            "missing effect",
            " with [Audit]",
            "",
            "effect set is not contained",
        ),
        (
            "different effect",
            " with [Audit]",
            " with [Other]",
            "effect set is not contained",
        ),
        (
            "different ownership",
            "publish(n:",
            "publish(consume n:",
            "borrowing/consuming parameters",
        ),
        (
            "termination",
            "    body: { perform Audit",
            "    decreases: n;\n    body: { perform Audit",
            "termination component",
        ),
        (
            "missing guarantee",
            "    ensures: result == n;\n",
            "",
            "Contract subsumption failed",
        ),
        (
            "stronger precondition",
            "requires: n >= 0;",
            "requires: n > 0;",
            "does not imply concrete requires",
        ),
        (
            "unresolved value",
            "body: apply(atom_ref(publish), x);",
            "body: { let f = atom_ref(publish); apply(f, x) };",
            "concrete atom_ref is required",
        ),
        (
            "cancellation",
            "atom publish(",
            "async atom publish(",
            "cancellation/concurrency",
        ),
        (
            "indirect callee",
            "body: apply(atom_ref(publish), x);",
            "body: call(atom_ref(apply), atom_ref(publish), x);",
            "",
        ),
    ] {
        let mut source = FIXTURE.replacen(old, new, 1);
        if name == "different effect" {
            source = source.replace("    effects: [Audit];", "    effects: [Audit, Other];");
        }
        if name == "different ownership" {
            let inspected = run("inspect-contract", &source);
            assert!(inspected.status.success(), "{}", text(&inspected));
            assert!(
                text(&inspected).contains("ownership mismatch"),
                "{}",
                text(&inspected)
            );
        }
        let output = run("verify", &source);
        if reason.is_empty() {
            assert!(output.status.success(), "{name}: {}", text(&output));
        } else {
            assert!(!output.status.success(), "{name}: {}", text(&output));
            assert!(text(&output).contains(reason), "{name}: {}", text(&output));
        }
    }
}
