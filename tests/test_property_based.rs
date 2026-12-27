use std::collections::HashMap;
use std::process::Command;

use mumei_core::parser::{Atom, Param, RefinedType, Span, TrustLevel};
use mumei_core::verification::{
    check_generated_assignment, generator_from_refinement, run_property_based_test,
    shrink_counterexample, synthesize_input_generators, GeneratedValue, ModuleEnv,
    PropertyBasedTestConfig,
};

fn base_atom(name: &str) -> Atom {
    Atom {
        name: name.to_string(),
        type_params: Vec::new(),
        where_bounds: Vec::new(),
        params: Vec::new(),
        trace_id: None,
        spec_metadata: HashMap::new(),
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
        return_type: Some("i64".to_string()),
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

fn refined(name: &str, base_type: &str, operand: &str, predicate: &str) -> RefinedType {
    RefinedType {
        name: name.to_string(),
        _base_type: base_type.to_string(),
        operand: operand.to_string(),
        predicate_raw: predicate.to_string(),
        unit: None,
        span: Span::default(),
    }
}

#[test]
fn synthesizes_nat_generator_from_refinement_type() {
    let mut module_env = ModuleEnv::new();
    module_env.register_type(&refined("Nat", "i64", "v", "v >= 0"));
    let generator = generator_from_refinement("Nat", &module_env);

    let values = generator.boundary_values();
    assert!(values.contains(&GeneratedValue::Int(0)));
    assert!(values
        .iter()
        .all(|v| matches!(v, GeneratedValue::Int(i) if *i >= 0)));
}

#[test]
fn synthesizes_bounded_generator_from_refinement_type() {
    let mut module_env = ModuleEnv::new();
    module_env.register_type(&refined("Small", "i64", "v", "v >= -3 && v <= 7"));
    let generator = generator_from_refinement("Small", &module_env);

    let values = generator.boundary_values();
    assert!(values.contains(&GeneratedValue::Int(-3)));
    assert!(values.contains(&GeneratedValue::Int(7)));
    assert!(values
        .iter()
        .all(|v| matches!(v, GeneratedValue::Int(i) if (-3..=7).contains(i))));
}

#[test]
fn synthesizes_array_generator_from_parameter_type() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("array_input");
    atom.params = vec![param("xs", "[i64]")];

    let generators = synthesize_input_generators(&atom, &module_env);
    let assignments = generators.boundary_assignments();

    assert!(assignments.iter().any(|assignment| matches!(
        assignment.get("xs"),
        Some(GeneratedValue::Array(values)) if values.is_empty()
    )));
    assert!(assignments.iter().any(|assignment| matches!(
        assignment.get("xs"),
        Some(GeneratedValue::Array(values)) if !values.is_empty()
    )));
}

#[test]
fn property_based_validation_detects_and_shrinks_counterexample() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("bad_abs");
    atom.params = vec![param("x", "i64")];
    atom.requires = "true".to_string();
    atom.ensures = "result >= 0".to_string();
    atom.body_expr = "x".to_string();

    let config = PropertyBasedTestConfig {
        test_count: 32,
        max_shrink_steps: 64,
        seed: 123,
        include_boundary_values: false,
    };
    let result = run_property_based_test(&atom, &module_env, &config);

    assert_eq!(result.status, "failed");
    assert!(result.shrink_steps > 0);
    let counterexample = result
        .shrunk_counterexample
        .expect("expected shrunk counterexample");
    assert!(matches!(
        counterexample.get("x"),
        Some(GeneratedValue::Int(value)) if *value < 0 && value.abs() <= 2
    ));
}

#[test]
fn shrinking_reduces_counterexample_size_by_at_least_ninety_percent() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("bad_abs");
    atom.params = vec![param("x", "i64")];
    atom.ensures = "result >= 0".to_string();
    atom.body_expr = "x".to_string();
    let generators = synthesize_input_generators(&atom, &module_env);
    let config = PropertyBasedTestConfig::default();
    let mut initial = HashMap::new();
    initial.insert("x".to_string(), GeneratedValue::Int(-100));

    assert!(check_generated_assignment(&atom, &module_env, &initial).is_some());
    let (shrunk, _steps) = shrink_counterexample(&atom, &module_env, &generators, initial, &config);
    let GeneratedValue::Int(value) = shrunk.get("x").expect("missing x") else {
        panic!("expected integer counterexample");
    };

    assert!(
        value.abs() <= 10,
        "expected at least 90% shrink from 100, got {value}"
    );
}

/// A bitwise atom is evaluated in the `BV(64)` encoding, so generated inputs
/// and body results are seeded and decoded as bit-vectors instead of silently
/// counting as passing cases.
#[test]
fn property_based_validation_decodes_bitvector_bodies() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("masked");
    atom.params = vec![param("x", "i64")];
    atom.ensures = "result == x".to_string();
    atom.body_expr = "x & 1".to_string();

    let config = PropertyBasedTestConfig {
        test_count: 32,
        max_shrink_steps: 64,
        seed: 7,
        include_boundary_values: true,
    };
    let result = run_property_based_test(&atom, &module_env, &config);

    assert_eq!(
        result.status, "failed",
        "diagnostics: {:?}",
        result.diagnostics
    );
}

/// Negative generated values survive the round trip through the two's
/// complement encoding.
#[test]
fn property_based_validation_keeps_negative_values_signed_in_bitvector_mode() {
    let module_env = ModuleEnv::new();
    let mut atom = base_atom("identity_mask");
    atom.params = vec![param("x", "i64")];
    atom.ensures = "result == x & (0 - 1)".to_string();
    atom.body_expr = "x".to_string();
    let mut assignment = HashMap::new();
    assignment.insert("x".to_string(), GeneratedValue::Int(-1));

    assert!(check_generated_assignment(&atom, &module_env, &assignment).is_none());
}

#[test]
fn out_of_domain_bool_input_is_skipped_not_a_counterexample() {
    // `x: Flag` with `v == true` must skip `x = false` — evaluating the
    // body against an out-of-domain input would report a phantom
    // counterexample on a correct atom.
    let mut module_env = ModuleEnv::new();
    module_env.register_type(&refined("Flag", "bool", "v", "v == true"));
    let mut atom = base_atom("flagged");
    atom.params = vec![param("x", "Flag")];
    atom.ensures = "result == true".to_string();
    atom.return_type = Some("bool".to_string());
    atom.body_expr = "x".to_string();
    let mut assignment = HashMap::new();
    assignment.insert("x".to_string(), GeneratedValue::Bool(false));

    assert!(check_generated_assignment(&atom, &module_env, &assignment).is_none());
}

#[test]
fn out_of_domain_int_input_is_skipped_not_a_counterexample() {
    // A non-range predicate like `v % 2 == 0` cannot narrow the generator
    // bounds, so the precondition check itself must filter `x = 3`.
    let mut module_env = ModuleEnv::new();
    module_env.register_type(&refined("Even", "i64", "v", "v % 2 == 0"));
    let mut atom = base_atom("even_id");
    atom.params = vec![param("x", "Even")];
    // `result % 2 == 0` fails on the unfiltered input, so `None` only
    // comes back when the precondition check actually skipped it.
    atom.ensures = "result % 2 == 0".to_string();
    atom.body_expr = "x".to_string();
    let mut assignment = HashMap::new();
    assignment.insert("x".to_string(), GeneratedValue::Int(3));

    assert!(check_generated_assignment(&atom, &module_env, &assignment).is_none());
}

#[test]
fn cli_exposes_property_based_validation_flags() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let output = Command::new(bin)
        .arg("verify")
        .arg("--help")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to run mumei verify --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--property-based-test"));
    assert!(stdout.contains("--property-based-test-count"));
    assert!(stdout.contains("--property-based-test-seed"));
    assert!(stdout.contains("--property-based-test-max-shrink-steps"));
}
