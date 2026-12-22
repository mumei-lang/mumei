use serde_json::Value;
use std::process::Command;

fn verify(source: &str, rejected_with: Option<&str>) {
    for bitvec in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("if_call.mm");
        std::fs::write(&fixture, source).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
        command
            .args(["verify", "--json", "--disable-spurious-detection"])
            .arg("--report-dir")
            .arg(dir.path())
            .current_dir(dir.path());
        if bitvec {
            command.arg("--bitvec-i64");
        }
        let output = command.arg(&fixture).output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let details = format!("bitvec={bitvec}: {stdout}\n{stderr}\n{source}");
        let report: Value =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{details}"));
        if let Some(reason) = rejected_with {
            assert!(!output.status.success(), "{details}");
            assert!(stdout.contains(reason), "{details}");
        } else {
            assert!(output.status.success(), "{details}");
            assert_eq!(report["status"], "success", "{details}");
        }
    }
}

const HELPER: &str = "
atom nonnegative(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x && result >= 0;
    body: x;
";

#[test]
fn sibling_branches_do_not_inherit_callee_ensures() {
    for body in [
        "if x >= 0 { nonnegative(x); 0 } else { 1 }",
        "if x < 0 { 1 } else { nonnegative(x); 0 }",
        "if c { if x >= 0 { nonnegative(x); 0 } else { 1 } } else { 0 }",
        "if x >= 0 { if c { nonnegative(x); 0 } else { 0 } } else { 1 }",
    ] {
        verify(
            &format!(
                "{HELPER}
atom caller(x: i64, c: bool) -> i64
    requires: true;
    ensures: result == 0;
    body: {body};
"
            ),
            Some("postcondition_violated"),
        );
    }
}

#[test]
fn a_skipped_call_does_not_establish_input_facts_after_a_merge() {
    verify(
        "
extern \"Rust\" {
    fn positive(x: Int) -> bool
        requires: true;
        ensures: x > 0;
}

atom caller(x: Int, c: bool) -> bool
    requires: true;
    ensures: result == true;
    body: {
        if c { positive(x); 0 } else { 0 };
        x > 0
    };
",
        Some("postcondition_violated"),
    );
}

#[test]
fn conditional_facts_are_available_in_each_branch_and_on_the_merged_value() {
    verify(
        &format!(
            "{HELPER}
atom positive_piece(x: i64) -> i64
    requires: true;
    ensures: result >= 0 && (x < 0 || result == x);
    body: {{
        let y = if x < 0 {{ 0 }} else {{ nonnegative(nonnegative(x)) }};
        nonnegative(y)
    }};

atom choose(x: i64, y: i64, c: bool) -> i64
    requires: x >= 0 && y >= 0;
    ensures: (c && result == x) || (!c && result == y);
    body: if c {{ nonnegative(x) }} else {{ nonnegative(y) }};
"
        ),
        None,
    );
}

#[test]
fn refined_returns_and_struct_invariants_are_branch_local() {
    for (declaration, result_type, ensures, returned) in [
        (
            "type NonNeg = i64 where v >= 0;",
            "NonNeg",
            "result == x",
            "x",
        ),
        (
            "struct NonNegBox { x: i64, invariant: self.x >= 0 }",
            "NonNegBox",
            "result.x == x",
            "NonNegBox { x: x }",
        ),
    ] {
        verify(
            &format!(
                "{declaration}
atom helper(x: i64) -> {result_type}
    requires: x >= 0;
    ensures: {ensures};
    body: {returned};

atom caller(x: i64) -> i64
    requires: true;
    ensures: result == 0;
    body: if x >= 0 {{ helper(x); 0 }} else {{ 1 }};
"
            ),
            Some("postcondition_violated"),
        );
    }
}

#[test]
fn atom_refs_and_callbacks_confine_facts_but_keep_them_on_the_call_path() {
    for (parameters, contract, call) in [
        ("x: i64", "", "call(atom_ref(nonnegative), x)"),
        (
            "f: atom_ref(i64) -> i64, x: i64",
            "contract(f): requires: arg0 >= 0, ensures: result == arg0 && result >= 0;",
            "call(f, x)",
        ),
    ] {
        for (ensures, fallback, expected) in [
            ("result >= 0 && (x < 0 || result == x)", "0", None),
            ("result >= 0", "-1", Some("postcondition_violated")),
        ] {
            verify(
                &format!(
                    "{HELPER}
atom caller({parameters}) -> i64
    requires: true;
    ensures: {ensures};
    {contract}
    body: if x >= 0 {{ {call} }} else {{ {fallback} }};
"
                ),
                expected,
            );
        }
    }
}

#[test]
fn a_match_guard_respects_the_enclosing_if_path() {
    for (fallback, rejected_with) in [("0", None), ("1", Some("postcondition_violated"))] {
        verify(
            &format!(
                "{HELPER}
atom caller(x: i64) -> i64
    requires: true;
    ensures: result == 0;
    body: if x >= 0 {{
        match x {{
            a if nonnegative(a) >= 0 => 0,
            _ => 1
        }}
    }} else {{ {fallback} }};
"
            ),
            rejected_with,
        );
    }
}

#[test]
fn match_loop_and_acquire_checks_use_the_enclosing_if_path() {
    let positive = r#"extern "Rust" {
    fn positive_value(x: i64) -> i64
        requires: true;
        ensures: result > 0;
}
"#;

    verify(
        &format!(
            "{positive}
atom caller(x: i64, c: bool) -> i64
    requires: true;
    ensures: result == 0;
    body: if c {{
        let y = positive_value(x);
        match y {{
            a if a > 0 => 0
        }}
    }} else {{ 0 }};
"
        ),
        None,
    );

    verify(
        &format!(
            "{positive}
atom needs_positive(x: i64) -> i64
    requires: x > 0;
    ensures: result == x;
    body: x;

atom caller(x: i64, c: bool) -> i64
    requires: true;
    ensures: result == 0;
    body: if c {{
        let y = positive_value(x);
        let i = 0;
        while i < 1
            invariant: i >= 0 && i <= 1
            decreases: 1 - i
        {{
            needs_positive(y);
            i = i + 1
        }};
        0
    }} else {{ 0 }};
"
        ),
        None,
    );

    verify(
        &format!(
            "{positive}
resource counter {{ value: i64 }} priority: 1 mode: exclusive invariant: counter.value >= 0;

atom caller(x: i64, c: bool) -> i64
    resources: [counter];
    requires: true;
    ensures: result == 0;
    body: if c {{
        let y = positive_value(x);
        acquire counter {{
            counter.value = y;
            0
        }};
        0
    }} else {{ 0 }};
"
        ),
        None,
    );

    for (body, expected) in [
        (
            "match x { a if a > 0 => 0 }",
            "Match is not exhaustive",
        ),
        (
            "let y = x; let i = 0; while i < 1 invariant: i >= 0 && i <= 1 decreases: 1 - i { needs_positive(y); i = i + 1 }; 0",
            "precondition (requires) not satisfied",
        ),
        (
            "acquire counter { counter.value = x; 0 }; 0",
            "not re-established at unlock",
        ),
    ] {
        let extra_definitions = if body.contains("needs_positive") {
            "atom needs_positive(x: i64) -> i64
    requires: x > 0;
    ensures: result == x;
    body: x;
"
        } else {
            ""
        };
        let resource_definitions = if body.contains("acquire counter") {
            "resource counter { value: i64 } priority: 1 mode: exclusive invariant: counter.value >= 0;
"
        } else {
            ""
        };
        let resources_clause = if body.contains("acquire counter") {
            "resources: [counter];\n    "
        } else {
            ""
        };
        verify(
            &format!(
                "{extra_definitions}{resource_definitions}
atom caller(x: i64, c: bool) -> i64
    {resources_clause}requires: true;
    ensures: result == 0;
    body: if c {{ {body} }} else {{ 0 }};
"
            ),
            Some(expected),
        );
    }
}

#[test]
fn recursive_facts_prove_the_merged_result() {
    verify(
        "
atom split_count(n: i64) -> i64
    requires: n >= 0;
    ensures: result == n;
    decreases: n;
    body: if n <= 1 { n } else {
        let half = n / 2;
        split_count(half) + split_count(n - half)
    };
",
        None,
    );
}
