//! Integration tests for `--check-i64-overflow`.
//!
//! The default `Int` encoding is unbounded, so `epoch + 1` never overflows in
//! a proof while the compiled `i64` wraps (or panics in a checked build). The
//! flag rejects a body `+`, `-`, `*`, or signed `/` whose operands can produce a
//! result outside the target integer range (including `MIN / -1`). Contracts keep
//! unbounded arithmetic.

use std::process::Command;

fn verify(tag: &str, source: &str, extra: &[&str]) -> std::process::Output {
    let dir = std::env::temp_dir().join(format!(
        "mumei_check_i64_overflow_{}_{}",
        std::process::id(),
        tag
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale temp dir");
    }
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let fixture = dir.join("overflow.mm");
    std::fs::write(&fixture, source).expect("write fixture");
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .args(extra)
        .arg("--report-dir")
        .arg(&dir)
        .arg(&fixture)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to run mumei verify")
}

fn text(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

const UNBOUNDED_INC: &str = "atom next_epoch(epoch: i64) -> i64\n\
    requires: epoch >= 0;\n\
    ensures: result == epoch + 1;\n\
    body: { epoch + 1 };\n";

#[test]
fn division_definedness_probe_documents_current_verifier_checks() {
    let division_by_zero = "atom f(x: i64, y: i64) -> i64\n\
        requires: true;\n\
        ensures: true;\n\
        body: x / y;\n";
    let guarded_division = "atom f(x: i64, y: i64) -> i64\n\
        requires: y != 0;\n\
        ensures: true;\n\
        body: x / y;\n";

    let zero_output = verify("division_zero_probe", division_by_zero, &["--json"]);
    assert_eq!(zero_output.status.code(), Some(1), "{}", text(&zero_output));
    assert!(text(&zero_output).contains("\"failure_type\": \"division_by_zero\""));

    let guarded_output = verify("division_guard_probe", guarded_division, &["--json"]);
    assert!(guarded_output.status.success(), "{}", text(&guarded_output));
    assert!(text(&guarded_output).contains("\"outcome_class\": \"passed\""));

    let signed_overflow_output = verify(
        "signed_division_overflow_probe",
        guarded_division,
        &["--json", "--check-i64-overflow"],
    );
    assert_eq!(
        signed_overflow_output.status.code(),
        Some(1),
        "{}",
        text(&signed_overflow_output)
    );
    assert!(
        text(&signed_overflow_output).contains("Integer arithmetic may overflow i64"),
        "{}",
        text(&signed_overflow_output)
    );
}

#[test]
fn signed_division_overflow_matrix_under_check_i64_overflow() {
    let guarded_cases = [
        (
            "guard_divisor_neq_minus_one",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y != 0 && y != -1;\n\
                ensures: true;\n\
                body: x / y;\n",
        ),
        (
            "guard_divisor_positive",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y > 0;\n\
                ensures: true;\n\
                body: x / y;\n",
        ),
        (
            "guard_dividend_gt_min",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y != 0 && x > (-9223372036854775807 - 1);\n\
                ensures: true;\n\
                body: x / y;\n",
        ),
        (
            "guard_branch_excludes_min_div_minus_one",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: if x == (-9223372036854775807 - 1) && y == -1 { 0 } else { x / y };\n",
        ),
        (
            "unsigned_u64_division_does_not_overflow",
            "atom f(x: u64, y: u64) -> u64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: x / y;\n",
        ),
        (
            "signed_rem_does_not_require_division_overflow_guard",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: x % y;\n",
        ),
        (
            "contract_clause_division_stays_unbounded",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y != 0 && (x / y) >= (-9223372036854775807 - 1);\n\
                ensures: true;\n\
                body: 0;\n",
        ),
        (
            "narrow_i32_division_fits_in_sdiv_i64",
            "atom f(x: i32, y: i32) -> i64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: x / y;\n",
        ),
        (
            "guarded_match_guard_division_passes",
            "atom f(x: i64, y: i64, z: i64) -> i64\n\
                requires: y != 0 && y != -1;\n\
                ensures: true;\n\
                body: match z { v if (x / y) > 0 => v, _ => 0 };\n",
        ),
    ];
    for (tag, source) in guarded_cases {
        let output = verify(tag, source, &["--check-i64-overflow"]);
        assert!(
            output.status.success(),
            "expected {tag} to pass:\n{}",
            text(&output)
        );
    }

    let rejected_cases = [
        (
            "computed_min_dividend_rejected",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: x <= 0 && x >= (-9223372036854775807 - 1) && y == -1;\n\
                ensures: true;\n\
                body: x / y;\n",
            "Integer arithmetic may overflow i64",
        ),
        (
            "branch_local_unguarded_division_rejected",
            "atom f(x: i64, y: i64, c: bool) -> i64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: if c { x / y } else { 0 };\n",
            "Integer arithmetic may overflow i64",
        ),
        (
            "match_guard_unguarded_division_rejected",
            "atom f(x: i64, y: i64, z: i64) -> i64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: match z { v if (x / y) > 0 => v, _ => 0 };\n",
            "Integer arithmetic may overflow i64",
        ),
        (
            "loop_condition_unguarded_division_rejected",
            "atom f(x: i64, y: i64) -> i64\n\
                requires: y != 0;\n\
                ensures: true;\n\
                body: { let i = 0; while (x / y) > 0 invariant i >= 0 { i = i + 0; }; i };\n",
            "Integer arithmetic may overflow i64",
        ),
    ];
    for (tag, source, expected_msg) in rejected_cases {
        let output = verify(tag, source, &["--check-i64-overflow"]);
        assert!(
            !output.status.success(),
            "expected {tag} to fail:\n{}",
            text(&output)
        );
        assert!(
            text(&output).contains(expected_msg),
            "expected {tag} to contain {expected_msg:?}:\n{}",
            text(&output)
        );
    }
}

#[test]
fn unbounded_increment_verifies_by_default() {
    let output = verify("default", UNBOUNDED_INC, &[]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn unbounded_increment_is_rejected_with_the_flag() {
    let output = verify("rejected", UNBOUNDED_INC, &["--check-i64-overflow"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow i64"),
        "{}",
        text(&output)
    );
}

#[test]
fn bounded_or_guarded_arithmetic_verifies_with_the_flag() {
    let source = "atom bounded_next(epoch: i64) -> i64\n\
        requires: epoch >= 0 && epoch < 1000000;\n\
        ensures: result == epoch + 1;\n\
        body: { epoch + 1 };\n\
        atom guarded_inc(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result >= x;\n\
        body: { if x < 9223372036854775807 { x + 1 } else { x } };\n\
        atom diff(a: i64, b: i64) -> i64\n\
        requires: a >= 0 && b >= 0;\n\
        ensures: result + b == a;\n\
        body: { a - b };\n";
    let output = verify("bounded", source, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn product_of_unbounded_operands_is_rejected_with_the_flag() {
    let source = "atom area(w: i64, h: i64) -> i64\n\
        requires: w >= 0 && h >= 0;\n\
        ensures: result >= 0;\n\
        body: { w * h };\n";
    let output = verify("mul", source, &["--check-i64-overflow"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow i64"),
        "{}",
        text(&output)
    );
}

#[test]
fn contract_arithmetic_stays_unbounded_with_the_flag() {
    let source = "atom ident(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result + 1 > result;\n\
        body: { x };\n";
    let output = verify("contract", source, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn loop_conditions_and_match_guards_are_checked() {
    let looping = "atom loop_cond(x: i64) -> i64\n\
        requires: x >= 0;\n\
        ensures: result >= 0;\n\
        body: { let i = x; while i + 1 < 0 invariant i >= 0 { i = i + 0; }; i };\n";
    let guarded = "atom guard(x: i64) -> i64\n\
        requires: x >= 0;\n\
        ensures: result >= 0;\n\
        body: { match x { n if n + 1 > 0 => 1, _ => 0 } };\n";
    for (tag, source) in [("loop", looping), ("guard", guarded)] {
        assert!(verify(tag, source, &[]).status.success());
        let output = verify(tag, source, &["--check-i64-overflow"]);
        assert!(!output.status.success(), "{tag}: {}", text(&output));
        assert!(
            text(&output).contains("Integer arithmetic may overflow i64"),
            "{tag}: {}",
            text(&output)
        );
    }
}

#[test]
fn a_loop_condition_bounded_by_the_invariant_verifies_with_the_flag() {
    let source = "atom loop_ok(n: i64) -> i64\n\
        requires: n >= 0 && n < 1000;\n\
        ensures: result >= 0;\n\
        body: { let i = 0; while i + 1 <= n invariant i >= 0 && i <= n { i = i + 1; }; i };\n";
    let output = verify("loop_ok", source, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn lambda_bodies_are_checked_at_the_call_site() {
    let safe = "atom lam(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result == 1;\n\
        body: { let f = |n| n + 1; f(0) };\n";
    let output = verify("lambda_safe", safe, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
    let unbounded = "atom lam_bad(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result == x + 1;\n\
        body: { let f = |n| n + 1; f(x) };\n";
    let output = verify("lambda_unbounded", unbounded, &["--check-i64-overflow"]);
    assert!(!output.status.success(), "{}", text(&output));
}

#[test]
fn a_callee_contract_stays_unbounded_at_the_call_site() {
    let source = "atom ident(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result + 1 > result && result == x;\n\
        body: { x };\n\
        atom caller(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result == x;\n\
        body: { ident(x) };\n";
    let output = verify("callee_contract", source, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn a_match_guard_is_checked_under_its_pattern() {
    let source = "atom pat(x: i64) -> i64\n\
        requires: true;\n\
        ensures: result >= 0;\n\
        body: { match x { 5 if x + 1 > 0 => 1, _ => 0 } };\n";
    let output = verify("guard_pattern", source, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn a_match_guard_is_checked_only_after_prior_arms_fail() {
    for (case, guard) in [("prior_arm_first", "n + 1"), ("prior_arm_second", "1 + n")] {
        let source = format!(
            "atom pat(x: i64) -> i64\nrequires: true;\nensures: result >= 0;\nbody: {{ match x {{ 9223372036854775807 => 0, n if {guard} > 0 => 1, _ => 0 }} }};\n"
        );
        let output = verify(case, &source, &["--check-i64-overflow"]);
        assert!(output.status.success(), "{case}: {}", text(&output));
    }
}

#[test]
fn a_match_guard_in_a_loop_is_checked_under_the_invariant() {
    let source = "atom loop_guard(n: i64) -> i64\n\
        requires: n >= 0 && n < 1000;\n\
        ensures: result >= 0;\n\
        body: { let i = 0; while i < n invariant i >= 0 && i <= n { i = match i { k if k + 1 <= n => k + 1, _ => n }; }; i };\n";
    let output = verify("loop_guard", source, &["--check-i64-overflow"]);
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn unsigned_arithmetic_is_checked_against_its_own_range() {
    let flag = &["--check-i64-overflow"];
    // Above i64::MAX but within u64, using representable integer literals.
    let big = "atom bump(x: u64) -> u64\n\
        requires: x <= 9223372036854775807 + 1;\n\
        ensures: result == x + 1;\n\
        body: { x + 1 };\n";
    let output = verify("u64_big", big, flag);
    assert!(output.status.success(), "{}", text(&output));
    let wraps = "atom bump(x: u64) -> u64\n\
        requires: true;\n\
        ensures: result == x + 1;\n\
        body: { x + 1 };\n";
    let output = verify("u64_wraps", wraps, flag);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow u64"),
        "{}",
        text(&output)
    );
    let underflow = "atom dec(x: u64) -> u64\n\
        requires: true;\n\
        ensures: result == x - 1;\n\
        body: { let y = x; y - 1 };\n";
    let output = verify("u64_underflow", underflow, flag);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow u64"),
        "{}",
        text(&output)
    );
}

#[test]
fn unsigned_values_above_i64_max_are_not_vacuous() {
    let source = "atom above_signed_max(x: u64) -> u64\n\
        requires: x > 9223372036854775807;\n\
        ensures: result <= 9223372036854775807;\n\
        body: { x };\n";
    let output = verify("u64_above_signed_max", source, &["--check-i64-overflow"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Postcondition (ensures) is not satisfied"),
        "{}",
        text(&output)
    );
}

#[test]
fn oversized_literals_cannot_silently_narrow_unsigned_preconditions() {
    let source = "atom narrowed(x: u64) -> u64\n\
        requires: x <= 10000000000000000000;\n\
        ensures: x == 0;\n\
        body: { x };\n";
    let output = verify("u64_literal_recovery", source, &[]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("numeric literal"),
        "{}",
        text(&output)
    );
}

#[test]
fn signed_arithmetic_is_checked_next_to_an_unsigned_parameter() {
    let flag = &["--check-i64-overflow"];
    let mixed = "atom tagged(x: i64, tag: u8) -> i64\n\
        requires: true;\n\
        ensures: result == x + 1;\n\
        body: { x + 1 };\n";
    let output = verify("mixed_signed", mixed, flag);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow i64"),
        "{}",
        text(&output)
    );
    let bounded = "atom tagged(x: i64, tag: u8) -> i64\n\
        requires: x >= 0 && x < 1000 && tag < 255;\n\
        ensures: result == x + tag + 1;\n\
        body: { x + (tag + 1) };\n";
    let output = verify("mixed_bounded", bounded, flag);
    assert!(output.status.success(), "{}", text(&output));
    let narrow = "atom tagged(x: i64, tag: u8) -> i64\n\
        requires: x >= 0 && x < 1000;\n\
        ensures: result == x + tag + 1;\n\
        body: { x + (tag + 1) };\n";
    let output = verify("mixed_u8", narrow, flag);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow u8"),
        "{}",
        text(&output)
    );
}

#[test]
fn mixed_width_arithmetic_checks_the_wider_range() {
    for (tag, params, requires, expr, diagnostic) in [
        (
            "max",
            "a: u8, b: i64",
            "a == 1 && b == 9223372036854775807",
            "copy + b",
            Some("i64"),
        ),
        (
            "max_swapped",
            "a: u8, b: i64",
            "a == 1 && b == 9223372036854775807",
            "b + copy",
            Some("i64"),
        ),
        (
            "max_safe",
            "a: u8, b: i64",
            "a == 1 && b == 9223372036854775806",
            "copy + b",
            None,
        ),
        (
            "max_safe_swapped",
            "a: u8, b: i64",
            "a == 1 && b == 9223372036854775806",
            "b + copy",
            None,
        ),
        (
            "min",
            "a: u8, b: i64",
            "a == 1 && b == -9223372036854775807 - 1",
            "b - copy",
            Some("i64"),
        ),
        (
            "min_safe",
            "a: u8, b: i64",
            "a == 1 && b == -9223372036854775807",
            "b - copy",
            None,
        ),
        (
            "mul",
            "a: u8, b: i64",
            "a == 2 && b == 4611686018427387904",
            "copy * b",
            Some("i64"),
        ),
        (
            "nested_max",
            "a: u8, b: i64",
            "a == 0 && b == 9223372036854775807",
            "(copy + b) + 1",
            Some("i64"),
        ),
        (
            "nested_safe",
            "a: u8, b: i64",
            "a == 255 && b == 0",
            "(copy + b) + 1",
            None,
        ),
        (
            "u16_max",
            "a: u8, b: u16",
            "a == 1 && b == 65535",
            "copy + b",
            Some("u16"),
        ),
        (
            "u16_safe",
            "a: u8, b: u16",
            "a == 255 && b == 0",
            "copy + b",
            None,
        ),
    ] {
        let source = format!(
            "atom check({params}) -> i64\nrequires: {requires};\nensures: true;\nbody: {{ let copy = a; {expr} }};\n"
        );
        let output = verify(tag, &source, &["--check-i64-overflow"]);
        assert_eq!(
            output.status.code(),
            Some(i32::from(diagnostic.is_some())),
            "{tag}: {}",
            text(&output)
        );
        if let Some(ty) = diagnostic {
            assert!(
                text(&output).contains(&format!("Integer arithmetic may overflow {ty}")),
                "{tag}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn mixed_width_checks_value_producing_subexpressions() {
    for (case, body) in [
        ("if", "let n = if b < 0 { a } else { b }; a + n"),
        ("match", "a + match b { 0 => a, _ => b }"),
        ("lambda", "let f = |n: i64| -> i64 { n }; a + f(b)"),
        ("inferred_lambda", "let f = |n: i64| n; a + f(b)"),
        ("unary", "-(a + b - 1)"),
        ("comparison", "if a + b > 0 { 1 } else { 0 }"),
    ] {
        let bound = if case == "unary" {
            "-9223372036854775807 - 1"
        } else {
            "9223372036854775807"
        };
        let source = format!(
            "atom check(a: u8, b: i64) -> i64\nrequires: a == 1 && b == {bound};\nensures: true;\nbody: {{ {body} }};\n"
        );
        let output = verify(case, &source, &["--check-i64-overflow"]);
        assert_eq!(output.status.code(), Some(1), "{case}: {}", text(&output));
        assert!(
            text(&output).contains("Integer arithmetic may overflow i64"),
            "{case}: {}",
            text(&output)
        );
    }
}

#[test]
fn mixed_width_checks_array_reads_and_large_literals() {
    for (case, params, requires, value, ty) in [
        (
            "wide_array",
            "a: u8, b: [i64]",
            "a == 1 && len(b) == 1 && b[0] == 9223372036854775807",
            "b[0]",
            "i64",
        ),
        (
            "narrow_array",
            "a: u8, b: [u16]",
            "a == 1 && len(b) == 1 && b[0] == 65535",
            "b[0]",
            "u16",
        ),
        (
            "large_literal",
            "a: u8",
            "a == 1",
            "9223372036854775807",
            "i64",
        ),
        (
            "large_constant",
            "a: u8",
            "a == 1",
            "(9223372036854775807 - 0)",
            "i64",
        ),
        ("small_literal", "a: u8", "a == 255", "1", "u8"),
    ] {
        for (order, body) in [
            ("left", format!("a + {value}")),
            ("right", format!("{value} + a")),
        ] {
            let source = format!(
                "atom check({params}) -> i64\nrequires: {requires};\nensures: true;\nbody: {{ {body} }};\n"
            );
            let tag = format!("{case}_{order}");
            let output = verify(&tag, &source, &["--check-i64-overflow"]);
            assert_eq!(output.status.code(), Some(1), "{tag}: {}", text(&output));
            assert!(
                text(&output).contains(&format!("Integer arithmetic may overflow {ty}")),
                "{tag}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn inferred_lambda_return_keeps_its_narrow_width() {
    for a in [254, 255] {
        for body in [
            "a + g(b)",
            "g(b) + a",
            "a + call(g, b)",
            "call(|n: u8| n, b) + a",
        ] {
            let source = format!(
                "atom check(a: u8, b: u8) -> u8\nrequires: a == {a} && b == 1;\nensures: true;\nbody: {{ let g = |n: u8| n; {body} }};\n"
            );
            let output = verify("inferred_lambda_width", &source, &["--check-i64-overflow"]);
            assert_eq!(
                output.status.code(),
                Some(i32::from(a == 255)),
                "{a}: {body}: {}",
                text(&output)
            );
            if a == 255 {
                assert!(text(&output).contains("Integer arithmetic may overflow u8"));
            }
        }
    }
}

#[test]
fn conditional_literals_adopt_a_fitting_branch_width() {
    for (n, literal, overflows) in [(254, 0, false), (255, 0, true), (255, 256, false)] {
        for branch in [
            format!("if c {{ n }} else {{ {literal} }}"),
            format!("if !c {{ {literal} }} else {{ n }}"),
        ] {
            for body in [format!("({branch}) + 1"), format!("1 + ({branch})")] {
                let source = format!(
                    "atom check(c: bool, n: u8) -> i64\nrequires: c && n == {n};\nensures: true;\nbody: {body};\n"
                );
                let output = verify("conditional_literal", &source, &["--check-i64-overflow"]);
                assert_eq!(
                    output.status.code(),
                    Some(i32::from(overflows)),
                    "{n}: {body}: {}",
                    text(&output)
                );
                if overflows {
                    assert!(text(&output).contains("Integer arithmetic may overflow u8"));
                }
            }
        }
    }
}

#[test]
fn conditional_with_mixed_signedness_uses_a_range_covering_both_branches() {
    for (condition, addend, overflows) in [
        ("c", 1, false),
        ("c", i32::MAX - 65535, false),
        ("c", i32::MAX - 65534, true),
        ("!c", i32::MIN + 128, false),
        ("!c", i32::MIN + 127, true),
    ] {
        for branch in ["if c { n } else { small }", "if !c { small } else { n }"] {
            for body in [
                format!("({branch}) + ({addend})"),
                format!("({addend}) + ({branch})"),
            ] {
                let source = format!(
                    "atom check(c: bool, n: u16, small: i8) -> i64\nrequires: {condition} && n == 65535 && small == -128;\nensures: true;\nbody: {body};\n"
                );
                let output = verify(
                    "conditional_mixed_ranges",
                    &source,
                    &["--check-i64-overflow"],
                );
                assert_eq!(
                    output.status.code(),
                    Some(i32::from(overflows)),
                    "{body}: {}",
                    text(&output)
                );
                if overflows {
                    assert!(text(&output).contains("Integer arithmetic may overflow i32"));
                }
            }
        }
    }
}

#[test]
fn conditional_division_does_not_hide_overflow_of_the_sum() {
    for (offset, overflows) in [(i64::MAX - 128, false), (i64::MAX - 127, true)] {
        let term = "(if c { a / b } else { 0 })";
        for body in [format!("{term} + {offset}"), format!("{offset} + {term}")] {
            let source = format!(
                "atom check(c: bool, a: i8, b: i8) -> i64\nrequires: c && a == -128 && b == -1;\nensures: true;\nbody: {body};\n"
            );
            let output = verify("conditional_division", &source, &["--check-i64-overflow"]);
            assert_eq!(
                output.status.code(),
                Some(i32::from(overflows)),
                "{body}: {}",
                text(&output)
            );
            if overflows {
                assert!(text(&output).contains("Integer arithmetic may overflow i64"));
            }
        }
    }
}

#[test]
fn conditional_and_unsigned_operand_join_without_regard_to_order() {
    for offset in [
        2147418112_u32,
        2147418113,
        u32::MAX - 65535,
        u32::MAX - 65534,
    ] {
        let term = "(if c { a } else { b })";
        for body in [format!("{term} + n"), format!("n + {term}")] {
            let sum = u64::from(offset) + 65535;
            let source = format!(
                "atom check(c: bool, a: u16, b: i8, n: u32) -> i64\nrequires: c && a == 65535 && n == {offset};\nensures: result == {sum};\nbody: {body};\n"
            );
            let output = verify(
                "conditional_unsigned_join",
                &source,
                &["--check-i64-overflow"],
            );
            assert!(
                output.status.success(),
                "{offset}: {body}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn atom_parameter_bounds_do_not_apply_to_rebound_names() {
    for (tag, body) in [
        ("shadowed", "let x = n; x + 1"),
        ("reassigned", "x = n; x + 1"),
        ("lambda_param", "let f = |x: i64| x + 1; f(n)"),
    ] {
        for n in [i64::MAX - 1, i64::MAX] {
            let source = format!(
                "atom check(x: u8, n: i64) -> i64\nrequires: x == 1 && n == {n};\nensures: true;\nbody: {{ {body} }};\n"
            );
            let output = verify(tag, &source, &["--check-i64-overflow"]);
            assert_eq!(
                output.status.code(),
                Some(i32::from(n == i64::MAX)),
                "{tag}: {n}: {}",
                text(&output)
            );
            if n == i64::MAX {
                assert!(text(&output).contains("Integer arithmetic may overflow i64"));
            }
        }
    }
}

#[test]
fn nested_lambda_return_uses_the_enclosing_lambda_parameter() {
    for b in [i64::MAX - 1, i64::MAX] {
        for body in ["1 + f(b)", "f(b) + 1"] {
            let source = format!(
                "atom check(x: u8, b: i64) -> i64\nrequires: x == 1 && b == {b};\nensures: true;\nbody: {{ let f = |x: i64| call(|z: i64| x, 0); {body} }};\n"
            );
            let output = verify("nested_lambda_width", &source, &["--check-i64-overflow"]);
            assert_eq!(
                output.status.code(),
                Some(i32::from(b == i64::MAX)),
                "{b}: {body}: {}",
                text(&output)
            );
            if b == i64::MAX {
                assert!(text(&output).contains("Integer arithmetic may overflow i64"));
            }
        }
    }
}

#[test]
fn reassigned_lambda_binding_does_not_keep_its_initializer_width() {
    for b in [i64::MAX - 1, i64::MAX] {
        for body in ["1 + f(x, b)", "f(x, b) + 1"] {
            let source = format!(
                "atom check(x: u8, b: i64) -> i64\nrequires: x == 1 && b == {b};\nensures: true;\nbody: {{ let f = |q: u8, v: i64| {{ let t = q; t = v; t }}; {body} }};\n"
            );
            let output = verify(
                "reassigned_lambda_width",
                &source,
                &["--check-i64-overflow"],
            );
            assert_eq!(
                output.status.code(),
                Some(i32::from(b == i64::MAX)),
                "{b}: {body}: {}",
                text(&output)
            );
            if b == i64::MAX {
                assert!(text(&output).contains("Integer arithmetic may overflow i64"));
            }
        }
    }
}

#[test]
fn match_returning_an_enum_payload_keeps_its_narrow_width() {
    let matched = "match b { E::Value(n) => n }";
    for a in [254, 255] {
        for body in [format!("a + ({matched})"), format!("({matched}) + a")] {
            let source = format!(
                "enum E {{ Value(u8) }}\natom check(a: u8, b: E) -> u8\nrequires: a == {a} && (match b {{ E::Value(n) => n == 1 }});\nensures: true;\nbody: {{ {body} }};\n"
            );
            let output = verify("enum_payload_width", &source, &["--check-i64-overflow"]);
            assert_eq!(
                output.status.code(),
                Some(i32::from(a == 255)),
                "{a}: {body}: {}",
                text(&output)
            );
            if a == 255 {
                assert!(text(&output).contains("Integer arithmetic may overflow u8"));
            }
        }
    }
}

#[test]
fn signed_constant_division_and_remainder_keep_narrow_operand_width() {
    for (constant, boundary) in [("255 - (-1 / 2)", 0), ("255 + (-1 % 2)", 1)] {
        for a in [boundary, boundary + 1] {
            for body in [format!("a + ({constant})"), format!("({constant}) + a")] {
                let source = format!(
                    "atom check(a: u8) -> u8\nrequires: a == {a};\nensures: true;\nbody: {{ {body} }};\n"
                );
                let output = verify("signed_constant", &source, &["--check-i64-overflow"]);
                let rejected = a > boundary;
                assert_eq!(
                    output.status.code(),
                    Some(i32::from(rejected)),
                    "{a}: {body}: {}",
                    text(&output)
                );
                if rejected {
                    assert!(text(&output).contains("Integer arithmetic may overflow u8"));
                }
            }
        }
    }
}

#[test]
fn negative_signed_operands_and_unsigned_operands_join_to_a_signed_range() {
    let flag = &["--check-i64-overflow"];
    for (case, body, b, sum) in [
        ("below_u32", "a + b", 0_u32, -1),
        ("below_u32_swapped", "b + a", 0, -1),
        ("min", "a + b", 1, 0),
        ("min_swapped", "b + a", 1, 0),
        ("above_u32", "b - a", u32::MAX, i64::from(u32::MAX) + 1),
        ("max", "b - a", u32::MAX - 1, i64::from(u32::MAX)),
    ] {
        let source = format!(
            "atom check(a: i8, b: u32) -> i64\nrequires: a == -1 && b == {b};\nensures: result == {sum};\nbody: {{ {body} }};\n"
        );
        let output = verify(case, &source, flag);
        assert!(output.status.success(), "{case}: {}", text(&output));
    }
}

#[test]
fn u64_and_negative_i32_are_rejected_before_mixed_width_arithmetic() {
    for (case, body) in [("i32_first", "a + b"), ("u64_first", "b + a")] {
        let source = format!(
            "atom check(a: i32, b: u64) -> u64\nrequires: a == -1 && b == 0;\nensures: true;\nbody: {{ {body} }};\n"
        );
        let output = verify(case, &source, &["--check-i64-overflow"]);
        assert_eq!(output.status.code(), Some(1), "{case}: {}", text(&output));
        assert!(
            text(&output)
                .contains("Cannot mix a u64 operand with a declared non-u64 integer operand"),
            "{case}: {}",
            text(&output)
        );
    }
}

#[test]
fn narrow_bindings_keep_their_type_through_lambdas_matches_and_branches() {
    let flag = &["--check-i64-overflow"];
    let cases = [
        (
            "lambda_u8",
            "atom f(x: i64) -> i64\n    requires: true;\n    ensures: true;\n    body: { let g = |n: u8| n + 1; g(255) };\n",
            "u8",
        ),
        (
            "match_u8",
            "atom f(x: u8) -> i64\n    requires: true;\n    ensures: true;\n    body: { match x { n => n + 1 } };\n",
            "u8",
        ),
        (
            "if_value_u8",
            "atom f(x: u8) -> i64\n    requires: true;\n    ensures: true;\n    body: { let y = if x > 0 { x } else { x }; y + 1 };\n",
            "u8",
        ),
        (
            "sibling_branch_i64",
            "atom f(x: i64, t: u8, c: i64) -> i64\n    requires: true;\n    ensures: true;\n    body: { let y = x; if c > 0 { let y = t; 0 } else { y + 1 } };\n",
            "i64",
        ),
    ];
    for (tag, source, ty) in cases {
        let output = verify(tag, source, flag);
        assert!(!output.status.success(), "{tag}: {}", text(&output));
        assert!(
            text(&output).contains(&format!("Integer arithmetic may overflow {ty}")),
            "{tag}: {}",
            text(&output)
        );
    }
}

#[test]
fn mixed_sign_arithmetic_returned_as_u32_is_checked_against_u32() {
    for (case, b, expected) in [
        ("fits_u32", u32::MAX - 1, true),
        ("outside_u32", u32::MAX, false),
    ] {
        for body in ["b - a", "(b - a) + 0"] {
            let source = format!(
                "atom check(a: i8, b: u32) -> u32\nrequires: a == -1 && b == {b};\nensures: true;\nbody: {{ {body} }};\n"
            );
            let output = verify(case, &source, &["--check-i64-overflow"]);
            assert_eq!(
                output.status.success(),
                expected,
                "{case}: {body}: {}",
                text(&output)
            );
            if !expected {
                assert!(
                    text(&output).contains("Return value may be outside the 'u32' domain"),
                    "{case}: {body}: {}",
                    text(&output)
                );
            }
        }
    }
}

#[test]
fn scalar_fixed_width_return_types_reject_out_of_domain_literals() {
    for (ty, value) in [("u8", 256), ("u16", 65536), ("i8", 128), ("i16", 32768)] {
        let source = format!(
            "atom check() -> {ty}\nrequires: true;\nensures: true;\nbody: {{ {value} }};\n"
        );
        let output = verify("return_domain", &source, &["--check-i64-overflow"]);
        assert!(!output.status.success(), "{ty}: {}", text(&output));
        assert!(
            text(&output).contains(&format!("Return value may be outside the '{ty}' domain")),
            "{ty}: {}",
            text(&output)
        );
    }
}

#[test]
fn fixed_width_input_domains_do_not_depend_on_the_overflow_flag() {
    for (ty, fact) in [("u8", "result >= 0"), ("i8", "result <= 127")] {
        let source = format!(
            "atom check(xs: [{ty}]) -> {ty}\nrequires: len(xs) > 0;\nensures: {fact};\nbody: {{ xs[0] }};\n"
        );
        let output = verify("array_domain_without_flag", &source, &[]);
        assert!(output.status.success(), "{ty}: {}", text(&output));
    }
}

#[test]
fn fixed_width_call_results_carry_their_domain_when_overflow_checked() {
    let direct = "atom produce() -> u32
requires: true;
ensures: true;
body: { 0 };
atom use_direct() -> u32
requires: true;
ensures: true;
body: { produce() };
";
    let output = verify(
        "direct_call_result_domain",
        direct,
        &["--check-i64-overflow"],
    );
    assert!(output.status.success(), "direct: {}", text(&output));

    let callback = "atom use_callback(f: atom_ref(u32) -> u32, n: u32) -> u32
requires: true;
ensures: true;
body: { call(f, n) };
";
    let output = verify(
        "callback_call_result_domain",
        callback,
        &["--check-i64-overflow"],
    );
    assert!(output.status.success(), "callback: {}", text(&output));
}

#[test]
fn fixed_width_call_results_keep_their_domain_in_match_guards() {
    for (case, guard, expected) in [
        ("guard_zero_first", "zero() + 0", true),
        ("guard_zero_second", "0 + zero()", true),
        ("guard_max_identity", "maximum() + 0", true),
        ("guard_max_first", "maximum() + 1", false),
        ("guard_max_second", "1 + maximum()", false),
    ] {
        let source = format!(
            "atom zero() -> u16\nrequires: true;\nensures: true;\nbody: {{ 0 }};\natom maximum() -> u16\nrequires: true;\nensures: true;\nbody: {{ 65535 }};\natom check(x: u16) -> u16\nrequires: true;\nensures: true;\nbody: {{ match x {{ n if {guard} > 0 => 1, _ => 0 }} }};\n"
        );
        let output = verify(case, &source, &["--check-i64-overflow"]);
        assert_eq!(
            output.status.success(),
            expected,
            "{case}: {}",
            text(&output)
        );
        if !expected {
            assert!(
                text(&output).contains("Integer arithmetic may overflow u16"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn enum_call_result_payloads_keep_their_domain_in_match_guards() {
    for (case, guard, expected) in [
        ("enum_guard_identity", "v + 0", true),
        ("enum_guard_overflow", "v + 1", false),
        ("enum_guard_overflow_swapped", "1 + v", false),
    ] {
        let source = format!(
            "enum E {{ Value(u32) }}\natom produce() -> E\nrequires: true;\nensures: true;\nbody: {{ E::Value(0) }};\natom check(x: u32) -> u32\nrequires: true;\nensures: true;\nbody: {{ match x {{ n if (match produce() {{ E::Value(v) => {guard} }}) == 0 => 1, _ => 0 }} }};\n"
        );
        let output = verify(case, &source, &["--check-i64-overflow"]);
        assert_eq!(
            output.status.success(),
            expected,
            "{case}: {}",
            text(&output)
        );
        if !expected {
            assert!(
                text(&output).contains("Integer arithmetic may overflow u32"),
                "{case}: {}",
                text(&output)
            );
        }
    }
}

#[test]
fn fixed_width_array_element_domains_do_not_vacuously_hide_stores() {
    let source = "atom check(xs: [u16]) -> u16
requires: len(xs) > 0;
ensures: true;
body: { xs[0] = 65536; xs[0] + 0 };
";
    let output = verify("array_store_not_vacuous", source, &["--check-i64-overflow"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("Integer arithmetic may overflow u16"),
        "{}",
        text(&output)
    );
}

#[test]
fn fixed_width_array_elements_carry_their_declared_domain() {
    for ty in ["u8", "u16", "i8", "i16"] {
        let source = format!(
            "atom check(xs: [{ty}]) -> {ty}\nrequires: len(xs) > 0;\nensures: true;\nbody: {{ xs[0] + 0 }};\n"
        );
        let output = verify("array_element_identity", &source, &["--check-i64-overflow"]);
        assert!(output.status.success(), "{ty} identity: {}", text(&output));

        let source = format!(
            "atom check(xs: [{ty}]) -> {ty}\nrequires: len(xs) > 0;\nensures: true;\nbody: {{ xs[0] + 1 }};\n"
        );
        let output = verify("array_element_overflow", &source, &["--check-i64-overflow"]);
        assert!(!output.status.success(), "{ty} overflow: {}", text(&output));
        assert!(
            text(&output).contains(&format!("Integer arithmetic may overflow {ty}")),
            "{ty} overflow: {}",
            text(&output)
        );
    }
}
