use serde_json::Value;
use std::collections::HashMap;
use std::process::Output;

use mumei_core::parser::{parse_body_expr, Atom, Param, Span, TrustLevel};
use mumei_core::verification::{
    detect_uninterpreted_symbols, detect_unused_hypotheses,
    validate_counterexample as validate_counterexample_with_body, CexValue, ModuleEnv,
};

fn base_atom(name: &str) -> Atom {
    Atom {
        name: name.to_string(),
        type_params: Vec::new(),
        where_bounds: Vec::new(),
        params: Vec::new(),
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: Vec::new(),
        ensures: "result >= 0".to_string(),
        body_expr: "0".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: Vec::new(),
        resources: Vec::new(),
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: Vec::new(),
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    }
}

fn param(name: &str, type_name: &str) -> Param {
    Param {
        name: name.to_string(),
        type_name: Some(type_name.to_string()),
        type_ref: None,
        is_ref: false,
        is_ref_mut: false,
        consume: false,
        fn_contract_requires: None,
        fn_contract_ensures: None,
        fn_contract_resources: None,
        fn_contract_termination: None,
    }
}

fn validate_counterexample(
    atom: &Atom,
    model: &HashMap<String, CexValue>,
    module_env: &ModuleEnv,
) -> mumei_core::verification::CounterexampleValidationResult {
    let body_stmt = parse_body_expr(&atom.body_expr);
    validate_counterexample_with_body(atom, &body_stmt, model, module_env)
}

fn verify_json(source: &str, bitvec_i64: bool) -> (Output, Value) {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let fixture = root.path().join("replay_guard.mm");
    std::fs::write(&fixture, source).unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("verify")
        .arg("--json")
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_PROOF_BUNDLE");
    if bitvec_i64 {
        command.arg("--bitvec-i64");
    }
    let output = command.arg(&fixture).output().unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "parse verify JSON: {error}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output, report)
}

fn assert_dynamic_guard_counterexample_is_rejected(source: &str) {
    for bitvec_i64 in [false, true] {
        let (output, report) = verify_json(source, bitvec_i64);
        assert!(
            !output.status.success(),
            "bitvec_i64={bitvec_i64}: expected rejection:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            report["failure_type"],
            "postcondition_violated",
            "bitvec_i64={bitvec_i64}: expected a validated postcondition violation, got {}\n{}",
            report,
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn test_string_counterexample_replay() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("false_empty");
    atom.params = vec![param("s", "Str")];
    atom.ensures = "result == true".to_string();
    atom.body_expr = "is_empty(s)".to_string();
    let model = HashMap::from([
        ("s".to_string(), CexValue::Str("A".to_string())),
        ("result".to_string(), CexValue::Bool(false)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);
    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_string_counterexample_result_mismatch() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("false_empty_mismatch");
    atom.params = vec![param("s", "Str")];
    atom.ensures = "result == true".to_string();
    atom.body_expr = "is_empty(s)".to_string();
    let model = HashMap::from([
        ("s".to_string(), CexValue::Str("A".to_string())),
        ("result".to_string(), CexValue::Bool(true)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);
    assert!(!validation.is_valid);
    assert_eq!(validation.validation_status, "spurious_candidate");
}

#[test]
fn test_string_builtin_substr_and_index_of_replay() {
    let module_env = ModuleEnv::new();

    let mut substr = base_atom("substr_replay");
    substr.params = vec![param("s", "Str")];
    substr.ensures = "result == \"x\"".to_string();
    substr.body_expr = "substr(s, 1, 2)".to_string();
    let substr_model = HashMap::from([
        ("s".to_string(), CexValue::Str("abc".to_string())),
        ("result".to_string(), CexValue::Str("bc".to_string())),
    ]);
    let substr_validation = validate_counterexample(&substr, &substr_model, &module_env);
    assert!(substr_validation.is_valid);

    let mut index_of = base_atom("index_of_replay");
    index_of.ensures = "result == 0".to_string();
    index_of.body_expr = "index_of(\"abc\", \"z\")".to_string();
    let index_model = HashMap::from([("result".to_string(), CexValue::Int(-1))]);
    let index_validation = validate_counterexample(&index_of, &index_model, &module_env);
    assert!(index_validation.is_valid);
}

#[test]
fn test_string_builtin_substr_let_binding_replay() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("substr_let_replay");
    atom.params = vec![param("s", "Str")];
    atom.return_type = Some("Str".to_string());
    atom.ensures = "result == \"B\"".to_string();
    atom.body_expr = "{ let t = substr(s, 0, 1); t }".to_string();
    let model = HashMap::from([
        ("s".to_string(), CexValue::Str("ABC".to_string())),
        ("result".to_string(), CexValue::Str("A".to_string())),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);
    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_string_builtin_precedence_over_user_atom() {
    let mut module_env = ModuleEnv::new();
    let mut user_starts_with = base_atom("starts_with");
    user_starts_with.params = vec![param("s", "Str"), param("prefix", "Str")];
    user_starts_with.return_type = Some("bool".to_string());
    user_starts_with.ensures = "result == false".to_string();
    user_starts_with.body_expr = "false".to_string();
    module_env.register_atom(&user_starts_with);

    let mut atom = base_atom("builtin_precedence");
    atom.params = vec![param("s", "Str"), param("prefix", "Str")];
    atom.ensures = "result == false".to_string();
    atom.body_expr = "starts_with(s, prefix)".to_string();
    let model = HashMap::from([
        ("s".to_string(), CexValue::Str("ABC".to_string())),
        ("prefix".to_string(), CexValue::Str("A".to_string())),
        ("result".to_string(), CexValue::Bool(true)),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);
    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_validated_counterexample() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("validated_counterexample");
    atom.params = vec![param("x", "i64")];
    atom.requires = "x >= 0".to_string();
    atom.ensures = "result > 10".to_string();
    atom.body_expr = "x + 1".to_string();

    let model = HashMap::from([("x".to_string(), CexValue::Int(0))]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
    assert_eq!(validation.failed_constraints, vec!["ensures: result > 10"]);
    assert!(validation.symbol_provenance.is_empty());
}

#[test]
fn test_spurious_candidate_uninterpreted_symbol() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("spurious_candidate");
    atom.params = vec![param("x", "i64")];
    atom.ensures = "mystery(x) > 0".to_string();

    let model = HashMap::from([("x".to_string(), CexValue::Int(0))]);
    let validation = validate_counterexample(&atom, &model, &module_env);
    let body_stmt = parse_body_expr(&atom.body_expr);
    let symbols = detect_uninterpreted_symbols(&atom, &body_stmt, &model, &module_env);

    assert!(!validation.is_valid);
    assert_eq!(validation.validation_status, "spurious_candidate");
    assert!(symbols.iter().any(|symbol| {
        symbol.symbol_name == "mystery" && symbol.source == "uninterpreted_function"
    }));
}

#[test]
fn test_bool_result_counterexample_replays_result_equality() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("bool_result");
    atom.params = vec![param("x", "i64")];
    atom.requires = "x >= 0".to_string();
    atom.ensures = "result == false".to_string();
    atom.body_expr = "x > 0".to_string();

    let model = HashMap::from([
        ("x".to_string(), CexValue::Int(1)),
        ("result".to_string(), CexValue::Int(1)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
    assert_eq!(
        validation.failed_constraints,
        vec!["ensures: result == false"]
    );
}

#[test]
fn test_spurious_candidate_when_model_result_disagrees_with_body() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("result_mismatch");
    atom.params = vec![param("x", "i64")];
    atom.requires = "x >= 0".to_string();
    atom.ensures = "result >= 0".to_string();
    atom.body_expr = "x + 1".to_string();

    let model = HashMap::from([
        ("x".to_string(), CexValue::Int(0)),
        ("result".to_string(), CexValue::Int(-1)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(!validation.is_valid);
    assert_eq!(validation.validation_status, "spurious_candidate");
    assert!(validation
        .failed_constraints
        .iter()
        .any(|constraint| constraint.contains("does not match Mumei body result")));
}

#[test]
fn test_spurious_candidate_when_body_uses_uninterpreted_symbol() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("body_uninterpreted");
    atom.params = vec![param("x", "i64")];
    atom.body_expr = "mystery(x)".to_string();

    let model = HashMap::from([
        ("x".to_string(), CexValue::Int(0)),
        ("result".to_string(), CexValue::Int(-1)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(!validation.is_valid);
    assert_eq!(validation.validation_status, "spurious_candidate");
    assert!(validation.symbol_provenance.iter().any(|symbol| {
        symbol.symbol_name == "mystery" && symbol.source == "uninterpreted_function"
    }));
}

#[test]
fn test_f64_counterexample_validated_under_mumei_semantics() {
    // atom with an f64 parameter whose ensures is genuinely violated by the
    // model: x = 2.0, body = x, ensures result < 1.0 is false under f64
    // semantics -> the counterexample is a real violation ("validated").
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("f64_validated");
    atom.params = vec![param("x", "f64")];
    atom.requires = "true".to_string();
    atom.ensures = "result < 1.0".to_string();
    atom.body_expr = "x".to_string();

    let model = HashMap::from([
        ("x".to_string(), CexValue::Float(2.0)),
        ("result".to_string(), CexValue::Float(2.0)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_f64_counterexample_spurious_when_body_result_disagrees() {
    // The model claims result = 5.0 but the body computes x + 1.0 = 3.0, so the
    // model is internally inconsistent with Mumei f64 semantics -> spurious.
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("f64_mismatch");
    atom.params = vec![param("x", "f64")];
    atom.requires = "true".to_string();
    atom.ensures = "result >= 0.0".to_string();
    atom.body_expr = "x + 1.0".to_string();

    let model = HashMap::from([
        ("x".to_string(), CexValue::Float(2.0)),
        ("result".to_string(), CexValue::Float(5.0)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(!validation.is_valid);
    assert_eq!(validation.validation_status, "spurious_candidate");
    assert!(validation
        .failed_constraints
        .iter()
        .any(|constraint| constraint.contains("does not match Mumei body result")));
}

#[test]
fn test_f64_counterexample_tolerates_real_rational_result() {
    // Under the default `Real` encoding, Z3 returns exact rationals. The body is
    // recomputed in `f64`; small rounding differences must not be misclassified
    // as a body-result mismatch. Here 0.1 + 0.2 recomputes to 0.30000000000000004
    // while the model reports 0.3 -- these are "close" and should validate.
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("f64_real_tolerant");
    atom.params = vec![param("x", "f64")];
    atom.requires = "true".to_string();
    atom.ensures = "result < 0.0".to_string();
    atom.body_expr = "x + 0.2".to_string();

    let model = HashMap::from([
        ("x".to_string(), CexValue::Float(0.1)),
        ("result".to_string(), CexValue::Float(0.3)),
    ]);
    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_unused_hypothesis_detection() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("bounded");
    atom.requires = "x > 0".to_string();
    atom.invariant = Some("x < 10".to_string());
    atom.effect_pre
        .insert("Account".to_string(), "Open".to_string());

    let report = detect_unused_hypotheses(&atom, &["requires:bounded".to_string()], &module_env);

    assert!(report.unused_requires.is_empty());
    assert_eq!(report.unused_invariants, vec!["x < 10"]);
    assert_eq!(report.unused_effect_constraints, vec!["Account=Open"]);
}

#[test]
fn test_minimal_constraint_set() {
    let module_env = ModuleEnv::new();
    let atom = base_atom("minimal_core");
    let core = vec![
        "requires:minimal_core".to_string(),
        "ensures:minimal_core".to_string(),
    ];

    let report = detect_unused_hypotheses(&atom, &core, &module_env);

    assert_eq!(report.minimal_constraint_set, core);
}

#[test]
fn test_match_pattern_variable_is_bound_during_guard_replay() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("match_guard_pattern_binding");
    atom.params = vec![param("x", "i64")];
    atom.ensures = "result == 0".to_string();
    atom.body_expr = "match x { a if a >= 0 => 1, _ => 0 }".to_string();
    let model = HashMap::from([
        ("x".to_string(), CexValue::Int(0)),
        ("result".to_string(), CexValue::Int(1)),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid, "{:?}", validation.failed_constraints);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_false_guard_restores_shadowed_match_binding() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("false_guard_restores_match_binding");
    atom.params = vec![param("target", "i64")];
    atom.ensures = "result == 0".to_string();
    atom.body_expr =
        "{ let x = 10; let y = match target { x if x < 0 => 0, _ => 1 }; x }".to_string();
    let model = HashMap::from([
        ("target".to_string(), CexValue::Int(3)),
        ("result".to_string(), CexValue::Int(10)),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid, "{:?}", validation.failed_constraints);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_successful_guard_restores_shadowed_match_binding() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("successful_guard_restores_match_binding");
    atom.params = vec![param("target", "i64")];
    atom.ensures = "result == 0".to_string();
    atom.body_expr =
        "{ let x = 10; let y = match target { x if x >= 0 => x, _ => 1 }; x }".to_string();
    let model = HashMap::from([
        ("target".to_string(), CexValue::Int(3)),
        ("result".to_string(), CexValue::Int(10)),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid, "{:?}", validation.failed_constraints);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_integer_literal_match_patterns_replay_in_first_match_order() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("integer_literal_match_replay");
    atom.params = vec![param("x", "i64")];
    atom.ensures = "result == 0".to_string();
    atom.body_expr = "match x { 1 => 1, 2 => 2, _ => 3 }".to_string();
    let model = HashMap::from([
        ("x".to_string(), CexValue::Int(2)),
        ("result".to_string(), CexValue::Int(2)),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(validation.is_valid, "{:?}", validation.failed_constraints);
    assert_eq!(validation.validation_status, "validated");
}

#[test]
fn test_variant_match_patterns_remain_fail_closed_in_replay() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("variant_match_replay_fail_closed");
    atom.params = vec![param("x", "i64")];
    atom.body_expr = "match x { E::A(v) => v, _ => 0 }".to_string();
    let model = HashMap::from([
        ("x".to_string(), CexValue::Int(0)),
        ("result".to_string(), CexValue::Int(0)),
    ]);

    let validation = validate_counterexample(&atom, &model, &module_env);

    assert!(!validation.is_valid);
    assert!(
        validation
            .failed_constraints
            .iter()
            .any(|constraint| constraint.contains("body not replayable")),
        "{:?}",
        validation.failed_constraints
    );
}

#[test]
fn test_short_circuit_replay_skips_non_evaluable_rhs() {
    let module_env = ModuleEnv::new();
    for (body, result, violated_ensures) in [
        ("false && mystery(x)", false, "result == true"),
        ("true || mystery(x)", true, "result == false"),
        ("false => mystery(x)", true, "result == false"),
    ] {
        let mut atom = base_atom("short_circuit_replay");
        atom.params = vec![param("x", "i64")];
        atom.ensures = violated_ensures.to_string();
        atom.body_expr = body.to_string();
        let model = HashMap::from([
            ("x".to_string(), CexValue::Int(0)),
            ("result".to_string(), CexValue::Bool(result)),
        ]);

        let validation = validate_counterexample(&atom, &model, &module_env);

        assert!(
            validation.is_valid,
            "{body}: {:?}",
            validation.failed_constraints
        );
        assert_eq!(validation.validation_status, "validated");
    }
}

#[test]
fn test_short_circuit_replay_still_evaluates_rhs_when_not_decisive() {
    let module_env = ModuleEnv::new();
    for body in [
        "true && mystery(x)",
        "false || mystery(x)",
        "true => mystery(x)",
    ] {
        let mut atom = base_atom("non_decisive_short_circuit_replay");
        atom.params = vec![param("x", "i64")];
        atom.body_expr = body.to_string();
        let model = HashMap::from([
            ("x".to_string(), CexValue::Int(0)),
            ("result".to_string(), CexValue::Bool(true)),
        ]);

        let validation = validate_counterexample(&atom, &model, &module_env);

        assert!(!validation.is_valid, "{body}: unexpectedly replayed");
        assert!(
            validation
                .failed_constraints
                .iter()
                .any(|constraint| constraint.contains("body not replayable")),
            "{body}: {:?}",
            validation.failed_constraints
        );
    }
}

#[test]
fn test_atomref_guard_counterexample_replay_uses_pattern_binding_and_short_circuit() {
    let source = "atom positive(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= 0;
    body: x;

atom caller(x: i64) -> i64
    requires: true;
    ensures: result == 0;
    body: match x {
        a if a >= 0 && call(atom_ref(positive), a) >= 0 => 0,
        _ => x
    };
";
    assert_dynamic_guard_counterexample_is_rejected(source);
}

#[test]
fn test_callback_guard_counterexample_replay_uses_pattern_binding_and_short_circuit() {
    let source = "atom apply(f: atom_ref(i64) -> i64, x: i64) -> i64
    requires: true;
    ensures: result == 0;
    contract(f): requires: arg0 >= 0, ensures: result >= 0;
    body: match x {
        a if a >= 0 && call(f, a) >= 0 => 0,
        _ => x
    };
";
    assert_dynamic_guard_counterexample_is_rejected(source);
}

#[test]
fn test_cli_exposes_spurious_detection_flag() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let output = std::process::Command::new(bin)
        .arg("verify")
        .arg("--help")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to run mumei verify --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--enable-spurious-detection"));
    assert!(stdout.contains("--disable-spurious-detection"));
}

#[test]
fn test_cli_exposes_orchestration_flags() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let output = std::process::Command::new(bin)
        .arg("verify")
        .arg("--help")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to run mumei verify --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--task-id"));
    assert!(stdout.contains("--solver-timeout"));
    assert!(stdout.contains("--cache-scope"));
}

#[test]
fn test_cli_spurious_detection_flags_conflict() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let output = std::process::Command::new(bin)
        .arg("verify")
        .arg("--enable-spurious-detection")
        .arg("--disable-spurious-detection")
        .arg("tests/test_contracts.mm")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to run mumei verify with conflicting flags");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot be used with") || stderr.contains("conflict"));
}
