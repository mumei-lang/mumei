use std::process::{Command, Output};

fn verify_with_args(source: &str, bitvec_i64: bool, extra_args: &[&str]) -> Output {
    let root = tempfile::tempdir().unwrap();
    let fixture = root.path().join("guard_call.mm");
    std::fs::write(&fixture, source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command.arg("verify");
    if bitvec_i64 {
        command.arg("--bitvec-i64");
    }
    command.args(extra_args);
    command.arg(&fixture).output().unwrap()
}

fn verify(source: &str, bitvec_i64: bool) -> Output {
    verify_with_args(source, bitvec_i64, &[])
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

const HELPER: &str = "atom helper(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x;
    body: x;
";

#[test]
fn direct_guard_calls_discharge_requires_on_the_guard_path() {
    let invalid = format!(
        "{HELPER}
atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {{
        a if helper(a) >= 0 => 1,
        _ => 0
    }};
"
    );
    assert_reject(&invalid, "Call to 'helper': precondition");

    let prior_arm = format!(
        "{HELPER}
atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {{
        a if a < 0 => 0,
        a if helper(a) >= 0 => 1,
        _ => 2
    }};
"
    );
    assert_verify(&prior_arm);

    let prior_guard_miss = format!(
        "{HELPER}
atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {{
        a if a >= 0 => 0,
        a if helper(a) >= 0 => 1,
        _ => 2
    }};
"
    );
    assert_reject(&prior_guard_miss, "Call to 'helper': precondition");

    let short_circuit = format!(
        "{HELPER}
atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {{
        a if a < 0 || helper(a) >= 0 => 1,
        _ => 0
    }};
"
    );
    assert_verify(&short_circuit);
}

#[test]
fn indirect_guard_calls_discharge_requires() {
    let atomref = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: x < 0;
    ensures: result == 0 || result == 1;
    body: match x {
        a if call(atom_ref(positive), a) >= 0 => 1,
        _ => 0
    };
";
    assert_reject(
        atomref,
        "call(atom_ref(positive)): precondition 'x >= 0' may not hold",
    );

    let callback = "atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64
    requires: x < 0;
    ensures: result == 0 || result == 1;
    contract(f): requires: x >= 0;
    body: match x {
        a if call(f, a) >= 0 => 1,
        _ => 0
    };
";
    assert_reject(
        callback,
        "call_with_contract(f): precondition 'x >= 0' may not hold",
    );

    let atomref_prior_arm = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {
        a if a < 0 => 0,
        a if call(atom_ref(positive), a) >= 0 => 1,
        _ => 2
    };
";
    assert_verify(atomref_prior_arm);

    let callback_prior_arm = "atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    contract(f): requires: arg0 >= 0, ensures: result >= 0;
    body: match x {
        a if a < 0 => 0,
        a if call(f, a) >= 0 => 1,
        _ => 2
    };
";
    assert_verify(callback_prior_arm);
}

#[test]
fn indirect_guard_call_facts_are_available_on_the_evaluation_path() {
    let source = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom nonnegative(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x;
    body: x;

atom caller_ref(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: match x {
        a if call(atom_ref(nonnegative), call(atom_ref(positive), a)) >= 0 => 1,
        _ => 0
    };

atom apply(f: atom_ref(i64) -> i64, g: atom_ref(i64) -> i64, x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    contract(f): requires: arg0 >= 0, ensures: result >= 0;
    contract(g): requires: arg0 >= 0, ensures: result == arg0;
    body: match x {
        a if call(g, call(f, a)) >= 0 => 1,
        _ => 0
    };
";
    assert_verify(source);
}

#[test]
fn ensures_guard_calls_discharge_requires() {
    let source = "atom helper(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x;
    body: x;

atom caller(x: i64) -> i64
    requires: x < 0;
    ensures: match x {
        a if helper(a) >= 0 => result == x,
        _ => result == x
    };
    body: x;
";
    assert_reject(source, "Call to 'helper': precondition");
}

#[test]
fn refined_guard_arguments_are_checked_on_the_guard_path() {
    let source = "type NonNeg = i64 where v >= 0;

atom helper_refined(x: NonNeg) -> i64
    requires: true;
    ensures: result == x;
    body: x;

atom caller(x: i64) -> i64
    requires: x < 0;
    ensures: result == 0 || result == 1;
    body: match x {
        a if helper_refined(a) >= 0 => 1,
        _ => 0
    };
";
    assert_reject(source, "refinement on parameter 'x' (NonNeg) not satisfied");
}

#[test]
fn fixed_width_guard_arguments_use_the_ambient_solver() {
    let source = "atom helper_u32(x: u32) -> i64
    requires: true;
    ensures: result == 1;
    body: 1;

atom caller(x: u32) -> i64
    requires: x >= 0;
    ensures: result == 0 || result == 1;
    body: match x {
        a if helper_u32(a) > 0 => 1,
        _ => 0
    };
";
    assert_verify(source);
}

#[test]
fn guard_call_facts_are_available_on_the_evaluation_path() {
    let source = "atom helper(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom nonnegative(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x;
    body: x;

atom caller(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: match x {
        a if nonnegative(helper(a)) >= 0 => 1,
        _ => 0
    };
";
    assert_verify(source);
}

#[test]
fn skipped_guard_call_facts_do_not_hide_postcondition_failures() {
    let source = "atom helper(x: i64) -> i64
    requires: x >= 0;
    ensures: result == x && result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: true;
    ensures: result == 0;
    body: match x {
        a if a >= 0 && helper(a) >= 0 => 0,
        _ => 1
    };
";
    assert_reject(source, "Postcondition");
}

#[test]
fn skipped_refined_and_struct_facts_do_not_hide_postcondition_failures() {
    let refined = "type NonNeg = i64 where v >= 0;

atom helper_nonneg(x: i64) -> NonNeg
    requires: x >= 0;
    ensures: result == x;
    body: x;

atom caller(x: i64) -> i64
    requires: true;
    ensures: result == 0;
    body: match x {
        a if a >= 0 && helper_nonneg(a) >= 0 => 0,
        _ => 1
    };
";
    assert_reject(refined, "Postcondition");

    let structured = "struct NonNegBox {
    x: i64,
    invariant: self.x >= 0
}

atom helper_box(x: i64) -> NonNegBox
    requires: x >= 0;
    ensures: result.x == x;
    body: NonNegBox { x: x };

atom caller(x: i64) -> i64
    requires: true;
    ensures: result == 0;
    body: match x {
        a if a >= 0 && helper_box(a).x >= 0 => 0,
        _ => 1
    };
";
    assert_reject(structured, "Postcondition");
}

#[test]
fn skipped_effect_constraints_do_not_hide_postcondition_failures() {
    let source = "effect SecureHttpGet(url: Str) where starts_with(url, \"https://\");

atom caller(url: Str) -> i64
    effects: [SecureHttpGet(url)];
    requires: true;
    ensures: result == 0;
    body: match url {
        u if starts_with(u, \"https://\") && { perform SecureHttpGet.get(u); true } => 0,
        _ => 1
    };
";
    for bitvec_i64 in [false, true] {
        let output = verify_with_args(source, bitvec_i64, &["--disable-spurious-detection"]);
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
        assert!(
            text(&output).contains("Postcondition"),
            "bitvec_i64={bitvec_i64}: {}",
            text(&output)
        );
    }
}

#[test]
fn coverage_translation_does_not_consume_linear_guard_arguments_twice() {
    let source = "atom consumer(consume y: i64) -> i64
    requires: y >= 0;
    ensures: result >= 0;
    body: y;

atom caller(consume x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: match x {
        _ if consumer(x) >= 0 => 1,
        _ => 0
    };
";
    assert_verify(source);
}

#[test]
fn guard_arithmetic_obligations_use_only_the_arm_translation() {
    let valid = "atom helper(x: i64) -> i64
    requires: x > 0;
    ensures: result == x;
    body: x;

atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {
        a if a <= 0 || 10 / helper(a) > 0 => 1,
        _ => 0
    };
";
    assert_verify(valid);

    let invalid = "atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: match x {
        a if a != 0 || 10 / a > 0 => 1,
        _ => 0
    };
";
    assert_reject(invalid, "Potential division by zero");
}

#[test]
fn solverful_static_call_facts_make_single_guarded_arm_exhaustive() {
    let source = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: x >= 0;
    ensures: result == 1;
    body: match x {
        a if positive(a) >= 0 => 1
    };
";
    assert_verify(source);
}

#[test]
fn solverful_coverage_still_rejects_a_guarded_arm_with_a_gap() {
    let source = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: x >= 0;
    ensures: result == 1;
    body: match x {
        a if positive(a) > 0 => 1
    };
";
    assert_reject(source, "Match is not exhaustive");
}

#[test]
fn solverful_coverage_uses_the_enclosing_branch_path() {
    let source = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: true;
    ensures: result >= 0;
    body: if x >= 0 {
        match x {
            a if positive(a) >= 0 => 1
        }
    } else {
        0
    };
";
    assert_verify(source);
}

#[test]
fn solverless_clause_coverage_imports_call_facts() {
    let positive = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: x >= 0;
    ensures: match x {
        a if positive(a) >= 0 => result == x
    };
    body: x;
";
    assert_verify(positive);

    let negative = positive.replace("positive(a) >= 0", "positive(a) > 0");
    assert_reject(&negative, "Match is not exhaustive");
}

#[test]
fn solverful_callback_facts_make_single_guarded_arm_exhaustive() {
    let source = "atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64
    requires: x >= 0;
    ensures: result == 1;
    contract(f): requires: arg0 >= 0, ensures: result >= 0;
    body: match x {
        a if call(f, a) >= 0 => 1
    };
";
    assert_verify(source);
}

#[test]
fn solverful_coverage_imports_refined_return_domains() {
    let source = "type NonNeg = i64 where v >= 0;

atom identity(x: i64) -> NonNeg
    requires: x >= 0;
    ensures: true;
    body: x;

atom caller(x: i64) -> i64
    requires: x >= 0;
    ensures: result == 1;
    body: match x {
        a if identity(a) >= 0 => 1
    };
";
    assert_verify(source);
}
