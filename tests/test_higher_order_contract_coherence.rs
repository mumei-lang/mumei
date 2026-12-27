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

fn inspected_transfer(source: &str) -> Value {
    let inspected = run("inspect-contract", source);
    assert!(inspected.status.success(), "{}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "run")
        .unwrap()["higher_order_transfers"][0]
        .clone()
}

fn assert_verification(source: &str, failure: Option<&str>) {
    let result = run("verify", source);
    match failure {
        None => assert!(result.status.success(), "{}", text(&result)),
        Some(failure) => {
            assert_eq!(result.status.code(), Some(1), "{}", text(&result));
            assert!(
                text(&result).contains(failure),
                "{failure}: {}",
                text(&result)
            );
        }
    }
}

#[test]
fn hierarchy_uses_normalized_leaves_and_parent_subsumption() {
    let source = FIXTURE
        .replace(
            "effect Audit;",
            "effect Root;\neffect Audit parent: Root;\neffect All includes: [Root, Other];",
        )
        .replace(" with [Audit]", " with [All, Root]")
        .replace(
            "effects: [Audit];\n    body: call",
            "effects: [All];\n    body: call",
        )
        .replace("effects: [Audit, Other];", "effects: [All];");
    assert_verification(&source, None);
    let transfer = inspected_transfer(&source);
    assert_eq!(transfer["status"], "metadata_coherent");
    assert_eq!(
        transfer["expected"]["resolved_effects"],
        serde_json::json!(["Other", "Root"])
    );
    assert_eq!(
        transfer["actual"]["resolved_effects"],
        serde_json::json!(["Audit"])
    );

    for annotation in ["", " with [Other]"] {
        let source = source.replace(" with [All, Root]", annotation);
        let transfer = inspected_transfer(&source);
        assert_eq!(transfer["status"], "incompatible");
        assert_verification(&source, Some("effect set is not contained"));
    }
    let stateful_leaf = source.replace("effect Root;", "effect Root initial: Open;");
    assert_eq!(
        inspected_transfer(&stateful_leaf)["reason"],
        "non-flat effect has no callback type representation"
    );

    let root = tempfile::tempdir().unwrap();
    let warm = run_in(root.path(), "verify", &source);
    assert!(warm.status.success(), "{}", text(&warm));
    let cached = run_in(root.path(), "verify", &source);
    assert!(text(&cached).contains("'run': skipped (unchanged, cached)"));
    let unlinked = source.replace("effect Audit parent: Root;", "effect Audit;");
    let edited = run_in(root.path(), "verify", &unlinked);
    assert_eq!(edited.status.code(), Some(1), "{}", text(&edited));
    assert!(!text(&edited).contains("'run': skipped (unchanged, cached)"));
    let unknown_parent = source.replace("parent: Root;", "parent: [Root, Missing];");
    assert_eq!(
        inspected_transfer(&unknown_parent)["reason"],
        "unresolved effect"
    );
    assert_verification(&unknown_parent, Some("unresolved effect"));
}

#[test]
fn resource_allowance_is_checked_on_both_sides_of_transfer() {
    let source = pure_fixture()
        .replace("atom publish", "resource Db priority: 1 mode: exclusive;\nresource Log priority: 2 mode: exclusive;\natom publish")
        .replace("body: n;", "resources: [Db];\n    body: { acquire Db { let v = n; }; n };")
        .replace("    contract(f): requires: arg0 >= 0, ensures: result == arg0;", "    resources: [Db, Log];\n    contract(f): resources: [Db, Log], ensures: result == arg0, requires: x >= 0;");
    assert_verification(&source, None);
    let transfer = inspected_transfer(&source);
    assert_eq!(
        transfer["expected"]["resources"],
        serde_json::json!(["Db", "Log"])
    );
    assert_eq!(transfer["actual"]["resources"], serde_json::json!(["Db"]));

    for clause in ["", "resources: [], ", "resources: [Log], "] {
        let missing = source.replace("resources: [Db, Log], ", clause);
        assert_verification(&missing, Some("resource set is not contained"));
    }
    let hidden = source.replacen("resources: [Db, Log];", "resources: [Db];", 1);
    assert_verification(
        &hidden,
        Some("allows resource 'Log' not declared by the atom"),
    );
    let hidden_target = source.replace("resources: [Db];", "");
    assert_verification(&hidden_target, None);
    assert_verification(
        &hidden_target.replace("resources: [Db, Log], ", "resources: [], "),
        Some("resource set is not contained"),
    );

    let root = tempfile::tempdir().unwrap();
    let initial = run_in(root.path(), "verify", &source);
    assert!(initial.status.success(), "{}", text(&initial));
    let cached = run_in(root.path(), "verify", &source);
    assert!(text(&cached).contains("'run': skipped (unchanged, cached)"));
    let without_declaration = run_in(root.path(), "verify", &hidden);
    assert_eq!(without_declaration.status.code(), Some(1));
    let output = text(&without_declaration);
    assert!(
        output.contains("allows resource 'Log' not declared by the atom"),
        "{output}"
    );
    assert!(
        !output.contains("'run': skipped (unchanged, cached)"),
        "{output}"
    );
    let edited = run_in(
        root.path(),
        "verify",
        &source.replace("resources: [Db, Log], ", "resources: [Log], "),
    );
    assert_eq!(edited.status.code(), Some(1), "{}", text(&edited));
    assert!(
        text(&edited).contains("resource set is not contained"),
        "{}",
        text(&edited)
    );

    let locked = source.replace("body: call(f, x);", "body: { acquire Log { call(f, x) } };");
    assert_verification(&locked, Some("Callback resource hierarchy violation"));
}

#[test]
fn callback_resource_allowance_covers_reachable_atoms() {
    let source = "resource Db priority: 1 mode: exclusive;\n\
        atom helper(n: i64) -> i64 body: n;\n\
        atom target(n: i64) -> i64 body: helper(n);\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
        contract(f): resources: []; body: call(f, x);\n\
        atom run(x: i64) -> i64 body: apply(atom_ref(target), x);";
    let root = tempfile::tempdir().unwrap();
    let warm = run_in(root.path(), "verify", source);
    assert!(warm.status.success(), "{}", text(&warm));
    assert_eq!(
        inspected_transfer(source)["actual"]["resources"],
        serde_json::json!([])
    );

    let declared = source.replace(
        "atom helper(n: i64) -> i64 body: n;",
        "atom helper(n: i64) -> i64 resources: [Db]; body: n;",
    );
    let edited = run_in(root.path(), "verify", &declared);
    assert_eq!(edited.status.code(), Some(1), "{}", text(&edited));
    assert!(
        text(&edited).contains("resource set is not contained"),
        "{}",
        text(&edited)
    );

    let acquired_through_alias = source
        .replace(
            "atom helper(n: i64) -> i64 body: n;",
            "atom helper(n: i64) -> i64 body: { acquire Db { let v = n; }; n };",
        )
        .replace(
            "body: helper(n);",
            "body: { let helper_ref = atom_ref(helper); call(helper_ref, n) };",
        );
    for target in [declared, acquired_through_alias] {
        assert_eq!(
            inspected_transfer(&target)["actual"]["resources"],
            serde_json::json!(["Db"])
        );
        assert_verification(&target, Some("resource set is not contained"));
        assert_verification(
            &target.replace(
                "contract(f): resources: [];",
                "resources: [Db]; contract(f): resources: [Db];",
            ),
            None,
        );
    }
}

#[test]
fn an_unresolved_indirect_call_cannot_hide_callback_resources() {
    let source = "resource Db priority: 1 mode: exclusive;\n\
        atom helper(n: i64) -> i64 resources: [Db]; body: n;\n\
        atom pure(n: i64) -> i64 body: n;\n\
        atom target(n: i64) -> i64 body: { let f = atom_ref(pure); call(f, n) };\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
        contract(f): resources: []; body: call(f, x);\n\
        atom run(x: i64) -> i64 body: apply(atom_ref(target), x);";
    assert_verification(source, None);
    let shadow = source.replace(
        "let f = atom_ref(pure); call(f, n)",
        "let helper = |x| x; helper(n)",
    );
    assert_verification(&shadow, None);
    let ambiguous = source.replace(
        "atom_ref(pure); call(f, n)",
        "if n > 0 { atom_ref(helper) } else { atom_ref(pure) }; call(f, n)",
    );
    for src in [
        ambiguous,
        source.replace("atom_ref(pure);", "atom_ref(missing);"),
    ] {
        let row = inspected_transfer(&src);
        assert_eq!(row["status"], "unresolved");
        assert_eq!(
            row["reason"],
            "cannot determine resources of an unresolved indirect call"
        );
    }
    assert_verification(
        &source.replace(
            "atom_ref(pure); call(f, n)",
            "if n > 0 { atom_ref(helper) } else { atom_ref(pure) }; call(f, n)",
        ),
        Some("cannot determine resources of an unresolved indirect call"),
    );
}

#[test]
fn callback_resource_order_checks_the_evaluated_callee_under_a_lock() {
    let source = "resource Db priority: 1 mode: exclusive;\n\
        resource Log priority: 2 mode: exclusive;\n\
        atom target(x: i64) -> i64 resources: [Db]; body: { acquire Db { x } };\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64 resources: [Db, Log];\n\
        contract(f): resources: [Db]; body: { acquire Log { call({ f }, x) } };\n\
        atom run(x: i64) -> i64 body: apply(atom_ref(target), x);";
    assert_verification(source, Some("may acquire 'Db' while 'Log' is held"));
    assert_verification(
        &source.replace("call({ f }, x)", "call(if x >= 0 { f } else { f }, x)"),
        Some("Callback resource hierarchy violation"),
    );
    assert_verification(
        &source
            .replace("acquire Log", "acquire Db")
            .replace(
                "contract(f): resources: [Db];",
                "contract(f): resources: [Log];",
            )
            .replace(
                "resources: [Db]; body: { acquire Db",
                "resources: [Log]; body: { acquire Log",
            ),
        None,
    );
    assert_verification(
        &source.replace("contract(f): resources: [Db]; ", ""),
        Some("indirect call has no known resource allowance"),
    );
}

#[test]
fn callback_allowances_follow_lock_order_at_calls_to_higher_order_atoms() {
    let source = "resource Low priority: 1 mode: exclusive;\n\
        resource Db priority: 2 mode: exclusive;\n\
        resource High priority: 3 mode: exclusive;\n\
        atom target(x: i64) -> i64 resources: [Db]; body: { acquire Db { x } };\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64 resources: [Db];\n\
        contract(f): resources: [Db]; body: call(f, x);\n\
        atom run(x: i64) -> i64 resources: [LOCK]; body: { acquire LOCK { CALL } };";
    for call in [
        "apply(atom_ref(target), x)",
        "call(atom_ref(apply), atom_ref(target), x)",
    ] {
        let source = source.replace("CALL", call);
        assert_verification(&source.replace("LOCK", "Low"), None);
        for held in ["Db", "High"] {
            assert_verification(
                &source.replace("LOCK", held),
                Some(&format!(
                    "'apply.f' may acquire 'Db' while '{held}' is held"
                )),
            );
        }
    }
}

#[test]
fn higher_order_calls_in_specifications_do_not_acquire_caller_locks() {
    let source = "resource Db priority: 1 mode: exclusive;\n\
        atom target(x: i64) -> i64 resources: [Db]; ensures: result == x;\n\
        body: { acquire Db { x } };\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64 resources: [Db];\n\
        contract(f): resources: [Db], ensures: result == arg0;\n\
        ensures: result == x; body: call(f, x);\n\
        atom spec(x: i64) -> i64 CLAUSES body: x;\n\
        atom run(x: i64) -> i64 resources: [Db];\n\
        body: { acquire Db { CALL } };";
    for clauses in [
        "ensures: result == apply(atom_ref(target), x);",
        "requires: apply(atom_ref(target), x) == x || true; ensures: result == x;",
    ] {
        for call in ["spec(x)", "call(atom_ref(spec), x)"] {
            let source = source.replace("CLAUSES", clauses);
            assert_verification(&source.replace("CALL", call), None);
            assert_verification(
                &source.replace(
                    "CALL",
                    &format!("let y = {call}; apply(atom_ref(target), y)"),
                ),
                Some("'apply.f' may acquire 'Db' while 'Db' is held"),
            );
        }
    }
}

#[test]
fn callback_resources_accept_keyword_names() {
    let source = "resource shared priority: 1 mode: exclusive;\n\
        atom target(x: i64) -> i64 resources: [shared]; body: { acquire shared { x } };\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64 resources: [shared];\n\
        contract(f): resources: [shared]; body: call(f, x);\n\
        atom run(x: i64) -> i64 body: apply(atom_ref(target), x);";
    assert_verification(source, None);
    let transfer = inspected_transfer(source);
    assert_eq!(
        transfer["expected"]["resources"],
        serde_json::json!(["shared"])
    );
    assert_eq!(
        transfer["actual"]["resources"],
        serde_json::json!(["shared"])
    );

    assert_verification(
        &source.replace(
            "contract(f): resources: [shared]",
            "contract(f): resources: []",
        ),
        Some("resource set is not contained"),
    );
    assert_rejected(
        "contract(f): resources: [shared, +]",
        true,
        4,
        "expected resources: [Name, ...]",
    );
}

#[test]
fn component_only_contracts_enable_transfer_checks() {
    let source = "atom target(n: i64) -> i64 body: n;\n\
        atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
        contract(f): COMPONENT; body: call(f, x);\n\
        atom run(x: i64) -> i64 body: apply(atom_ref(target), x);";
    for (clause, status) in [
        ("resources: []", "not_declared"),
        ("termination: total", "declared_total"),
    ] {
        let source = source.replace("COMPONENT", clause);
        assert_verification(&source, None);
        let transfer = inspected_transfer(&source);
        assert_eq!(transfer["status"], "metadata_coherent");
        assert_eq!(transfer["expected"]["requires"]["origin"], "default");
        assert_eq!(transfer["expected"]["termination_status"], status);
    }
}

#[test]
fn termination_total_admits_measures_but_not_unmeasured_loops() {
    let source = pure_fixture().replace(
        "ensures: result == arg0;",
        "termination: total, ensures: result == arg0;",
    );
    assert_verification(&source, None);
    assert_eq!(
        inspected_transfer(&source)["actual"]["termination_status"],
        "not_declared"
    );
    let measured = source.replace("body: n;", "decreases: n; body: n;");
    assert_verification(&measured, None);
    let transfer = inspected_transfer(&measured);
    assert_eq!(transfer["expected"]["termination_status"], "declared_total");
    assert_eq!(transfer["actual"]["termination_status"], "declared_measure");
    assert_verification(
        &measured.replace("termination: total, ", ""),
        Some("termination component"),
    );
    let root = tempfile::tempdir().unwrap();
    let base = source.replace("termination: total, ", "");
    let warm = run_in(root.path(), "verify", &base);
    assert!(warm.status.success(), "{}", text(&warm));
    let cached = run_in(root.path(), "verify", &base);
    assert!(text(&cached).contains("'run': skipped (unchanged, cached)"));
    let edited = run_in(
        root.path(),
        "verify",
        &base.replace("body: n;", "decreases: n; body: n;"),
    );
    assert_eq!(edited.status.code(), Some(1), "{}", text(&edited));
    assert!(
        text(&edited).contains("termination component"),
        "{}",
        text(&edited)
    );
    let looping = source.replace(
        "body: n;",
        "body: { while false invariant: true { let u = n; } n };",
    );
    assert_eq!(
        inspected_transfer(&looping)["actual"]["termination_status"],
        "unsupported_loop"
    );
    assert_verification(&looping, Some("termination: total does not support loops"));
    assert_verification(
        &looping.replace("body: { while", "decreases: n; body: { while"),
        Some("termination: total does not support loops"),
    );
    assert_verification(
        &source.replace("atom publish", "async atom publish"),
        Some("cancellation/concurrency"),
    );
}

#[test]
fn compound_queries_share_ids_across_parameter_names_and_are_enforced() {
    let source = r#"
        atom target(flag: bool, count: i64) -> bool
            requires: ((flag || !flag) && ((count + 1) * 2 - 2 >= 0));
            ensures: (result == flag) && ((count >= 0) => (result != !flag));
            body: flag;
        atom apply(f: atom_ref(bool, i64) -> bool, ready: bool, n: i64) -> bool
            requires: n >= 0;
            ensures: result == ready;
            contract(f): requires: (arg0 || !arg0) && ((y + 1) * 2 - 2 >= 0),
                ensures: (result == x) && ((arg1 >= 0) => (result != !arg0));
            body: call(f, ready, n);
        atom run(b: bool, n: i64) -> bool
            requires: n >= 0;
            ensures: result == b;
            body: apply(atom_ref(target), b, n);
    "#;
    assert_verification(source, None);
    let transfer = inspected_transfer(source);
    for clause in ["requires", "ensures"] {
        for field in ["query", "query_id"] {
            let expected = &transfer["expected"][clause][field];
            assert!(!expected.is_null(), "{transfer}");
            assert_eq!(expected, &transfer["actual"][clause][field]);
        }
    }
    let unequal = source
        .replace(
            "ensures: (result == flag) && ((count >= 0) => (result != !flag));",
            "ensures: result != flag;",
        )
        .replace("body: flag;", "body: !flag;");
    assert_verification(&unequal, Some("does not imply contract ensures"));
}

const COHERENT: &str = "metadata_coherent";
const INCOMPATIBLE: &str = "incompatible";
const UNRESOLVED: &str = "unresolved";

fn tracked_source(body: &str) -> String {
    format!(
        "{}
         atom bad(n: i64) -> i64 requires: n >= 0; ensures: result == n; decreases: n; body: n;
         atom outer(n: i64) -> i64 ensures: result == n; body: n;
         atom tracked(x: i64, input: atom_ref(i64) -> i64) -> i64
             requires: x >= 0;
             ensures: result == x;
             body: {body};",
        pure_fixture()
    )
}

fn assert_inspected_transfers(source: &str, body: &str, expected: &[&str]) {
    let inspected = run("inspect-contract", source);
    assert!(inspected.status.success(), "{body}: {}", text(&inspected));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let tracked = report["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|atom| atom["name"] == "tracked")
        .unwrap();
    let rows = tracked["higher_order_transfers"].as_array();
    let rows = rows.map_or(&[][..], Vec::as_slice);
    assert_eq!(rows.len(), expected.len(), "{body}: {tracked}");
    for (row, status) in rows.iter().zip(expected) {
        assert_eq!(row["parameter"], 0, "{body}: {row}");
        assert_eq!(row["status"], *status, "{body}: {row}");
        match *status {
            COHERENT => assert!(row["actual"].is_object(), "{body}: {row}"),
            INCOMPATIBLE => assert_eq!(
                row["reason"], "termination component has no callback type representation",
                "{body}"
            ),
            UNRESOLVED => {
                assert!(row["actual"].is_null(), "{body}: {row}");
                assert_eq!(row["reason"], "a concrete atom_ref is required", "{body}");
            }
            _ => unreachable!(),
        }
    }
}

fn assert_tracked_transfer(body: &str, expected: &[&str]) {
    let source = tracked_source(body);
    assert_inspected_transfers(&source, body, expected);
    let verified = run("verify", &source);
    let output = text(&verified);
    if let Some(status) = expected.iter().find(|&&status| status != COHERENT) {
        let reason = if *status == UNRESOLVED {
            "a concrete atom_ref is required"
        } else {
            "termination component"
        };
        assert_eq!(verified.status.code(), Some(1), "{body}: {output}");
        assert!(
            output.contains(&format!(
                "Callback contract coherence for apply.f: {reason}"
            )),
            "{body}: {output}"
        );
    } else {
        assert!(verified.status.success(), "{body}: {output}");
        assert!(output.contains("'tracked': verified"), "{body}: {output}");
    }
}

#[test]
fn tracks_local_and_nested_callback_transfers() {
    for (body, count) in [
        ("x", 0),
        ("{ let f = atom_ref(publish); apply(f, x) }", 1),
        ("{ let f = atom_ref(publish); let g = f; apply(g, x) }", 1),
        (
            "{ let f = atom_ref(publish); let g = atom_ref(publish); apply(f, apply(g, x)) }",
            2,
        ),
        ("{ let f = atom_ref(publish); outer(apply(f, x)) }", 1),
        (
            "{ let f = atom_ref(publish); if x == 0 { apply(f, x) } else { apply(f, x) } }",
            2,
        ),
        (
            "{ let f = atom_ref(publish); match x { 0 => apply(f, x), _ => apply(f, x) } }",
            2,
        ),
        (
            "{ let f = atom_ref(publish); call(atom_ref(apply), f, x) }",
            1,
        ),
        (
            "{ let f = atom_ref(publish); let ap = atom_ref(apply); call(ap, f, x) }",
            1,
        ),
        ("apply({ let f = atom_ref(publish); f }, x)", 1),
        (
            "apply(if x == 0 { atom_ref(publish) } else { atom_ref(publish) }, x)",
            1,
        ),
        (
            "apply(match x { 0 => atom_ref(publish), _ => atom_ref(publish) }, x)",
            1,
        ),
    ] {
        assert_tracked_transfer(body, &vec![COHERENT; count]);
    }
}

#[test]
fn local_lambda_calls_do_not_report_transfers_to_the_shadowed_atom() {
    assert_tracked_transfer("{ let apply = |f: i64, n: i64| n; apply(0, x) }", &[]);
    assert_tracked_transfer(
        "{ let identity = |f: i64, n: i64| n; let apply = identity; apply(0, x) }",
        &[],
    );
    assert_tracked_transfer(
        "{ let apply = |f: i64, n: i64| n; let f = atom_ref(publish); apply(0, call(atom_ref(apply), f, x)) }",
        &[COHERENT],
    );
    assert_tracked_transfer(
        "{ let apply = |f: i64, n: i64| n; if x == 0 { apply = |f: i64, n: i64| 0; x } else { apply = |f: i64, n: i64| n; x }; apply(0, x) }",
        &[UNRESOLVED],
    );
}

#[test]
fn verifier_prefers_local_lambdas_over_contracted_atoms() {
    for body in [
        "{ { let apply = |f: i64, n: i64| n; x }; apply(0, x) }",
        "{ let apply = |f: i64, n: i64| n; match x { apply => apply(0, x) } }",
        "{ let apply = |f: i64, n: i64| n; match x { _ => { apply = atom_ref(publish); x } }; apply(0, x) }",
        "{ if x == 0 { let apply = |f: i64, n: i64| n; x } else { x }; apply(0, x) }",
        "{ let invoke = |apply, n: i64| apply(0, n); invoke(|f: i64, n: i64| n, x) }",
    ] {
        let source = tracked_source(body);
        let verified = run("verify", &source);
        assert!(verified.status.success(), "{body}: {}", text(&verified));
        assert!(text(&verified).contains("'tracked': verified"), "{body}: {}", text(&verified));
        assert_inspected_transfers(&source, body, &[UNRESOLVED]);
    }
}

#[test]
fn aggregate_binders_shadow_callback_aliases() {
    assert_tracked_transfer(
        "{ let f = atom_ref(publish); sum(f, 0, 1, apply(f, x)) }",
        &[UNRESOLVED],
    );
}

#[test]
fn loop_condition_assignments_do_not_escape_the_condition() {
    assert_tracked_transfer(
        "{ let f = atom_ref(publish); let i = 0; while ({ f = atom_ref(publish); i < x }) invariant: i >= 0 decreases: x - i { i = i + 1; }; apply(f, x) }",
        &[UNRESOLVED],
    );
}

#[test]
fn aliased_recursive_atom_refs_check_termination() {
    let verified = run(
        "verify",
        "atom recur(n: i64) -> i64 ensures: result == 0;
         body: { let f = atom_ref(recur); call(f, n) };",
    );
    assert!(!verified.status.success(), "{}", text(&verified));
    assert!(
        text(&verified).contains("members are missing `decreases`"),
        "{}",
        text(&verified)
    );

    for (arg, terminates) in [("n - 1", true), ("n", false)] {
        let source = format!(
            "atom recur(n: i64) -> i64
                 requires: n >= 0;
                 ensures: result == 0;
                 decreases: n;
                 body: if n == 0 {{ 0 }} else {{ let f = atom_ref(recur); call(f, {arg}) }};"
        );
        let verified = run("verify", &source);
        assert_eq!(verified.status.success(), terminates, "{}", text(&verified));
        if !terminates {
            assert!(text(&verified).contains("Termination measure violation"));
        }
    }
}

#[test]
fn callback_transfers_respect_shadowing() {
    for (body, status) in [
        (
            "{ let f = atom_ref(publish); { let f = atom_ref(bad); apply(f, x) } }",
            INCOMPATIBLE,
        ),
        (
            "{ let f = atom_ref(bad); { let f = atom_ref(publish); x }; apply(f, x) }",
            INCOMPATIBLE,
        ),
        (
            "{ let f = atom_ref(publish); { let f = input; apply(f, x) } }",
            UNRESOLVED,
        ),
        (
            "{ let f = atom_ref(publish); { let f = atom_ref(bad); x }; apply(f, x) }",
            COHERENT,
        ),
        (
            "{ let f = atom_ref(publish); match x { f => apply(f, x) } }",
            UNRESOLVED,
        ),
        (
            "{ let f = atom_ref(publish); if forall(f, 0, 1, apply(f, x) >= 0) { x } else { x } }",
            UNRESOLVED,
        ),
    ] {
        assert_tracked_transfer(body, &[status]);
    }
}

#[test]
fn callback_transfers_respect_reassignment_and_joins() {
    for (body, status) in [
        ("{ let f = atom_ref(publish); f = atom_ref(bad); apply(f, x) }", INCOMPATIBLE),
        ("{ let f = atom_ref(bad); f = atom_ref(publish); apply(f, x) }", COHERENT),
        ("{ let f = atom_ref(publish); { f = atom_ref(bad); x }; apply(f, x) }", INCOMPATIBLE),
        ("{ let f = atom_ref(publish); if x == 0 { f = atom_ref(bad); x } else { x }; apply(f, x) }", UNRESOLVED),
        ("{ let f = atom_ref(bad); if x == 0 { f = atom_ref(publish); x } else { f = atom_ref(publish); x }; apply(f, x) }", COHERENT),
        ("{ let f = atom_ref(publish); match x { 0 => { f = atom_ref(bad); x }, _ => x }; apply(f, x) }", UNRESOLVED),
        ("{ let f = atom_ref(bad); match x { 0 => { f = atom_ref(publish); x }, _ => { f = atom_ref(publish); x } }; apply(f, x) }", COHERENT),
        ("{ let f = atom_ref(publish); let g = atom_ref(publish); let m = match { f = g; g = atom_ref(bad); x } { _ => x }; apply(f, x) }", COHERENT),
        ("{ let f = atom_ref(publish); let i = 0; while i < x invariant: i >= 0 decreases: x - i { f = atom_ref(bad); i = i + 1; }; apply(f, x) }", UNRESOLVED),
        ("{ let f = atom_ref(publish); let i = 0; while i < x invariant: i >= 0 decreases: x - i { let f = atom_ref(publish); f = atom_ref(bad); i = i + 1; }; apply(f, x) }", COHERENT),
        ("{ let f = atom_ref(bad); let skipped = x == 0 && { f = atom_ref(publish); true }; apply(f, x) }", UNRESOLVED),
        ("{ let f = atom_ref(publish); match x { _ if { f = atom_ref(bad); false } => x, _ => apply(f, x) } }", UNRESOLVED),
    ] {
        assert_tracked_transfer(body, &[status]);
    }
}

#[test]
fn unresolved_callback_targets_fail_closed() {
    for body in [
        "apply(input, x)",
        "{ let f = |n: i64| n; apply(f, x) }",
        "apply(call(atom_ref(publish), x), x)",
        "apply(if x == 0 { atom_ref(publish) } else { atom_ref(bad) }, x)",
        "{ let ap = atom_ref(apply); call(ap, input, x) }",
    ] {
        assert_tracked_transfer(body, &[UNRESOLVED]);
    }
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
                   ensures: result >= x + 2 / 2;\n\
                   body: x + 1;\n\
                   atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
                   ensures: result >= x + 2 / 2;\n\
                   contract(f): ensures: result >= arg0 + 2 / 2;\n\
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
        .replace("ensures: result >= x + 2 / 2;", "ensures: result >= x;")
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
            "body: { let f = |n: i64| n; apply(f, x) };",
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

fn callback_shape(clause: &str, with_caller: bool) -> Output {
    let mut source = format!(
        "atom target(n: i64) -> i64 ensures: result == n; body: n;\n\
         atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64\n\
         {clause};\n\
         body: call(f, x);\n"
    );
    if with_caller {
        source.push_str("atom run(x: i64) -> i64 body: apply(atom_ref(target), x);\n");
    }
    run("verify", &source)
}

fn assert_rejected(clause: &str, with_caller: bool, code: i32, diagnostic: &str) {
    let result = callback_shape(clause, with_caller);
    assert_eq!(
        result.status.code(),
        Some(code),
        "{clause} (caller: {with_caller}): {}",
        text(&result)
    );
    assert!(
        text(&result).contains(diagnostic),
        "{clause} (caller: {with_caller}): {}",
        text(&result)
    );
}

#[test]
fn a_well_formed_callback_shape_verifies() {
    for with_caller in [false, true] {
        let result = callback_shape(
            "contract(f): requires: arg0 == arg0, ensures: result == arg0",
            with_caller,
        );
        assert!(result.status.success(), "{}", text(&result));
    }
}

#[test]
fn malformed_callback_contracts_are_syntax_errors() {
    let invalid = "invalid callback contract for 'f' in 'apply'";
    for (clause, diagnostic) in [
        ("contract(f): requires: arg0 >= , ensures: true", invalid),
        ("contract(f): ensures: result >= (", invalid),
        ("contract(f): requires: true, ensures: ", invalid),
        ("contract(f): requires: true, ensure: false", invalid),
        ("contract(f): ensures: true, ensures: false", invalid),
        ("contract(f): resources: [], resources: [Db]", invalid),
        (
            "contract(f): termination: total, termination: total",
            invalid,
        ),
        ("contract(f): termination: partial", invalid),
        ("contract(f): resources: Db", invalid),
        ("contract(f): resources: [Db Log]", invalid),
        (
            "contract(f): resources: [Db,]",
            "expected resources: [Name, ...]",
        ),
        (
            "contract(f): termination: total, typo: true",
            "unknown clause 'typo'",
        ),
        ("contract(f): effect_pre: { Door: Open }", invalid),
        ("contract(f): effect_post: { Door: Closed }", invalid),
        (
            "contract(f): requires: true ensures: false",
            "missing its terminating `;`",
        ),
        ("contract(f): bogus", "missing callback contract clauses"),
        (
            "contract(x): ensures: true",
            "requires a unique atom_ref parameter",
        ),
        (
            "contract(g): ensures: true",
            "requires a unique atom_ref parameter",
        ),
    ] {
        for with_caller in [false, true] {
            assert_rejected(clause, with_caller, 4, diagnostic);
        }
    }
}

#[test]
fn unsupported_callback_clauses_fail_verification() {
    for (clause, alone, transferred) in [
        (
            "contract(f): requires: arg0 + 1",
            "requires 'arg0 + 1' must be boolean",
            "contract requires 'arg0 + 1' must be boolean",
        ),
        (
            "contract(f): requires: nosuch(arg0)",
            "Unknown function: nosuch",
            "Unknown function: nosuch",
        ),
        (
            "contract(f): ensures: nosuch(result)",
            "Unknown function: nosuch",
            "Unknown function: nosuch",
        ),
        (
            "contract(f): requires: nosuch >= 0",
            "precondition 'nosuch >= 0' may not hold",
            "precondition 'nosuch >= 0' may not hold",
        ),
    ] {
        assert_rejected(clause, false, 1, alone);
        assert_rejected(clause, true, 1, transferred);
    }
}

#[test]
fn an_unsupported_callback_guarantee_rejects_the_transfer() {
    for (clause, diagnostic) in [
        ("contract(f): ensures: arg0 + 1", "ensures must be boolean"),
        (
            "contract(f): ensures: nosuch >= 0",
            "does not imply contract ensures",
        ),
    ] {
        assert_rejected(clause, true, 1, diagnostic);
    }
}

#[test]
fn a_boolean_callback_guarantee_naming_only_the_result_verifies() {
    let source = "atom target(b: bool) -> bool ensures: result; body: true;\n\
        atom apply(f: atom_ref(bool) -> bool, b: bool) -> bool\n\
        requires: b;\n\
        contract(f): requires: arg0, ensures: result;\n\
        body: call(f, b);\n\
        atom run(b: bool) -> bool requires: b; body: apply(atom_ref(target), b);\n";
    let result = run("verify", source);
    assert!(result.status.success(), "{}", text(&result));
}

#[test]
fn a_boolean_callback_result_is_a_boolean_in_a_chained_callback() {
    for (case, first_guarantee, body, expected) in [
        ("nested", ", ensures: result", "call(g, call(f, b))", true),
        (
            "let_bound",
            ", ensures: result",
            "{ let first = call(f, b); call(g, first) }",
            true,
        ),
        ("unguaranteed", "", "call(g, call(f, b))", false),
    ] {
        let source = format!(
            "atom apply(f: atom_ref(bool) -> bool, g: atom_ref(bool) -> bool, b: bool) -> bool\n\
             requires: b;\n\
             contract(f): requires: arg0{first_guarantee};\n\
             contract(g): requires: arg0, ensures: result;\n\
             ensures: result;\n\
             body: {body};\n"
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
                text(&output).contains("call_with_contract(g): precondition 'arg0' may not hold"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn an_aliased_callback_keeps_its_contract_and_result_type() {
    for (case, requires, body, expected) in [
        (
            "branches",
            "arg0",
            "if c { call(f, b) } else { let g = f; call(g, b) }",
            true,
        ),
        (
            "alias_of_alias",
            "arg0",
            "{ let g = f; let h = g; call(h, b) }",
            true,
        ),
        ("precondition", "!arg0", "{ let g = f; call(g, b) }", false),
    ] {
        let source = format!(
            "atom apply(f: atom_ref(bool) -> bool, b: bool, c: bool) -> bool\n\
             requires: b;\n\
             contract(f): requires: {requires}, ensures: result;\n\
             ensures: result;\n\
             body: {body};\n"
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
                text(&output).contains("precondition '! arg0' may not hold"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn an_aliased_callback_keeps_its_argument_domains() {
    for (case, requires, expected) in [
        ("in_range", "n >= 0 && n <= 4294967295", true),
        ("above_u32_max", "n >= 0", false),
    ] {
        let source = format!(
            "atom apply(f: atom_ref(u32) -> u32, n: i64) -> i64\n\
             requires: {requires};\n\
             contract(f): ensures: result >= 0;\n\
             ensures: result >= 0;\n\
             body: {{ let g = f; call(g, n) }};\n"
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
                text(&output).contains("may be outside the 'u32' domain"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn a_callee_is_resolved_before_its_arguments_reassign_it() {
    for (case, first, second, expected) in [
        ("callee_accepts", "arg0 >= 0", "arg0 > 0", true),
        ("callee_rejects", "arg0 > 0", "arg0 >= 0", false),
    ] {
        let source = format!(
            "atom apply(f: atom_ref(i64) -> i64, h: atom_ref(i64) -> i64) -> i64\n\
             requires: true;\n\
             contract(f): requires: {first};\n\
             contract(h): requires: {second};\n\
             ensures: true;\n\
             body: {{ let g = f; call(g, {{ g = h; 0 }}) }};\n"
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
                text(&output).contains("precondition 'arg0 > 0' may not hold"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn callback_argument_names_do_not_clobber_the_callers() {
    for (case, body) in [
        ("direct", "call(f, [0, 0], arg0)"),
        ("aliased", "{ let g = f; call(g, [0, 0], arg0) }"),
    ] {
        let source = format!(
            "atom apply(f: atom_ref([u32], [u32]) -> i64, arg0: [u32]) -> i64\n\
             requires: len(arg0) == 1 && arg0[0] >= 0 && arg0[0] <= 10;\n\
             ensures: true;\n\
             body: {body};\n"
        );
        let output = run("verify", &source);
        assert!(output.status.success(), "{case}: {}", text(&output));
    }
}
