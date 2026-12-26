use serde_json::Value;
use std::process::{Command, Output};

const FIXTURE: &str = include_str!("fixtures/higher_order_contract_coherence.mm");

fn pure_fixture() -> String {
    FIXTURE
        .replace("effect Audit;\neffect Other;\n", "")
        .replace("    effects: [Audit];\n", "")
        .replace("    effects: [Audit, Other];\n", "")
        .replace(" with [Audit]", "")
        .replace("{ perform Audit.write(n); n }", "n")
}

fn run(command: &str, source: &str) -> Output {
    let root = tempfile::tempdir().unwrap();
    run_in(root.path(), command, source)
}

fn run_in(root: &std::path::Path, command: &str, source: &str) -> Output {
    let fixture = root.join("callback.mm");
    std::fs::write(&fixture, source).unwrap();
    let mut process = Command::new(env!("CARGO_BIN_EXE_mumei"));
    process.current_dir(root).arg(command).arg(&fixture);
    if command == "inspect-contract" {
        process.args(["--format", "json"]);
    }
    process.output().unwrap()
}

#[test]
fn malformed_callback_clause_is_rejected_by_item_parser() {
    let source = "atom apply(f: atom_ref(i64) -> i64) -> i64\n\
                 contract(f): ensures: result >= 0 0;\n\
                 body: call(f, 0);\n";
    let result = run("verify", source);
    assert_eq!(result.status.code(), Some(4), "{}", text(&result));
    assert!(
        text(&result).contains("invalid callback contract"),
        "{}",
        text(&result)
    );
}

#[test]
fn trailing_garbage_in_concrete_ensures_does_not_verify_callback_callers() {
    let source = "atom concrete(x: i64) -> i64\n\
                 ensures: result >= x 0;\n\
                 body: x;\n\
                 atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
                 ensures: result >= x;\n\
                 contract(f): ensures: result >= arg0;\n\
                 body: call(f, x);\n\
                 atom run(x: i64) -> i64\n\
                 ensures: result >= x;\n\
                 body: apply(atom_ref(concrete), x);\n";
    let result = run("verify", source);
    assert!(!result.status.success(), "{}", text(&result));
    assert!(
        text(&result).contains("contract clause does not parse"),
        "{}",
        text(&result)
    );

    let inspected = run("inspect-contract", source);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let caller = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap();
    let transfer = &caller["higher_order_transfers"][0];
    assert_eq!(transfer["status"], "unresolved");
    assert_eq!(transfer["reason"], "contract clause does not parse");
    assert_eq!(transfer["actual"]["ensures"]["query_status"], "parse_error");
}

#[test]
fn callback_edits_invalidate_a_verified_caller() {
    let root = tempfile::tempdir().unwrap();
    let warm = run_in(root.path(), "verify", FIXTURE);
    assert!(warm.status.success(), "{}", text(&warm));
    let cached = run_in(root.path(), "verify", FIXTURE);
    assert!(text(&cached).contains("'run': skipped (unchanged, cached)"));
    let broken = FIXTURE.replacen("    ensures: result == n;\n", "", 1);
    let result = run_in(root.path(), "verify", &broken);
    assert_eq!(result.status.code(), Some(1), "{}", text(&result));
    assert!(
        text(&result).contains("Contract subsumption failed"),
        "{}",
        text(&result)
    );
}

#[test]
fn editing_a_helper_called_from_a_callback_contract_invalidates_its_callers() {
    let source = r#"
atom target(x: i64) -> i64 body: x;
atom helper(f: atom_ref(i64) -> i64) -> i64 ensures: result >= 0; body: 1;
atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64
    contract(f): requires: helper(atom_ref(target)) >= 0;
    body: x;
atom run(x: i64) -> i64 body: apply(atom_ref(target), x);
"#;
    let root = tempfile::tempdir().unwrap();
    let initial = run_in(root.path(), "verify", source);
    assert!(initial.status.success(), "{}", text(&initial));
    let warm = run_in(root.path(), "verify", source);
    assert!(warm.status.success(), "{}", text(&warm));
    let changed = source.replace("result >= 0", "result == 1");
    let rechecked = run_in(root.path(), "verify", &changed);
    assert!(rechecked.status.success(), "{}", text(&rechecked));
    for atom in ["apply", "run"] {
        assert!(
            text(&warm).contains(&format!("'{atom}': skipped (unchanged, cached)")),
            "{}",
            text(&warm)
        );
        assert!(
            text(&rechecked).contains(&format!("'{atom}': verified")),
            "{}",
            text(&rechecked)
        );
    }
    assert!(
        text(&rechecked).contains("'target': skipped (unchanged, cached)"),
        "{}",
        text(&rechecked)
    );
}

#[test]
fn callback_ensures_is_not_dropped_when_written_before_requires() {
    let broken = FIXTURE.replace(
        "requires: arg0 >= 0, ensures: result == arg0",
        "ensures: result > arg0, requires: arg0 >= 0",
    );
    let result = run("verify", &broken);
    assert_eq!(result.status.code(), Some(1), "{}", text(&result));
    assert!(
        text(&result).contains("Contract subsumption failed"),
        "{}",
        text(&result)
    );
}

#[test]
fn an_input_named_result_cannot_discharge_the_callback_guarantee() {
    let broken = FIXTURE
        .replace("publish(n:", "publish(result:")
        .replace("requires: n >= 0;", "requires: result >= 0;")
        .replacen("    ensures: result == n;\n", "", 1)
        .replace("Audit.write(n); n", "Audit.write(result); result");
    let result = run("verify", &broken);
    assert_eq!(result.status.code(), Some(1), "{}", text(&result));
    assert!(
        text(&result).contains("does not imply contract ensures"),
        "{}",
        text(&result)
    );
}

#[test]
fn an_initial_effect_state_is_not_reported_as_flat() {
    let source = FIXTURE.replace("effect Audit;", "effect Audit initial: Open;");
    let inspected = run("inspect-contract", &source);
    assert!(inspected.status.success(), "{}", text(&inspected));
    assert!(
        text(&inspected).contains("non-flat effect has no callback type representation"),
        "{}",
        text(&inspected)
    );
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_callback_transfer_in_a_match_guard_needs_no_ambient_solver() {
    let source = pure_fixture().replace(
        "    ensures: result == x;\n    body: apply(atom_ref(publish), x);",
        "    body: match x { _ if apply(atom_ref(publish), x) >= 0 => x, _ => 0 };",
    );
    let result = run("verify", &source);
    assert!(result.status.success(), "{}", text(&result));
}

#[test]
fn atom_ref_preconditions_use_the_enclosing_branch_condition() {
    for (case, body, expected) in [
        (
            "then_branch",
            "if x >= 0 { call(atom_ref(positive), x) } else { 0 }",
            true,
        ),
        (
            "else_branch",
            "if x < 0 { 0 } else { call(atom_ref(positive), x) }",
            true,
        ),
        (
            "insufficient_guard",
            "if x != 0 { call(atom_ref(positive), x) } else { 0 }",
            false,
        ),
    ] {
        let source = format!(
            "atom positive(x: i64) -> i64\nrequires: x >= 0;\nensures: result >= 0;\nbody: x;\natom use_atomref_branch(x: i64) -> i64\nrequires: true;\nensures: result >= 0;\nbody: {body};\n"
        );
        let output = run("verify", &source);
        assert_eq!(
            output.status.success(),
            expected,
            "{case}: {}",
            text(&output)
        );
        if !expected {
            assert!(
                text(&output)
                    .contains("call(atom_ref(positive)): precondition 'x >= 0' may not hold"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn callback_contract_preconditions_use_the_enclosing_branch_condition() {
    for (case, body, expected) in [
        ("then_branch", "if x >= 0 { call(f, x) } else { 0 }", true),
        ("else_branch", "if x < 0 { 0 } else { call(f, x) }", true),
        (
            "insufficient_guard",
            "if x != 0 { call(f, x) } else { 0 }",
            false,
        ),
    ] {
        let source = format!(
            "atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\nrequires: true;\nensures: result >= 0;\ncontract(f): requires: arg0 >= 0, ensures: result >= 0;\nbody: {body};\n"
        );
        let output = run("verify", &source);
        assert_eq!(
            output.status.success(),
            expected,
            "{case}: {}",
            text(&output)
        );
        if !expected {
            assert!(
                text(&output)
                    .contains("call_with_contract(f): precondition 'arg0 >= 0' may not hold"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn the_callback_guarantee_only_applies_on_its_declared_domain() {
    let source = FIXTURE
        .replace("    requires: n >= 0;\n", "")
        .replace("ensures: result == n;", "ensures: result == n || n < 0;");
    let indirect = source.replace(
        "body: apply(atom_ref(publish), x);",
        "body: call(atom_ref(apply), atom_ref(publish), x);",
    );
    for candidate in [source, indirect] {
        let result = run("verify", &candidate);
        assert!(result.status.success(), "{}", text(&result));
    }
}

#[test]
fn recursive_callback_contract_subsumption_fails_closed() {
    let source = pure_fixture().replace(
        "ensures: result == arg0;",
        "ensures: result == apply(atom_ref(publish), arg0);",
    );
    let result = run("verify", &source);
    assert!(
        result.status.code().is_some() && !result.status.success(),
        "{}",
        text(&result)
    );
    assert!(
        text(&result).contains("Recursive callback contract subsumption for apply.f"),
        "{}",
        text(&result)
    );
}

#[test]
fn an_unannotated_callback_input_defaults_to_i64() {
    let source = FIXTURE.replace("publish(n: i64)", "publish(n)");
    let verified = run("verify", &source);
    assert!(verified.status.success(), "{}", text(&verified));
    let inspected = run("inspect-contract", &source);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let caller = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap();
    let transfer = &caller["higher_order_transfers"][0];
    assert_eq!(transfer["actual"]["inputs"], serde_json::json!(["i64"]));
    assert_eq!(transfer["status"], "metadata_coherent");
}

#[test]
fn a_range_loop_is_an_unsupported_termination_component() {
    let source = FIXTURE.replace(
        "perform Audit.write(n); n",
        "perform Audit.write(n); for i in 0..1 { let j = i; } n",
    );
    let result = run("verify", &source);
    assert_eq!(result.status.code(), Some(1), "{}", text(&result));
    assert!(
        text(&result).contains("termination component has no callback type representation"),
        "{}",
        text(&result)
    );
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
    assert_eq!(transfer["schema"], "mumei.higher-order-contract/v2");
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
        for key in ["requires", "ensures"] {
            assert_eq!(transfer[side][key]["query_status"], "lowered");
        }
    }
}

#[test]
fn unsupported_callback_predicates_remain_solver_checked() {
    let passing = "atom target(x: i64) -> i64\n\
                   ensures: result >= x + 1;\n\
                   body: x + 1;\n\
                   atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
                   ensures: result >= x + 1;\n\
                   contract(f): ensures: result >= arg0 + 1;\n\
                   body: call(f, x);\n\
                   atom run(x: i64) -> i64\n\
                   ensures: result >= x + 1;\n\
                   body: apply(atom_ref(target), x);\n";
    let passing_result = run("verify", passing);
    assert!(passing_result.status.success(), "{}", text(&passing_result));

    let inspected = run("inspect-contract", passing);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let caller = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap();
    let transfer = &caller["higher_order_transfers"][0];
    assert_eq!(transfer["schema"], "mumei.higher-order-contract/v2");
    assert_eq!(transfer["status"], "metadata_coherent");
    assert!(transfer["expected"]["ensures"]["query"].is_null());
    assert_eq!(
        transfer["expected"]["ensures"]["query_status"],
        "unsupported_expression"
    );

    let failing = passing
        .replace("ensures: result >= x + 1;", "ensures: result >= x;")
        .replace("body: x + 1;", "body: x;");
    let failing_result = run("verify", &failing);
    assert!(
        !failing_result.status.success(),
        "{}",
        text(&failing_result)
    );
    assert!(
        text(&failing_result).contains("does not imply contract ensures"),
        "{}",
        text(&failing_result)
    );
}

#[test]
fn bitvec_semantics_marks_callback_queries_as_not_int_semantics() {
    let source = "atom target(x: i64) -> i64\n\
                 ensures: result >= x;\n\
                 body: x;\n\
                 atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
                 semantics: bitvec;\n\
                 ensures: result >= x;\n\
                 contract(f): ensures: result >= arg0;\n\
                 body: call(f, x);\n\
                 atom run(x: i64) -> i64\n\
                 ensures: result >= x;\n\
                 body: apply(atom_ref(target), x);\n";
    let inspected = run("inspect-contract", source);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let caller = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap();
    let transfer = &caller["higher_order_transfers"][0];
    assert_eq!(
        transfer["expected"]["ensures"]["query_status"],
        "not_int_semantics"
    );
    assert!(transfer["expected"]["ensures"]["query"].is_null());
    assert_eq!(
        transfer["expected"]["requires"]["query_status"],
        "not_int_semantics"
    );
    assert!(transfer["expected"]["requires"]["query"].is_null());
}

#[test]
fn malformed_bitvec_contract_clause_is_still_a_parse_error() {
    let source = "atom concrete(x: i64) -> i64\n\
                 semantics: bitvec;\n\
                 ensures: result >= x 0;\n\
                 body: x;\n\
                 atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
                 ensures: result >= x;\n\
                 contract(f): ensures: result >= arg0;\n\
                 body: call(f, x);\n\
                 atom run(x: i64) -> i64\n\
                 ensures: result >= x;\n\
                 body: apply(atom_ref(concrete), x);\n";
    let inspected = run("inspect-contract", source);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let caller = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap();
    let transfer = &caller["higher_order_transfers"][0];
    assert_eq!(transfer["status"], "unresolved");
    assert_eq!(transfer["reason"], "contract clause does not parse");
    assert_eq!(transfer["actual"]["ensures"]["query_status"], "parse_error");
    assert!(transfer["actual"]["ensures"]["query"].is_null());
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
        assert_eq!(actual["query_status"], "lowered");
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
