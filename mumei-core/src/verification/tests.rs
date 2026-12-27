use super::executor::{compute_solver_config_fingerprint, verify, VerificationMetrics};
use super::fragment::*;
use super::module_env::*;
use super::nlae_reporter::*;
use super::profiler::{self, ConstraintProfile, IncrementalProfiler};
use super::support::*;
use super::translator::*;
use super::types::*;
use crate::hir::lower_atom_to_hir_with_env;
use crate::parser::{
    parse_module, Atom, Effect, EffectDef, EffectTransition, EnumDef, EnumVariant, Expr, ImplDef,
    Item, Op, Param, Quantifier, QuantifierType, Span, TraitDef, TraitMethod, TrustLevel,
};
use crate::resolver::compute_contract_hash;
use crate::verification::{generate_contract_manifest, verify_contract_integrity};
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use z3::ast::{Array, Ast, Bool, Int, String as Z3String, BV};
use z3::{Config, Context, SatResult, Solver};

fn test_atom(
    name: &str,
    params: Vec<Param>,
    requires: &str,
    ensures: &str,
    body_expr: &str,
    return_type: Option<&str>,
) -> Atom {
    Atom {
        name: name.to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params,
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: requires.to_string(),
        forall_constraints: vec![],
        ensures: ensures.to_string(),
        body_expr: body_expr.to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: return_type.map(str::to_string),
        decreases: None,
        span: Span::default(),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    }
}

fn test_param(name: &str, type_name: Option<&str>) -> Param {
    Param {
        name: name.to_string(),
        type_name: type_name.map(str::to_string),
        type_ref: type_name.map(crate::parser::parse_type_ref),
        is_ref: false,
        is_ref_mut: false,
        consume: false,
        fn_contract_requires: None,
        fn_contract_ensures: None,
        fn_contract_resources: None,
        fn_contract_termination: None,
    }
}

fn test_subsumption_vc<'a>(ctx: &'a Context, module_env: &'a ModuleEnv) -> VCtx<'a> {
    VCtx {
        ctx,
        module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    }
}

#[test]
fn bounded_fold_definitions_are_distinct_across_vcs_sharing_a_context() {
    let ctx = Context::new(&Config::new());
    let module_env = ModuleEnv::new();
    let first_vc = test_subsumption_vc(&ctx, &module_env);
    let first_sum = expr_to_z3(
        &first_vc,
        &crate::parser::parse_expression("sum(k, 0, 1, 1)"),
        &mut HashMap::new(),
        None,
    )
    .unwrap()
    .as_int()
    .expect("sum lowers to Int");
    let solver = Solver::new(&ctx);
    solver.assert(&first_sum._eq(&Int::from_i64(&ctx, 1)).not());

    let second_vc = test_subsumption_vc(&ctx, &module_env);
    let _second_sum = expr_to_z3(
        &second_vc,
        &crate::parser::parse_expression("sum(k, 0, 1, 0)"),
        &mut HashMap::new(),
        None,
    )
    .unwrap();

    assert_eq!(solver.check(), SatResult::Unsat);
}

#[test]
fn refined_operand_width_precedes_instantiated_parameter_type() {
    let ctx = Context::new(&z3::Config::new());
    let mut module_env = ModuleEnv::new();
    let refined = parse_module("type Small = u64 where v <= 10;")
        .into_iter()
        .find_map(|item| match item {
            Item::TypeDef(refined) => Some(refined),
            _ => None,
        })
        .expect("refined type");
    module_env.register_type(&refined);
    let callee = test_atom(
        "callee",
        vec![test_param("v", Some("i64"))],
        "true",
        "true",
        "v",
        Some("i64"),
    );
    module_env.register_atom(&callee);
    let decl = module_env
        .get_type("Small")
        .expect("registered refined type");
    let mut vc = test_subsumption_vc(&ctx, &module_env);
    vc.current_atom = module_env.get_atom("callee");
    vc.contracts_in_instantiation
        .borrow_mut()
        .push("callee".to_string());
    let mut env = HashMap::new();
    env.insert("v".to_string(), BV::from_u64(&ctx, u64::MAX, 64).into());
    let predicate = refined_predicate_to_z3(
        &vc,
        decl,
        &crate::parser::parse_expression(&decl.predicate_raw),
        &mut env,
        None,
    )
    .expect("lower refined predicate");

    assert_eq!(
        predicate
            .as_bool()
            .expect("boolean predicate")
            .simplify()
            .as_bool(),
        Some(false)
    );
    assert!(vc.refined_operand_types.borrow().is_empty());
    assert!(vc.local_int_types.borrow().is_empty());
}

#[test]
fn refined_u64_operand_rebinding_returns_type_error_with_help() {
    let ctx = Context::new(&z3::Config::new());
    let mut module_env = ModuleEnv::new();
    let refined = parse_module("type Small = u64 where v <= 10 && forall(v, 0, 1, v < 0);")
        .into_iter()
        .find_map(|item| match item {
            Item::TypeDef(refined) => Some(refined),
            _ => None,
        })
        .expect("refined type");
    module_env.register_type(&refined);
    let decl = module_env
        .get_type("Small")
        .expect("registered refined type");
    let expected_span = decl.span.clone();
    let predicate = crate::parser::parse_expression(&decl.predicate_raw);
    let vc = test_subsumption_vc(&ctx, &module_env);
    let result = refined_predicate_to_z3(&vc, decl, &predicate, &mut HashMap::new(), None);
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("a refined u64 predicate must reject operand rebinding"),
    };

    match error {
        MumeiError::TypeError {
            msg,
            help,
            original_span,
            ..
        } => {
            assert_eq!(
                msg,
                "Refinement predicate for 'Small' rebinds its operand 'v'"
            );
            assert_eq!(help.as_deref(), Some("Rename the inner binding"));
            assert_eq!(original_span, expected_span);
        }
        error => panic!("expected a type error, got {error:?}"),
    }
}

#[test]
fn test_rec_fn_reregistration_returns_cached_decl() {
    let ctx = Context::new(&z3::Config::new());
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let int_sort = z3::Sort::int(&ctx);
    let decl = vc.rec_fn_named("rec_fn#f", std::slice::from_ref(&int_sort), &int_sort);
    let again = vc.rec_fn_named("rec_fn#f", std::slice::from_ref(&int_sort), &int_sort);
    assert!(std::rc::Rc::ptr_eq(&decl, &again));
}

#[test]
#[should_panic(expected = "re-registered with a different signature")]
fn test_rec_fn_reregistration_with_different_signature_panics() {
    let ctx = Context::new(&z3::Config::new());
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let int_sort = z3::Sort::int(&ctx);
    let _ = vc.rec_fn_named("rec_fn#f", std::slice::from_ref(&int_sort), &int_sort);
    // A raw-domain re-registration after the expanded-domain
    // declaration is exactly the call-site-vs-unfold mismatch the
    // signature check guards against.
    let _ = vc.rec_fn_named("rec_fn#f", &[int_sort.clone(), int_sort.clone()], &int_sort);
}

#[test]
fn test_contract_hash_computation_is_deterministic() {
    let mut atom = test_atom(
        "bounded_add",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && b >= 0",
        "result == a + b",
        "a + b",
        Some("i64"),
    );
    atom.effects.push(Effect::simple("Pure"));

    let hash1 = compute_contract_hash(&atom);
    let hash2 = compute_contract_hash(&atom);

    assert_eq!(hash1, hash2);
    assert_eq!(hash1.len(), 64);
}

#[test]
fn test_contract_hash_ignores_body_changes() {
    let atom = test_atom(
        "bounded_add",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && b >= 0",
        "result == a + b",
        "a + b",
        Some("i64"),
    );
    let mut changed_body = atom.clone();
    changed_body.body_expr = "b + a".to_string();

    assert_eq!(
        compute_contract_hash(&atom),
        compute_contract_hash(&changed_body)
    );
}

#[test]
fn test_contract_hash_detects_quantifier_changes() {
    let mut atom = test_atom(
        "array_non_negative",
        vec![test_param("n", Some("i64"))],
        "n >= 0 && true",
        "result == n",
        "n",
        Some("i64"),
    );
    atom.forall_constraints.push(Quantifier {
        q_type: QuantifierType::ForAll,
        var: "i".to_string(),
        start: "0".to_string(),
        end: "n".to_string(),
        condition: "arr[i] >= 0".to_string(),
    });

    let mut mutated = atom.clone();
    mutated.forall_constraints[0].condition = "arr[i] > 0".to_string();

    assert_ne!(
        compute_contract_hash(&atom),
        compute_contract_hash(&mutated)
    );
}

#[test]
fn test_contract_hash_detects_temporal_effect_contract_changes() {
    let mut atom = test_atom(
        "process_order",
        vec![],
        "true",
        "result >= 0",
        "0",
        Some("i64"),
    );
    atom.effects.push(Effect::simple("Order"));
    atom.effect_pre
        .insert("Order".to_string(), "Created".to_string());
    atom.effect_post
        .insert("Order".to_string(), "Shipped".to_string());

    let mut mutated = atom.clone();
    mutated
        .effect_post
        .insert("Order".to_string(), "Cancelled".to_string());

    assert_ne!(
        compute_contract_hash(&atom),
        compute_contract_hash(&mutated)
    );
}

#[test]
fn test_contract_hash_detects_negated_effect_changes() {
    let mut atom = test_atom("pure_step", vec![], "true", "result == 0", "0", Some("i64"));
    atom.effects.push(Effect {
        name: "IO".to_string(),
        params: vec![],
        span: Span::default(),
        negated: true,
    });

    let mut mutated = atom.clone();
    mutated.effects[0].negated = false;

    assert_ne!(
        compute_contract_hash(&atom),
        compute_contract_hash(&mutated)
    );
}

#[test]
fn test_contract_hash_avoids_field_boundary_collisions() {
    let left = test_atom("ab", vec![], "c", "d", "0", Some("i64"));
    let right = test_atom("a", vec![], "bc", "d", "0", Some("i64"));

    assert_ne!(compute_contract_hash(&left), compute_contract_hash(&right));
}

#[test]
fn test_contract_hash_covers_parsed_contract_clauses() {
    let source = r#"
atom apply(x: i64, f: atom_ref(i64) -> i64)
    requires: x >= 0;
    ensures: result >= 0;
    contract(f): requires: x >= 0, ensures: result >= 0;
    body: call(f, x);
"#;
    let items = parse_module(source);
    let atom = items
        .iter()
        .find_map(|item| match item {
            Item::Atom(atom) => Some(atom.clone()),
            _ => None,
        })
        .expect("expected atom");
    let mut mutated = atom.clone();
    mutated.params[1].fn_contract_ensures = Some("result > 0".to_string());

    assert_ne!(
        compute_contract_hash(&atom),
        compute_contract_hash(&mutated)
    );
}

#[test]
fn test_contract_mutation_detection() {
    let atom = test_atom(
        "bounded_add",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && b >= 0",
        "result == a + b",
        "a + b",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    module_env.register_atom(&atom);
    let manifest = generate_contract_manifest(&module_env);

    let mut mutated = atom.clone();
    mutated.ensures = "result >= a".to_string();
    let err = verify_contract_integrity(&mutated, &manifest).unwrap_err();

    assert!(matches!(err, MumeiError::ContractMutation { .. }));
}

#[test]
fn test_contract_integrity_verification_flags_decreases_mutation() {
    let mut atom = test_atom(
        "bounded_dec",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && b >= 0",
        "result == a + b",
        "a + b",
        Some("i64"),
    );
    atom.decreases = Some("a".to_string());
    let mut module_env = ModuleEnv::new();
    module_env.register_atom(&atom);
    let manifest = generate_contract_manifest(&module_env);

    let mut mutated = atom.clone();
    mutated.decreases = Some("a + 1".to_string());
    let err = verify_contract_integrity(&mutated, &manifest).unwrap_err();

    assert!(matches!(err, MumeiError::ContractMutation { .. }));
}

#[test]
fn test_contract_integrity_verification_allows_implementation_changes() {
    let atom = test_atom(
        "bounded_add",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && b >= 0",
        "result == a + b",
        "a + b",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    module_env.register_atom(&atom);
    let manifest = generate_contract_manifest(&module_env);

    let mut changed_body = atom.clone();
    changed_body.body_expr = "(a + b)".to_string();

    assert!(verify_contract_integrity(&changed_body, &manifest).is_ok());
}

#[test]
fn test_decidable_fragment_warning_detects_unbounded_array_access() {
    let atom = test_atom(
        "read_unbounded",
        vec![
            test_param("arr", Some("[i64]")),
            test_param("i", Some("i64")),
        ],
        "i >= 0",
        "result == arr[i]",
        "arr[i]",
        Some("i64"),
    );
    let module_env = ModuleEnv::new();

    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(tags.iter().any(|tag| tag == "array_without_bounds"));
    assert!(outside_decidable_fragment_warning(&atom, &module_env)
        .is_some_and(|warning| warning.contains("outside_decidable_fragment")));
}

#[test]
fn test_decidable_fragment_warning_accepts_explicit_array_bounds() {
    let atom = test_atom(
        "read_bounded",
        vec![
            test_param("arr", Some("[i64]")),
            test_param("i", Some("i64")),
        ],
        "i >= 0 && i < len(arr)",
        "result == arr[i]",
        "arr[i]",
        Some("i64"),
    );
    let module_env = ModuleEnv::new();

    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(!tags.iter().any(|tag| tag == "array_without_bounds"));
}

#[test]
fn test_decidable_fragment_warning_detects_complex_temporal_effect() {
    let mut atom = test_atom("temporal", vec![], "true", "result == 0", "0", Some("i64"));
    atom.effects.push(Effect::simple("Protocol"));

    let mut module_env = ModuleEnv::new();
    module_env.register_effect(&EffectDef {
        name: "Protocol".to_string(),
        params: vec![],
        constraint: None,
        includes: vec![],
        refinement: None,
        parent: vec![],
        span: Span::default(),
        states: vec!["S0", "S1", "S2", "S3", "S4"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        transitions: (0..9)
            .map(|idx| EffectTransition {
                operation: format!("op{idx}"),
                from_state: "S0".to_string(),
                to_state: "S1".to_string(),
            })
            .collect(),
        initial_state: Some("S0".to_string()),
    });

    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(tags.iter().any(|tag| tag == "complex_temporal_effect"));
}

#[test]
fn test_array_store_promotes_int_literal_for_real_arrays() {
    let atom = test_atom(
        "store_real_array",
        vec![test_param("arr", Some("[f64]"))],
        "len(arr) >= 1",
        "result == 42.0",
        "{ arr[0] = 42; arr[0] }",
        Some("f64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));

    verify(&hir, Path::new("."), &module_env).unwrap();
}

#[test]
fn test_array_store_updates_subsequent_selects_for_ffi_buffers() {
    let atom = test_atom(
        "ffi_buffer_store_roundtrip",
        vec![test_param("buf", Some("[i64]"))],
        "len(buf) >= 1",
        "result == 7",
        "{ buf[0] = 7; buf[0] }",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));

    verify(&hir, Path::new("."), &module_env).unwrap();
}

#[test]
fn test_array_store_rejects_out_of_bounds_ffi_buffers() {
    let atom = test_atom(
        "ffi_buffer_store_oob",
        vec![test_param("buf", Some("[i64]"))],
        "len(buf) >= 1",
        "result == 7",
        "{ buf[1] = 7; 7 }",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));

    let err = verify(&hir, Path::new("."), &module_env).unwrap_err();
    assert!(err.to_string().contains("Potential Out-of-Bounds store"));
}

fn verify_f64_div(name: &str, requires: &str, ensures: &str, body: &str) -> Result<(), MumeiError> {
    let atom = test_atom(
        name,
        vec![test_param("a", Some("f64")), test_param("b", Some("f64"))],
        requires,
        ensures,
        body,
        Some("f64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    verify(&hir, Path::new("."), &module_env).map(|_| ())
}

#[test]
fn test_f64_division_rejects_possible_zero_divisor() {
    let err = verify_f64_div("fdiv_zero", "true", "true", "{ a / b }").unwrap_err();
    assert!(err.to_string().contains("division by zero"), "{err}");
    let err = verify_f64_div("fdiv_nonneg", "b >= 0.0", "true", "{ a / b }").unwrap_err();
    assert!(err.to_string().contains("division by zero"), "{err}");
    let err = verify_f64_div("fdiv_lit", "true", "true", "{ a / 0.0 }").unwrap_err();
    assert!(err.to_string().contains("division by zero"), "{err}");
}

#[test]
fn test_f64_division_accepts_nonzero_divisor() {
    verify_f64_div("fdiv_req", "b > 0.0", "true", "{ a / b }").unwrap();
    verify_f64_div("fdiv_neq", "b != 0.0", "true", "{ a / b }").unwrap();
    verify_f64_div(
        "fdiv_guard",
        "true",
        "true",
        "{ if b == 0.0 { 0.0 } else { a / b } }",
    )
    .unwrap();
    verify_f64_div("fdiv_lit_ok", "true", "true", "{ a / 2.0 }").unwrap();
}

#[test]
fn test_f64_division_guard_does_not_leak() {
    let err = verify_f64_div(
        "fdiv_leak",
        "true",
        "true",
        "{ let q = if b == 0.0 { 0.0 } else { a / b }; q + a / b }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("division by zero"), "{err}");
}

#[test]
fn test_f64_division_wrong_postcondition_is_refuted() {
    verify_f64_div(
        "fdiv_right",
        "a == 3.0 && b == 2.0",
        "result == 1.5",
        "{ a / b }",
    )
    .unwrap();
    let err = verify_f64_div(
        "fdiv_wrong",
        "a == 3.0 && b == 2.0",
        "result == 1.0",
        "{ a / b }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
}

fn verify_i64_div(name: &str, requires: &str, ensures: &str, body: &str) -> Result<(), MumeiError> {
    let atom = test_atom(
        name,
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        requires,
        ensures,
        body,
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    verify(&hir, Path::new("."), &module_env).map(|_| ())
}

fn assert_zero_divisor(err: MumeiError) {
    let msg = err.to_string();
    assert!(
        msg.contains("division by zero") || msg.contains("divisor may be zero"),
        "{msg}"
    );
}

#[test]
fn test_contract_division_rejects_possible_zero_divisor() {
    for (name, requires, ensures) in [
        ("req_div", "a / b > 0", "true"),
        ("req_rem", "a % b == 0", "true"),
        ("req_div_nonneg", "b >= 0 && a / b > 0", "true"),
        ("req_div_lit", "a / 0 == 0", "true"),
        ("req_div_wrong_guard", "a != 0 => a / b > 0", "true"),
        ("ens_div", "true", "result == 0 || result == a / b"),
        ("ens_rem", "b >= 0", "result == 0 || result == a % b"),
    ] {
        assert_zero_divisor(verify_i64_div(name, requires, ensures, "{ 0 }").unwrap_err());
    }
    for (name, requires, ensures) in [
        ("freq_div", "a / b > 0.0", "true"),
        ("freq_div_nonneg", "b >= 0.0 && a / b > 0.0", "true"),
        ("fens_div", "true", "result == 0.0 || result == a / b"),
    ] {
        assert_zero_divisor(verify_f64_div(name, requires, ensures, "{ 0.0 }").unwrap_err());
    }
}

#[test]
fn test_contract_division_under_a_quantifier_still_checks_the_range() {
    assert_zero_divisor(
        verify_i64_div(
            "req_forall_zero",
            "forall(i, 0, 3, a / i == a / i)",
            "true",
            "{ 0 }",
        )
        .unwrap_err(),
    );
}

#[test]
fn test_skipped_clause_drops_its_division_checks() {
    let err = verify_i64_div(
        "req_skipped_div",
        "a / b > 0 || no_such_fn(a)",
        "true",
        "{ 0 }",
    )
    .unwrap_err();
    assert!(is_unverifiable_error_message(&err.to_string()), "{err}");
}

#[test]
fn test_contract_division_accepts_nonzero_divisor() {
    for (name, requires, ensures) in [
        ("req_div_ok", "b != 0 && a / b > 0", "true"),
        ("req_div_pos", "b > 0 && a / b >= 0", "true"),
        ("req_rem_ok", "b != 0 && a % b == 0", "true"),
        ("req_div_lit_ok", "a / 2 >= 0", "true"),
        ("req_div_implies", "b != 0 => a / b > 0", "true"),
        ("req_div_or", "b == 0 || a / b > 0", "true"),
        (
            "ens_div_implies",
            "true",
            "b != 0 => result == 0 || result == a / b",
        ),
    ] {
        verify_i64_div(name, requires, ensures, "{ 0 }").unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    verify_i64_div("ens_div_body", "b > 0", "result == a / b", "{ a / b }").unwrap();
    for (name, requires) in [
        ("req_forall_div", "forall(i, 1, 3, a / i == a / i)"),
        ("req_exists_div", "exists(i, 1, 3, a % i == 0)"),
    ] {
        verify_i64_div(name, requires, "true", "{ 0 }").unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    for (name, requires) in [
        ("freq_div_ok", "b != 0.0 && a / b > 0.0"),
        ("freq_div_pos", "b > 0.0 && a / b >= 0.0"),
        ("freq_div_lit_ok", "a / 2.0 >= 0.0"),
    ] {
        verify_f64_div(name, requires, "true", "{ 0.0 }").unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn test_requires_division_by_nonzero_still_constrains_inputs() {
    verify_i64_div(
        "req_div_fact",
        "b == 2 && a / b == 3",
        "result == 6 || result == 7",
        "{ a }",
    )
    .unwrap();
    let err = verify_i64_div(
        "req_div_fact_wrong",
        "b == 2 && a / b == 3",
        "result == 6",
        "{ a }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
}

fn verify_struct_result(name: &str, ensures: &str) -> Result<(), MumeiError> {
    let source = format!(
        "struct Parsed {{\n    ok: bool,\n    value: i64,\n}}\n\n\
         atom {name}(x: i64) -> Parsed\n    requires: true;\n    ensures: {ensures};\n    \
         body: {{ if x < 0 {{ Parsed {{ ok: false, value: 0 }} }} else {{ Parsed {{ ok: true, value: x }} }} }}\n"
    );
    let items = crate::parser::parse_module(&source);
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    let mut atoms = Vec::new();
    for item in &items {
        match item {
            crate::parser::Item::StructDef(sdef) => module_env.register_struct(sdef),
            crate::parser::Item::Atom(atom) => atoms.push(atom.clone()),
            _ => {}
        }
    }
    for atom in &atoms {
        module_env.register_atom(atom);
    }
    let atom = atoms.into_iter().next().expect("atom");
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    verify(&hir, Path::new("."), &module_env).map(|_| ())
}

#[test]
fn test_ensures_negated_bool_field() {
    verify_struct_result("neg_field_ok", "!result.ok => x < 0").unwrap();
    verify_struct_result(
        "neg_field_both",
        "(!result.ok => x < 0) && (x < 0 => !result.ok)",
    )
    .unwrap();
    verify_struct_result(
        "neg_field_and",
        "(!result.ok && x < 0) || (result.ok && x >= 0)",
    )
    .unwrap();
    verify_struct_result("neg_minus_field", "-result.value <= 0").unwrap();
}

#[test]
fn test_ensures_negated_bool_field_still_refutes() {
    let err = verify_struct_result("neg_field_bad", "!result.ok => x >= 0").unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
    let err = verify_struct_result("neg_field_bad2", "!result.ok").unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
    let err = verify_struct_result("neg_minus_bad", "-result.value < 0").unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
}

fn verify_rem_atom(
    name: &str,
    requires: &str,
    ensures: &str,
    body: &str,
) -> Result<(), MumeiError> {
    let atom = test_atom(
        name,
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        requires,
        ensures,
        body,
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    verify(&hir, Path::new("."), &module_env).map(|_| ())
}

#[test]
fn test_rem_truncates_toward_zero_for_all_signs() {
    verify_rem_atom("rem_pp", "a == 7 && b == 2", "result == 1", "{ a % b }").unwrap();
    verify_rem_atom(
        "rem_np",
        "a == 0 - 7 && b == 2",
        "result == 0 - 1",
        "{ a % b }",
    )
    .unwrap();
    verify_rem_atom("rem_pn", "a == 7 && b == 0 - 2", "result == 1", "{ a % b }").unwrap();
    verify_rem_atom(
        "rem_nn",
        "a == 0 - 7 && b == 0 - 2",
        "result == 0 - 1",
        "{ a % b }",
    )
    .unwrap();
}

#[test]
fn test_div_truncates_toward_zero_for_all_signs() {
    // `/` truncates toward zero like `%`, `sdiv`/`srem` in the
    // emitted IR, and the ported source languages — Z3's `div` is
    // Euclidean and would divide a negative dividend the other way.
    verify_i64_div("div_pp", "a == 7 && b == 2", "result == 3", "{ a / b }").unwrap();
    verify_i64_div(
        "div_np",
        "a == 0 - 7 && b == 2",
        "result == 0 - 3",
        "{ a / b }",
    )
    .unwrap();
    verify_i64_div(
        "div_pn",
        "a == 7 && b == 0 - 2",
        "result == 0 - 3",
        "{ a / b }",
    )
    .unwrap();
    verify_i64_div(
        "div_nn",
        "a == 0 - 7 && b == 0 - 2",
        "result == 3",
        "{ a / b }",
    )
    .unwrap();
    // The Euclidean answer a negative dividend gave before the fix is
    // now refuted.
    let err = verify_i64_div(
        "div_np_euclidean",
        "a == 0 - 7 && b == 2",
        "result == 0 - 4",
        "{ a / b }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
}

#[test]
fn test_rem_bounds_and_identity() {
    verify_rem_atom(
        "rem_bounds",
        "a >= 0 && b > 0",
        "result >= 0 && result < b",
        "{ a % b }",
    )
    .unwrap();
    // `/` and `%` pair on the same truncating quotient, so the
    // div/rem identity holds for every nonzero divisor.
    verify_rem_atom(
        "rem_identity",
        "b != 0",
        "result == a",
        "{ (a / b) * b + a % b }",
    )
    .unwrap();
    let err = verify_rem_atom(
        "rem_identity_plus_one",
        "b != 0",
        "result == a + 1",
        "{ (a / b) * b + a % b }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
    verify_rem_atom("rem_sign", "b != 0 && a < 0", "result <= 0", "{ a % b }").unwrap();
}

#[test]
fn test_rem_rejects_possible_zero_divisor() {
    let err = verify_rem_atom("rem_zero", "true", "true", "{ a % b }").unwrap_err();
    assert!(err.to_string().contains("division by zero"));
    verify_rem_atom(
        "rem_guarded",
        "true",
        "true",
        "{ if b == 0 { 0 } else { a % b } }",
    )
    .unwrap();
}

#[test]
fn test_rem_wrong_postcondition_is_refuted() {
    let err =
        verify_rem_atom("rem_wrong", "a == 7 && b == 3", "result == 2", "{ a % b }").unwrap_err();
    assert!(err.to_string().contains("Postcondition"), "{err}");
}

#[test]
fn test_rem_parses_with_multiplicative_precedence() {
    verify_rem_atom(
        "rem_prec",
        "a == 10 && b == 4",
        "result == 3",
        "{ 1 + a % b }",
    )
    .unwrap();
    verify_rem_atom(
        "rem_prec2",
        "a == 10 && b == 4",
        "result == 0",
        "{ a * 2 % b }",
    )
    .unwrap();
}

fn verify_guarded_array_body(name: &str, requires: &str, body: &str) -> Result<(), MumeiError> {
    let atom = test_atom(
        name,
        vec![test_param("a", Some("[i64]")), test_param("n", Some("i64"))],
        requires,
        "true",
        body,
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    verify(&hir, Path::new("."), &module_env).map(|_| ())
}

#[test]
fn test_array_access_uses_enclosing_if_guard() {
    verify_guarded_array_body(
        "guarded_read",
        "len(a) == n && n >= 0",
        "{ if n < 4 { 0 } else { a[3] } }",
    )
    .unwrap();
}

#[test]
fn test_array_access_uses_else_guard_and_nested_guards() {
    verify_guarded_array_body(
        "nested_guarded_read",
        "len(a) == n",
        "{ if n > 0 { if 2 < n { a[2] } else { a[0] } } else { 0 } }",
    )
    .unwrap();
}

#[test]
fn test_array_access_still_rejects_insufficient_guard() {
    let err = verify_guarded_array_body(
        "weak_guarded_read",
        "len(a) == n && n >= 0",
        "{ if n < 3 { 0 } else { a[3] } }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Potential Out-of-Bounds on 'a'"));
}

#[test]
fn test_array_access_guard_does_not_leak_past_branch() {
    let err = verify_guarded_array_body(
        "leaky_guarded_read",
        "len(a) == n && n >= 0",
        "{ let x = if n < 4 { 0 } else { a[3] }; x + a[3] }",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Potential Out-of-Bounds on 'a'"));
}

#[test]
fn test_array_store_uses_enclosing_if_guard() {
    verify_guarded_array_body(
        "guarded_store",
        "len(a) == 5",
        "{ if n >= 0 && n < 5 { a[n] = 1; 1 } else { 0 } }",
    )
    .unwrap();
}

#[test]
fn test_array_store_still_rejects_insufficient_guard() {
    let err = verify_guarded_array_body(
        "weak_guarded_store",
        "len(a) == 5",
        "{ if n >= 0 && n <= 5 { a[n] = 1; 1 } else { 0 } }",
    )
    .unwrap_err();
    assert!(err
        .to_string()
        .contains("Potential Out-of-Bounds store on 'a'"));
}

#[test]
fn test_array_access_uses_short_circuit_guard() {
    verify_guarded_array_body(
        "short_circuit_read",
        "len(a) == n",
        "{ if n > 1 && a[1] > 0 { 1 } else { 0 } }",
    )
    .unwrap();
}

#[test]
fn test_executor_marks_symbolic_exponent_ensures_unverifiable() {
    let atom = test_atom(
        "pow_unverifiable",
        vec![test_param("x", Some("i64")), test_param("y", Some("i64"))],
        "x >= 0",
        "result == x**y && result == x",
        "x",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));

    let output_dir = std::env::temp_dir().join(format!(
        "mumei-unverifiable-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&output_dir).unwrap();

    let err = verify(&hir, &output_dir, &module_env).unwrap_err();
    assert!(err.to_string().contains("Unverifiable"));

    let report = std::fs::read_to_string(output_dir.join("report.json")).unwrap();
    let report_json: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report_json["status"], "unverifiable");
    assert_eq!(report_json["context_reachability"], "unknown");
    assert_eq!(report_json["ensures_outcomes"][0]["outcome"], "skipped");
    let diagnostics = report_json["diagnostics"].as_array().unwrap();
    assert!(diagnostics.iter().any(|diag| {
        diag.as_str()
            .map(|diag| {
                diag.starts_with("Skipped unsupported Z3 clause: ensures clause 'result == x")
                    && diag.contains("Unsupported exponentiation")
            })
            .unwrap_or(false)
    }));
    assert!(report_json["skipped_clauses"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(report_json["partial"], true);
}

#[test]
fn test_executor_skips_nested_comparison_chain_clause_instead_of_reinterpreting_it() {
    let atom = test_atom(
        "nested_comparison_unverifiable",
        vec![test_param("x", Some("i64")), test_param("y", Some("i64"))],
        "true",
        "result == x < y == result",
        "x",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));

    let output_dir = std::env::temp_dir().join(format!(
        "mumei-nested-comparison-unverifiable-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&output_dir).unwrap();

    let err = verify(&hir, &output_dir, &module_env).unwrap_err();
    assert!(err.to_string().contains("Unverifiable"));

    let report = std::fs::read_to_string(output_dir.join("report.json")).unwrap();
    let report_json: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report_json["status"], "unverifiable");
    let diagnostics = report_json["diagnostics"].as_array().unwrap();
    assert!(diagnostics.iter().any(|diag| {
        diag.as_str()
            .map(|diag| {
                diag.starts_with(
                    "Skipped unsupported Z3 clause: ensures clause 'result == x < y == result'",
                ) && diag.contains("nested comparison inside a comparison-chain operand")
            })
            .unwrap_or(false)
    }));
}

#[test]
fn test_executor_marks_skipped_requires_unverifiable() {
    let atom = test_atom(
        "identity_with_unsupported_requires",
        vec![test_param("x", Some("i64"))],
        "is_hex_digit(x)",
        "result == x",
        "x",
        Some("i64"),
    );
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(&atom);
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));

    let output_dir = std::env::temp_dir().join(format!(
        "mumei-success-skipped-requires-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&output_dir).unwrap();

    let error = verify(&hir, &output_dir, &module_env).unwrap_err();
    assert!(is_unverifiable_error_message(&error.to_string()));

    let report = std::fs::read_to_string(output_dir.join("report.json")).unwrap();
    let report_json: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report_json["status"], "unverifiable");
    assert!(report_json["skipped_clauses"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(report_json["partial"], true);
    assert_eq!(report_json["skipped_clause_details"][0]["atom"], atom.name);
    assert!(report_json["skipped_clause_details"][0]["message"]
        .as_str()
        .unwrap()
        .contains("requires clause 'is_hex_digit(x)': Verification Error: Unknown function"));
}

// ---- constraint_to_natural_language tests ----

#[test]
fn test_constraint_to_natural_language_range() {
    let result =
        constraint_to_natural_language("age", "BoundedAge", "age >= 0 && age <= 120", "150");
    assert!(result.contains("age"));
    assert!(result.contains("150"));
}

#[test]
fn test_constraint_to_natural_language_modulo() {
    let result = constraint_to_natural_language("n", "EvenInt", "n % 2 == 0", "3");
    assert!(result.contains("multiple") || result.contains("倍数"));
    assert!(result.contains("3"));
}

#[test]
fn test_constraint_to_natural_language_enum() {
    let result = constraint_to_natural_language(
        "status",
        "StatusCode",
        "status == 1 || status == 2 || status == 3",
        "5",
    );
    assert!(result.contains("one of") || result.contains("のいずれか"));
    assert!(result.contains("5"));
}

#[test]
fn test_constraint_to_natural_language_negation() {
    let result = constraint_to_natural_language("x", "NonZero", "x != 0", "0");
    assert!(result.contains("not") || result.contains("ありません"));
    assert!(result.contains("0"));
}

#[test]
fn test_constraint_to_natural_language_string_constraint() {
    let result = constraint_to_natural_language(
        "path",
        "SafePath",
        "starts_with(path, \"/tmp/\")",
        "/etc/passwd",
    );
    assert!(result.contains("starts_with") || result.contains("start"));
}

#[test]
fn test_constraint_to_natural_language_comparison() {
    let result = constraint_to_natural_language("x", "Positive", "x > 0", "-1");
    assert!(result.contains("greater than") || result.contains("より大きい"));
}

#[test]
fn test_constraint_to_natural_language_fallback() {
    let result = constraint_to_natural_language("x", "Custom", "some_complex_pred(x)", "42");
    assert!(result.contains("x"));
    assert!(result.contains("42"));
}

// ---- suggestion_for_failure_type tests ----

#[test]
fn test_suggestion_for_failure_type_division() {
    let suggestion = suggestion_for_failure_type(FAILURE_DIVISION_BY_ZERO);
    assert!(suggestion.contains("divisor") || suggestion.contains("0"));
}

#[test]
fn test_suggestion_for_failure_type_linearity() {
    let suggestion = suggestion_for_failure_type(FAILURE_LINEARITY_VIOLATED);
    assert!(
        suggestion.contains("Clone")
            || suggestion.contains("clone")
            || suggestion.contains("クローン")
    );
}

#[test]
fn test_suggestion_for_failure_type_effect() {
    let suggestion = suggestion_for_failure_type("effect_not_allowed");
    assert!(suggestion.contains("effect") || suggestion.contains("エフェクト"));
}

#[test]
fn test_suggestion_for_failure_type_postcondition() {
    let suggestion = suggestion_for_failure_type(FAILURE_POSTCONDITION_VIOLATED);
    assert!(!suggestion.is_empty());
}

#[test]
fn test_suggestion_for_failure_type_precondition() {
    let suggestion = suggestion_for_failure_type(FAILURE_PRECONDITION_VIOLATED);
    assert!(!suggestion.is_empty());
}

// ---- build_division_by_zero_feedback tests ----

#[test]
fn test_build_division_by_zero_feedback() {
    let feedback = build_division_by_zero_feedback("10", "0");
    assert_eq!(feedback["failure_type"], FAILURE_DIVISION_BY_ZERO);
    assert!(feedback["counter_example"]["dividend"].as_str().is_some());
    assert!(feedback["counter_example"]["divisor"].as_str().is_some());
}

// ---- build_linearity_feedback tests ----

#[test]
fn test_build_linearity_feedback() {
    let violations = vec!["Variable 'x' used after being consumed".to_string()];
    let span = Span {
        file: "test.mm".to_string(),
        line: 10,
        col: 1,
        len: 5,
    };
    let feedback = build_linearity_feedback("test_atom", &violations, &span);
    assert_eq!(feedback["failure_type"], FAILURE_LINEARITY_VIOLATED);
    assert!(feedback["violations"].is_array());
    assert_eq!(feedback["atom"], "test_atom");
}

// ---- build_effect_feedback tests ----

#[test]
fn test_build_effect_feedback() {
    let allowed = vec!["FileRead".to_string()];
    let missing = vec!["FileWrite".to_string()];
    let feedback = build_effect_feedback("test_atom", "FileWrite", &allowed, &missing);
    assert_eq!(feedback["failure_type"], "effect_not_allowed");
    assert_eq!(feedback["attempted_effect"], "FileWrite");
    assert!(feedback["allowed_effects"].is_array());
    assert!(feedback["missing_effects"].is_array());
}

// ---- try_match_comparison tests ----

#[test]
fn test_try_match_comparison() {
    let result = try_match_comparison("x > 10", "x", "Bounded", "5");
    assert!(result.is_some());
    let msg = result.unwrap();
    assert!(msg.contains("greater than") || msg.contains("より大きい"));
    assert!(msg.contains("5"));
}

#[test]
fn test_try_match_comparison_lte() {
    let result = try_match_comparison("x <= 100", "x", "Capped", "150");
    assert!(result.is_some());
    let msg = result.unwrap();
    assert!(msg.contains("at most") || msg.contains("以下"));
}

// ---- SecurityPolicy tests ----

#[test]
fn test_security_policy_new() {
    let policy = SecurityPolicy::new();
    assert!(policy.allowed_effects.is_empty());
}

#[test]
fn test_security_policy_allow_and_check() {
    let mut policy = SecurityPolicy::new();
    policy.allow_effect(
        "FileRead",
        vec![(
            "path".to_string(),
            "starts_with(path, \"/tmp/\")".to_string(),
        )],
    );
    assert!(policy.is_effect_allowed("FileRead"));
    assert!(!policy.is_effect_allowed("FileWrite"));
}

#[test]
fn test_security_policy_get_constraints() {
    let mut policy = SecurityPolicy::new();
    policy.allow_effect(
        "HttpGet",
        vec![(
            "url".to_string(),
            "starts_with(url, \"https://\")".to_string(),
        )],
    );
    let constraints = policy.get_constraints("HttpGet");
    assert_eq!(constraints.len(), 1);
    assert_eq!(constraints[0].0, "url");
}

#[test]
fn test_security_policy_check_param_constraint() {
    let mut policy = SecurityPolicy::new();
    policy.allow_effect(
        "FileRead",
        vec![(
            "path".to_string(),
            "starts_with(path, \"/tmp/\")".to_string(),
        )],
    );
    assert!(policy
        .check_param_constraint("FileRead", "path", Some("/tmp/data.txt"))
        .is_ok());
    assert!(policy
        .check_param_constraint("FileRead", "path", Some("/etc/passwd"))
        .is_err());
}

#[test]
fn test_substitute_method_calls_uses_dynamic_nested_passes() {
    let mut method_bodies = HashMap::new();
    method_bodies.insert("wrap".to_string(), "inner(x)".to_string());
    method_bodies.insert("inner".to_string(), "x + 1".to_string());

    let mut method_params = HashMap::new();
    method_params.insert("wrap".to_string(), vec!["x".to_string()]);
    method_params.insert("inner".to_string(), vec!["x".to_string()]);

    let expanded = substitute_method_calls("wrap(a) == inner(b)", &method_bodies, &method_params);
    assert!(expanded.contains("((a) + 1)"));
    assert!(expanded.contains("((b) + 1)"));
}

#[test]
fn test_contains_method_call_rejects_partial_names() {
    assert!(contains_method_call("add(a, b)", "add"));
    assert!(!contains_method_call("safe_add(a, b)", "add"));
    assert!(!contains_method_call("adder(a, b)", "add"));
}

// ---- evaluate_string_constraint tests ----

#[test]
fn test_evaluate_string_constraint_starts_with() {
    assert!(evaluate_string_constraint(
        "starts_with(path, \"/tmp/\")",
        "path",
        "/tmp/data.txt"
    ));
    assert!(!evaluate_string_constraint(
        "starts_with(path, \"/tmp/\")",
        "path",
        "/etc/passwd"
    ));
}

#[test]
fn test_evaluate_string_constraint_ends_with() {
    assert!(evaluate_string_constraint(
        "ends_with(file, \".mm\")",
        "file",
        "test.mm"
    ));
    assert!(!evaluate_string_constraint(
        "ends_with(file, \".mm\")",
        "file",
        "test.rs"
    ));
}

#[test]
fn test_evaluate_string_constraint_contains() {
    assert!(evaluate_string_constraint(
        "contains(url, \"api\")",
        "url",
        "https://api.example.com"
    ));
    assert!(!evaluate_string_constraint(
        "contains(url, \"api\")",
        "url",
        "https://example.com"
    ));
}

// ---- parse_tracking_label tests ----

#[test]
fn test_parse_tracking_label_requires() {
    let result = parse_tracking_label("track_requires");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "requires");
    assert!(sl.param.is_none());
    assert!(sl.type_name.is_none());
    assert!(sl.field.is_none());
    assert!(sl.description.contains("requires"));
    assert!(sl.description.contains("前提条件"));
}

#[test]
fn test_parse_tracking_label_refined_type() {
    let result = parse_tracking_label("track_refined_type_n::Nat");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "refined_type");
    assert_eq!(sl.param.as_deref(), Some("n"));
    assert_eq!(sl.type_name.as_deref(), Some("Nat"));
    assert!(sl.field.is_none());
    assert!(sl.description.contains("n"));
    assert!(sl.description.contains("Nat"));
    assert!(sl.description.contains("精緻型"));
}

#[test]
fn test_parse_tracking_label_refined_type_underscore_var() {
    let result = parse_tracking_label("track_refined_type_my_var::Pos");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "refined_type");
    assert_eq!(sl.param.as_deref(), Some("my_var"));
    assert_eq!(sl.type_name.as_deref(), Some("Pos"));
    assert!(sl.description.contains("my_var"));
    assert!(sl.description.contains("Pos"));
    assert!(sl.description.contains("精緻型"));
}

#[test]
fn test_parse_tracking_label_struct_field() {
    let result = parse_tracking_label("track_struct_field_p::age");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "struct_field");
    assert_eq!(sl.param.as_deref(), Some("p"));
    assert_eq!(sl.field.as_deref(), Some("age"));
    assert!(sl.type_name.is_none());
    assert!(sl.description.contains("p"));
    assert!(sl.description.contains("age"));
    assert!(sl.description.contains("構造体フィールド"));
}

#[test]
fn test_parse_tracking_label_struct_field_underscore() {
    let result = parse_tracking_label("track_struct_field_my_obj::my_field");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "struct_field");
    assert_eq!(sl.param.as_deref(), Some("my_obj"));
    assert_eq!(sl.field.as_deref(), Some("my_field"));
    assert!(sl.description.contains("my_obj"));
    assert!(sl.description.contains("my_field"));
    assert!(sl.description.contains("構造体フィールド"));
}

#[test]
fn test_parse_tracking_label_quantifier() {
    let result = parse_tracking_label("track_quantifier_0");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "quantifier");
    assert!(sl.param.is_none());
    assert!(sl.description.contains("#0"));
    assert!(sl.description.contains("量子化"));
}

#[test]
fn test_parse_tracking_label_u64_nonneg() {
    let result = parse_tracking_label("track_u64_nonneg_x");
    assert!(result.is_some());
    let sl = result.unwrap();
    assert_eq!(sl.constraint_type, "u64_nonneg");
    assert_eq!(sl.param.as_deref(), Some("x"));
    assert!(sl.description.contains("x"));
    assert!(sl.description.contains("u64"));
}

#[test]
fn test_parse_tracking_label_unknown() {
    assert!(parse_tracking_label("__alive_x").is_none());
    assert!(parse_tracking_label("__borrowed_y").is_none());
    assert!(parse_tracking_label("random_label").is_none());
}

// ---- build_contradiction_feedback tests ----

#[test]
fn test_build_contradiction_feedback_with_constraints() {
    let constraints = vec![
        "Precondition (requires)".to_string(),
        "Refined type constraint: n (Nat)".to_string(),
    ];
    let raw = vec![
        "track_requires".to_string(),
        "track_refined_type_n::Nat".to_string(),
    ];
    let structured: Vec<StructuredLabel> = raw
        .iter()
        .filter_map(|label| parse_tracking_label(label))
        .collect();
    let feedback = build_contradiction_feedback("test_atom", &constraints, &raw, &structured, None);
    assert_eq!(feedback["failure_type"], FAILURE_INVARIANT_VIOLATED);
    assert_eq!(feedback["atom"], "test_atom");
    assert!(feedback["conflicting_constraints"].is_array());
    assert_eq!(
        feedback["conflicting_constraints"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(feedback["raw_unsat_core"].is_array());
    assert!(feedback["structured_unsat_core"].is_array());
    let suc = feedback["structured_unsat_core"].as_array().unwrap();
    assert_eq!(suc.len(), 2);
    assert_eq!(suc[0]["constraint_type"], "requires");
    assert_eq!(suc[1]["constraint_type"], "refined_type");
    assert_eq!(suc[1]["param"], "n");
    assert_eq!(suc[1]["type_name"], "Nat");
    assert!(feedback["explanation"]
        .as_str()
        .unwrap()
        .contains("contradictory"));
}

#[test]
fn test_build_contradiction_feedback_empty() {
    let feedback = build_contradiction_feedback("test_atom", &[], &[], &[], None);
    assert_eq!(feedback["atom"], "test_atom");
    assert!(feedback["conflicting_constraints"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(feedback["structured_unsat_core"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(feedback["explanation"]
        .as_str()
        .unwrap()
        .contains("could not be determined"));
}

#[test]
fn test_extract_minimal_unsat_core_simple() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let a = Bool::new_const(&ctx, "A");
    let b = Bool::new_const(&ctx, "B");
    let track_a = Bool::new_const(&ctx, "track_a");
    let track_not_a = Bool::new_const(&ctx, "track_not_a");
    let track_b = Bool::new_const(&ctx, "track_b");

    solver.assert_and_track(&a, &track_a);
    solver.assert_and_track(&a.not(), &track_not_a);
    solver.assert_and_track(&b, &track_b);

    assert_eq!(solver.check(), SatResult::Unsat);

    let labels = vec![
        "track_a".to_string(),
        "track_not_a".to_string(),
        "track_b".to_string(),
    ];
    let minimal = extract_minimal_unsat_core(&solver, &labels, &ctx);

    assert_eq!(minimal.len(), 2);
    assert!(minimal.contains(&"track_a".to_string()));
    assert!(minimal.contains(&"track_not_a".to_string()));
    assert!(!minimal.contains(&"track_b".to_string()));
}

#[test]
fn test_extract_minimal_unsat_core_empty() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);

    let minimal = extract_minimal_unsat_core(&solver, &[], &ctx);
    assert!(minimal.is_empty());
}

#[test]
fn test_extract_minimal_unsat_core_single() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);

    let labels = vec!["track_a".to_string()];
    let minimal = extract_minimal_unsat_core(&solver, &labels, &ctx);

    assert_eq!(minimal, labels);
}

#[test]
fn test_extract_minimal_unsat_core_linear_matches_simple_case() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let a = Bool::new_const(&ctx, "A");
    let b = Bool::new_const(&ctx, "B");
    let track_a = Bool::new_const(&ctx, "track_a");
    let track_not_a = Bool::new_const(&ctx, "track_not_a");
    let track_b = Bool::new_const(&ctx, "track_b");

    solver.assert_and_track(&a, &track_a);
    solver.assert_and_track(&a.not(), &track_not_a);
    solver.assert_and_track(&b, &track_b);

    let labels = vec![
        "track_a".to_string(),
        "track_not_a".to_string(),
        "track_b".to_string(),
    ];
    let minimal = extract_minimal_unsat_core_linear(&solver, &labels, &ctx);

    assert_eq!(minimal.len(), 2);
    assert!(minimal.contains(&"track_a".to_string()));
    assert!(minimal.contains(&"track_not_a".to_string()));
    assert!(!minimal.contains(&"track_b".to_string()));
}

#[test]
fn test_profiler_basic() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);

    let mut profiler = IncrementalProfiler::new(&solver, &ctx);

    let x = Int::new_const(&ctx, "profiler_x");
    let y = Int::new_const(&ctx, "profiler_y");

    solver.assert(&x._eq(&y));
    profiler.profile_assertion("constraint_1", Some("test.mm:10".to_string()));

    solver.assert(&x.ge(&Int::from_i64(&ctx, 0)));
    profiler.profile_assertion("constraint_2", Some("test.mm:11".to_string()));

    let heatmap = profiler.build_heatmap("test_atom", "test_timeout");

    assert_eq!(heatmap.atom_name, "test_atom");
    assert_eq!(heatmap.timeout_reason, "test_timeout");
    assert_eq!(heatmap.constraints.len(), 2);
    assert_eq!(heatmap.constraints[0].constraint_id, "constraint_1");
    assert_eq!(
        heatmap.constraints[1].source_location,
        Some("test.mm:11".to_string())
    );
}

#[test]
fn test_top_consumers_summary_orders_by_rlimit() {
    let constraints = vec![
        ConstraintProfile {
            constraint_id: "low".to_string(),
            rlimit_consumed: 1,
            time_ms: 0,
            source_location: None,
        },
        ConstraintProfile {
            constraint_id: "high".to_string(),
            rlimit_consumed: 10,
            time_ms: 0,
            source_location: None,
        },
    ];

    assert_eq!(
        profiler::top_consumers_summary(&constraints, 1),
        "high (10 rlimit)"
    );
}

#[test]
fn test_profiler_attributes_check_rlimit_to_recent_constraints() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let mut profiler = IncrementalProfiler::new(&solver, &ctx);

    let x = Int::new_const(&ctx, "profiler_check_x");
    let y = Int::new_const(&ctx, "profiler_check_y");
    solver.assert(&x.gt(&Int::from_i64(&ctx, 0)));
    profiler.profile_assertion("constraint_1", None);
    solver.assert(&y._eq(&(x.clone() + 1_i64)));
    profiler.profile_assertion("constraint_2", None);

    let checkpoint = profiler.begin_check();
    assert_eq!(solver.check(), SatResult::Sat);
    profiler.end_check(checkpoint);

    let heatmap = profiler.build_heatmap("test_atom", "test_timeout");
    assert!(heatmap
        .constraints
        .iter()
        .all(|c| c.constraint_id != "solver_check"));
    assert!(
        heatmap
            .constraints
            .iter()
            .map(|constraint| constraint.rlimit_consumed)
            .sum::<u64>()
            <= heatmap.total_rlimit
    );
}

#[test]
fn test_build_contradiction_feedback_with_minimal_core() {
    let constraints = vec![
        "Precondition (requires)".to_string(),
        "Refined type constraint: n (Nat)".to_string(),
    ];
    let raw = vec![
        "track_requires".to_string(),
        "track_refined_type_n::Nat".to_string(),
        "track_quantifier_0".to_string(),
    ];
    let minimal = vec![
        "track_requires".to_string(),
        "track_refined_type_n::Nat".to_string(),
    ];
    let structured: Vec<StructuredLabel> = raw
        .iter()
        .filter_map(|label| parse_tracking_label(label))
        .collect();

    let feedback = build_contradiction_feedback_with_minimal_core(
        "test_atom",
        &constraints,
        &raw,
        &structured,
        &minimal,
    );

    assert_eq!(feedback["minimal_unsat_core"], json!(minimal));
    assert_eq!(feedback["minimal_core_size"], 2);
    assert_eq!(feedback["total_core_size"], 3);
    assert_eq!(feedback["reduction_ratio"], json!(2.0 / 3.0));
    assert!(feedback["suggestion"]
        .as_str()
        .unwrap()
        .contains("Minimal conflicting constraints"));
}

#[test]
fn test_build_contradiction_feedback_accepts_optional_minimal_core() {
    let raw = vec![
        "track_requires".to_string(),
        "track_refined_type_n::Nat".to_string(),
        "track_quantifier_0".to_string(),
    ];
    let minimal = vec![
        "track_requires".to_string(),
        "track_refined_type_n::Nat".to_string(),
    ];
    let structured: Vec<StructuredLabel> = raw
        .iter()
        .filter_map(|label| parse_tracking_label(label))
        .collect();
    let constraints: Vec<String> = structured
        .iter()
        .map(|label| label.description.clone())
        .collect();

    let feedback =
        build_contradiction_feedback("test_atom", &constraints, &raw, &structured, Some(&minimal));

    assert_eq!(feedback["minimal_unsat_core"], json!(minimal));
    assert_eq!(feedback["minimal_core_size"], 2);
    assert_eq!(feedback["total_core_size"], 3);
    assert_eq!(feedback["reduction_ratio"], json!(2.0 / 3.0));
}

// =========================================================================
// Task 0: Explosion Prevention Infrastructure tests
// =========================================================================

#[test]
fn test_constraint_budget_exceeded() {
    // Simulate constraint budget exceeded by setting a very low budget
    let ctx = z3::Context::new(&z3::Config::new());
    let count_cell = std::cell::Cell::new(0usize);
    let has_string_cell = std::cell::Cell::new(false);
    let module_env = ModuleEnv::new();

    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: Some(&count_cell),
        constraint_budget: 5, // Very low budget
        has_string_constraints: Some(&has_string_cell),
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };

    // Each call increments and checks
    for i in 0..5 {
        let result = check_constraint_budget(&vc, "test_atom");
        assert!(result.is_ok(), "Should succeed at count {}", i + 1);
    }

    // 6th call should exceed budget (count becomes 6 > 5)
    let result = check_constraint_budget(&vc, "test_atom");
    assert!(result.is_err());
    let err_msg = format!("{}", result.unwrap_err());
    assert!(err_msg.contains("Constraint budget exceeded"));
    assert!(err_msg.contains("test_atom"));
    assert!(err_msg.contains("limit: 5"));
}

#[test]
fn test_constraint_budget_no_limit() {
    // When constraint_count is None, no budget checking occurs
    let ctx = z3::Context::new(&z3::Config::new());
    let module_env = ModuleEnv::new();

    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };

    // Should always succeed when no constraint tracking
    for _ in 0..100 {
        assert!(check_constraint_budget(&vc, "test_atom").is_ok());
    }
}

#[test]
fn test_verification_metrics_basic() {
    let mut metrics = VerificationMetrics::new("test_atom");

    assert_eq!(metrics.atom_name, "test_atom");
    assert!(metrics.phase_times.is_empty());
    assert_eq!(metrics.total_constraints, 0);
    assert_eq!(metrics.z3_check_time, std::time::Duration::ZERO);
    assert!(metrics.solver_config_fingerprint.is_empty());
    assert_eq!(metrics.task_id, None);
    assert_eq!(metrics.timeout_ms, 0);
    assert_eq!(metrics.cancel_reason, None);

    // Record some phases
    metrics.record_phase("Phase 1", std::time::Duration::from_millis(10));
    metrics.record_phase("Phase 2", std::time::Duration::from_millis(20));
    metrics.total_constraints = 42;
    metrics.z3_check_time = std::time::Duration::from_millis(5);

    assert_eq!(metrics.phase_times.len(), 2);
    assert_eq!(metrics.phase_times[0].0, "Phase 1");
    assert_eq!(
        metrics.phase_times[0].1,
        std::time::Duration::from_millis(10)
    );
    assert_eq!(metrics.phase_times[1].0, "Phase 2");
    assert_eq!(metrics.total_constraints, 42);
    assert_eq!(metrics.z3_check_time, std::time::Duration::from_millis(5));
}

#[test]
fn test_solver_config_fingerprint_changes_with_config() {
    let base = compute_solver_config_fingerprint(30000, true, false, false, true);
    assert_eq!(
        base,
        compute_solver_config_fingerprint(30000, true, false, false, true)
    );
    assert_ne!(
        base,
        compute_solver_config_fingerprint(10000, true, false, false, true)
    );
    assert_ne!(
        base,
        compute_solver_config_fingerprint(30000, false, false, false, true)
    );
    assert_ne!(
        base,
        compute_solver_config_fingerprint(30000, true, true, false, true)
    );
    assert_ne!(
        base,
        compute_solver_config_fingerprint(30000, true, false, true, true)
    );
    assert_ne!(
        base,
        compute_solver_config_fingerprint(30000, true, false, false, false)
    );
}

#[test]
fn test_has_string_constraints_flag() {
    // Test that the has_string_constraints flag can be set and read
    let cell = std::cell::Cell::new(false);
    assert!(!cell.get());
    cell.set(true);
    assert!(cell.get());
}

#[test]
fn test_default_constraint_budget_value() {
    assert_eq!(DEFAULT_CONSTRAINT_BUDGET, 1000);
}

// =========================================================================
// Task 4: Effect Parameter Z3 String Sort — Tests
// =========================================================================

#[test]
fn test_constant_path_ok() {
    // Constant path "/tmp/data.txt" should pass starts_with(path, "/tmp/") constraint
    assert!(check_constant_constraint(
        "/tmp/data.txt",
        "starts_with(path, \"/tmp/\")",
        &["path"]
    ));
    assert!(check_constant_constraint(
        "/tmp/nested/file.log",
        "starts_with(path, \"/tmp/\")",
        &["path"]
    ));
}

#[test]
fn test_constant_path_ng() {
    // Constant path "/etc/passwd" should fail starts_with(path, "/tmp/") constraint
    assert!(!check_constant_constraint(
        "/etc/passwd",
        "starts_with(path, \"/tmp/\")",
        &["path"]
    ));
    assert!(!check_constant_constraint(
        "/var/log/syslog",
        "starts_with(path, \"/tmp/\")",
        &["path"]
    ));
}

#[test]
fn test_z3_string_parse_constraint_starts_with() {
    // Test parse_constraint_to_z3_string with starts_with
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let param = Z3String::new_const(&ctx, "path");

    // starts_with should produce a Bool constraint
    let result = parse_constraint_to_z3_string(&ctx, "starts_with(path, \"/tmp/\")", &param);
    assert!(result.is_some(), "starts_with constraint should parse");

    // ends_with should also work
    let result2 = parse_constraint_to_z3_string(&ctx, "ends_with(path, \".txt\")", &param);
    assert!(result2.is_some(), "ends_with constraint should parse");

    // contains should also work
    let result3 = parse_constraint_to_z3_string(&ctx, "contains(path, \"data\")", &param);
    assert!(result3.is_some(), "contains constraint should parse");

    // not_contains should also work
    let result4 = parse_constraint_to_z3_string(&ctx, "not_contains(path, \"..\")", &param);
    assert!(result4.is_some(), "not_contains constraint should parse");

    // Invalid constraint should return None
    let result5 = parse_constraint_to_z3_string(&ctx, "unknown_fn(path, \"x\")", &param);
    assert!(result5.is_none(), "unknown constraint should return None");
}

#[test]
fn test_z3_literal_not_contains_concat_proof() {
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);

    let boundary_result = |suffix: &str| {
        let solver = z3::Solver::new(&ctx);
        let user = Z3String::new_const(&ctx, "user_id");
        let (user_has_no_parent_ref, user_lemmas) =
            parse_constraint_to_z3_string_with_lemmas(&ctx, "not_contains(user_id, \"..\")", &user)
                .expect("not_contains should parse");
        solver.assert(&user_has_no_parent_ref);
        for lemma in &user_lemmas {
            solver.assert(lemma);
        }

        let prefix = Z3String::from_str(&ctx, "/tmp/").unwrap();
        let suffix = Z3String::from_str(&ctx, suffix).unwrap();
        let path = Z3String::concat(&ctx, &[&prefix, &user, &suffix]);
        let (path_has_no_parent_ref, path_lemmas) =
            parse_constraint_to_z3_string_with_lemmas(&ctx, "not_contains(path, \"..\")", &path)
                .expect("not_contains should parse");
        solver.assert(&path_has_no_parent_ref.not());
        for lemma in &path_lemmas {
            solver.assert(lemma);
        }
        solver.check()
    };

    assert_eq!(boundary_result("/log.txt"), z3::SatResult::Unsat);
    assert_eq!(boundary_result(".log"), z3::SatResult::Sat);
}

#[test]
fn test_z3_literal_contains_is_exact_and_handles_empty_needle() {
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);
    let value = Z3String::new_const(&ctx, "value");
    solver.assert(&value._eq(&Z3String::from_str(&ctx, "axb").unwrap()));

    let dotted = parse_constraint_to_z3_string(&ctx, "contains(value, \"a.b\")", &value)
        .expect("contains should parse");
    solver.assert(&dotted);
    assert_eq!(solver.check(), z3::SatResult::Unsat);

    let solver = z3::Solver::new(&ctx);
    let any = Z3String::new_const(&ctx, "any");
    let no_empty = parse_constraint_to_z3_string(&ctx, "not_contains(any, \"\")", &any)
        .expect("not_contains should parse");
    solver.assert(&no_empty);
    assert_eq!(solver.check(), z3::SatResult::Unsat);
}

#[test]
fn test_constant_constraints_decode_cr_and_nul_escapes_exactly() {
    assert!(!check_constant_constraint(
        "x\ry",
        "not_contains(path, \"\\r\")",
        &["path"]
    ));
    assert!(check_constant_constraint(
        "x\\ry",
        "not_contains(path, \"\\r\")",
        &["path"]
    ));
    assert!(check_constant_constraint(
        "x\0y",
        "not_contains(key, \"\\0\")",
        &["key"]
    ));
    for constraint in [
        "contains(key, \"\\0\")",
        "starts_with(key, \"\\0\")",
        "ends_with(key, \"\\0\")",
    ] {
        assert!(!check_constant_constraint("\0", constraint, &["key"]));
    }
    assert!(!check_constant_constraint(
        "a\\qb",
        "contains(path, \"a\\qb\")",
        &["path"]
    ));
}

#[test]
fn test_z3_constraints_decode_cr_and_handle_nul_domain_exactly() {
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);

    let value = Z3String::new_const(&ctx, "cr_value");
    let no_cr = parse_constraint_to_z3_string(&ctx, "not_contains(cr_value, \"\\r\")", &value)
        .expect("CR constraint should decode and parse");

    let solver = z3::Solver::new(&ctx);
    solver.assert(&value._eq(&Z3String::from_str(&ctx, "x\ry").unwrap()));
    solver.assert(&no_cr);
    assert_eq!(solver.check(), z3::SatResult::Unsat);

    let solver = z3::Solver::new(&ctx);
    solver.assert(&value._eq(&Z3String::from_str(&ctx, "x\\ry").unwrap()));
    solver.assert(&no_cr);
    assert_eq!(solver.check(), z3::SatResult::Sat);

    let path = Z3String::new_const(&ctx, "nul_path");
    let no_nul = parse_constraint_to_z3_string(&ctx, "not_contains(nul_path, \"\\0\")", &path)
        .expect("not_contains NUL is exact for the NUL-free Str domain");
    let solver = z3::Solver::new(&ctx);
    solver.assert(&no_nul.not());
    assert_eq!(solver.check(), z3::SatResult::Unsat);

    for constraint in [
        "contains(nul_path, \"\\0\")",
        "starts_with(nul_path, \"\\0\")",
        "ends_with(nul_path, \"\\0\")",
    ] {
        let positive_nul = parse_constraint_to_z3_string(&ctx, constraint, &path)
            .expect("positive NUL pattern is exact false in the NUL-free effect domain");
        let solver = z3::Solver::new(&ctx);
        solver.assert(&positive_nul);
        assert_eq!(solver.check(), z3::SatResult::Unsat);
    }

    assert!(
        parse_constraint_to_z3_string(&ctx, "contains(nul_path, \"a\\qb\")", &path).is_none(),
        "unknown escapes must fail closed rather than becoming literal text"
    );
}

#[test]
fn test_z3_literal_contains_unicode_newline_and_nul_handling() {
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);

    let solver = z3::Solver::new(&ctx);
    let value = Z3String::new_const(&ctx, "unicode_value");
    solver.assert(&value._eq(&Z3String::from_str(&ctx, "xx日本語yy").unwrap()));
    let exact_unicode =
        parse_constraint_to_z3_string(&ctx, "contains(unicode_value, \"日本語\")", &value)
            .expect("unicode contains should parse");
    solver.assert(&exact_unicode);
    assert_eq!(solver.check(), z3::SatResult::Sat);

    let solver = z3::Solver::new(&ctx);
    solver.assert(&value._eq(&Z3String::from_str(&ctx, "xx日本語yy").unwrap()));
    let wrong_unicode =
        parse_constraint_to_z3_string(&ctx, "contains(unicode_value, \"日木語\")", &value)
            .expect("unicode contains should parse");
    solver.assert(&wrong_unicode);
    assert_eq!(solver.check(), z3::SatResult::Unsat);

    let solver = z3::Solver::new(&ctx);
    let newline_value = Z3String::new_const(&ctx, "newline_value");
    solver.assert(&newline_value._eq(&Z3String::from_str(&ctx, "a\nb").unwrap()));
    let exact_newline =
        parse_constraint_to_z3_string(&ctx, "contains(newline_value, \"a\nb\")", &newline_value)
            .expect("newline contains should parse");
    solver.assert(&exact_newline);
    assert_eq!(solver.check(), z3::SatResult::Sat);

    let nul_constraint = format!("not_contains(path, \"{}\")", '\0');
    let path = Z3String::new_const(&ctx, "path");
    let no_nul = parse_constraint_to_z3_string(&ctx, &nul_constraint, &path)
        .expect("actual NUL must not reach Regexp::literal");
    let solver = z3::Solver::new(&ctx);
    solver.assert(&no_nul.not());
    assert_eq!(solver.check(), z3::SatResult::Unsat);
}

#[test]
fn test_z3_string_parse_constraint_matches_reglan() {
    // P10-B: matches() compiles the literal pattern to Z3 RegLan
    // (str.in_re). A satisfiable/unsatisfiable check on the emitted
    // constraint must agree with Rust regex::is_match.
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);
    let param = Z3String::new_const(&ctx, "path");

    let constraint =
        parse_constraint_to_z3_string(&ctx, "matches(path, \"^/tmp/[a-z]+/.*\")", &param)
            .expect("compilable pattern should lower to str.in_re");
    solver.assert(&constraint);

    // A string that satisfies the pattern exists …
    solver.assert(&param._eq(&Z3String::from_str(&ctx, "/tmp/data/file.txt").unwrap()));
    assert_eq!(solver.check(), z3::SatResult::Sat);

    // … and a non-matching string violates it (substring semantics).
    solver.push();
    solver.assert(&param._eq(&Z3String::from_str(&ctx, "/etc/passwd").unwrap()));
    assert_eq!(solver.check(), z3::SatResult::Unsat);
    solver.pop(1);

    // `.*needle.*` is in-fragment too — every literal/metachar compiles.
    let approx = parse_constraint_to_z3_string(&ctx, "matches(path, \".*needle.*\")", &param);
    assert!(approx.is_some(), "substring pattern compiles to str.in_re");

    // Uncompilable constructs fall through to the legacy approximation arms,
    // which only fire on `^….*` / `.*…$` / `.*….*` shapes with a literal
    // core — a lookahead or interior anchor reaches no arm → None
    // (constraint unenforceable at the Z3 level, constant path still
    // Rust-checked).
    let unsupported = parse_constraint_to_z3_string(&ctx, "matches(path, \"a(?=b)\")", &param);
    assert!(
        unsupported.is_none(),
        "lookahead stays outside the fragment"
    );
    let interior = parse_constraint_to_z3_string(&ctx, "matches(path, \"^a$b\")", &param);
    assert!(
        interior.is_none(),
        "interior anchor: no arm, no compile → None"
    );
}

#[test]
fn test_z3_string_constraint_satisfiability() {
    // Test that Z3 String Sort constraints are satisfiable/unsatisfiable as expected
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);

    // Create a Z3 String variable
    let path = Z3String::new_const(&ctx, "path");

    // Assert: path starts with "/tmp/"
    let prefix = Z3String::from_str(&ctx, "/tmp/").unwrap();
    solver.assert(&prefix.prefix(&path));

    // Should be satisfiable (there exist strings starting with /tmp/)
    assert_eq!(solver.check(), z3::SatResult::Sat);

    // Now also assert: path starts with "/etc/"
    let prefix2 = Z3String::from_str(&ctx, "/etc/").unwrap();
    solver.assert(&prefix2.prefix(&path));

    // Should be unsatisfiable (can't start with both /tmp/ and /etc/)
    assert_eq!(solver.check(), z3::SatResult::Unsat);
}

#[test]
fn test_contains_constraint() {
    // Test contains constraint with Z3 String Sort
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);

    let path = Z3String::new_const(&ctx, "path");

    // Assert: path contains ".."
    let substr = Z3String::from_str(&ctx, "..").unwrap();
    let contains_dotdot = path.contains(&substr);
    // Assert NOT contains ".." (path traversal prevention)
    solver.assert(&contains_dotdot.not());

    // Also assert path starts with "/tmp/"
    let prefix = Z3String::from_str(&ctx, "/tmp/").unwrap();
    solver.assert(&prefix.prefix(&path));

    // Should be satisfiable: "/tmp/safe.txt" satisfies both
    assert_eq!(solver.check(), z3::SatResult::Sat);
}

#[test]
fn test_z3_string_performance() {
    // Test that String Sort constraint solving completes within reasonable time
    let start = std::time::Instant::now();

    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);

    // Create multiple string variables with constraints
    for i in 0..10 {
        let name = format!("path_{}", i);
        let var = Z3String::new_const(&ctx, name.as_str());
        let prefix = Z3String::from_str(&ctx, "/tmp/").unwrap();
        solver.assert(&prefix.prefix(&var));
    }

    let result = solver.check();
    let elapsed = start.elapsed();

    assert_eq!(result, z3::SatResult::Sat);
    // Should solve within 500ms even with 10 string constraints
    assert!(
        elapsed.as_millis() < 500,
        "String Sort constraint solving took {}ms, expected < 500ms",
        elapsed.as_millis()
    );
}

// =========================================================================
// Compound && constraint tests
// =========================================================================

#[test]
fn test_check_constant_constraint_compound() {
    // Compound constraint: starts_with AND not_contains
    assert!(check_constant_constraint(
        "/tmp/data.txt",
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        &["path"]
    ));
    // Path traversal should fail
    assert!(!check_constant_constraint(
        "/tmp/../etc/passwd",
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        &["path"]
    ));
    // Wrong prefix should fail
    assert!(!check_constant_constraint(
        "/etc/passwd",
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        &["path"]
    ));
}

#[test]
fn test_evaluate_string_constraint_compound() {
    assert!(evaluate_string_constraint(
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        "path",
        "/tmp/safe.txt"
    ));
    assert!(!evaluate_string_constraint(
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        "path",
        "/tmp/../etc/passwd"
    ));
}

#[test]
fn test_z3_compound_constraint_parse() {
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let param = Z3String::new_const(&ctx, "path");

    // Compound constraint should parse successfully
    let result = parse_constraint_to_z3_string(
        &ctx,
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        &param,
    );
    assert!(result.is_some(), "compound constraint should parse");

    // Compound with unknown sub-constraint should fail (fail-closed)
    let result2 = parse_constraint_to_z3_string(
        &ctx,
        "starts_with(path, \"/tmp/\") && unknown_check(path, \"x\")",
        &param,
    );
    assert!(
        result2.is_none(),
        "compound with unknown sub-constraint should return None"
    );
}

// =========================================================================
// Plan 20: Temporal Effect Z3 Integration — Tests
// =========================================================================

#[test]
fn test_encode_effect_state_basic() {
    use crate::mir_analysis::EffectStateMachine;

    let sm = EffectStateMachine {
        effect_name: "FileIO".to_string(),
        states: vec![
            "Open".to_string(),
            "Reading".to_string(),
            "Closed".to_string(),
        ],
        transitions: std::collections::HashMap::new(),
        initial_state: "Closed".to_string(),
    };

    assert_eq!(encode_effect_state(&sm, "Open"), 0);
    assert_eq!(encode_effect_state(&sm, "Reading"), 1);
    assert_eq!(encode_effect_state(&sm, "Closed"), 2);
    assert_eq!(encode_effect_state(&sm, "Unknown"), -1);
}

#[test]
fn test_z3_conflicting_state_unsat() {
    // Two different states at the same merge point should be UNSAT.
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);

    let state_var = Int::new_const(&ctx, "__effect_state_FileIO_3");

    // Branch A says state = 0 (Open)
    solver.assert(&state_var._eq(&Int::from_i64(&ctx, 0)));
    // Branch B says state = 2 (Closed)
    solver.assert(&state_var._eq(&Int::from_i64(&ctx, 2)));
    // Valid range: 0..3
    solver.assert(&state_var.ge(&Int::from_i64(&ctx, 0)));
    solver.assert(&state_var.lt(&Int::from_i64(&ctx, 3)));

    assert_eq!(
        solver.check(),
        z3::SatResult::Unsat,
        "Different states at merge point should be UNSAT"
    );
}

#[test]
fn test_z3_conflicting_state_sat_same() {
    // Same state from both branches should be SAT.
    let cfg = z3::Config::new();
    let ctx = z3::Context::new(&cfg);
    let solver = z3::Solver::new(&ctx);

    let state_var = Int::new_const(&ctx, "__effect_state_FileIO_3");

    // Both branches say state = 1 (Reading)
    solver.assert(&state_var._eq(&Int::from_i64(&ctx, 1)));
    solver.assert(&state_var._eq(&Int::from_i64(&ctx, 1)));
    solver.assert(&state_var.ge(&Int::from_i64(&ctx, 0)));
    solver.assert(&state_var.lt(&Int::from_i64(&ctx, 3)));

    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "Same state from both branches should be SAT"
    );
}

// ---- split_compound_constraint tests ----

#[test]
fn test_split_compound_simple_and() {
    let parts = split_compound_constraint("a >= 0 && a <= 120");
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], "a >= 0");
    assert_eq!(parts[1], "a <= 120");
}

#[test]
fn test_split_compound_with_nested_parens() {
    let parts = split_compound_constraint("(a > 0 && a < 10) && b > 0");
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], "(a > 0 && a < 10)");
    assert_eq!(parts[1], "b > 0");
}

#[test]
fn test_split_compound_with_quoted_strings() {
    let parts =
        split_compound_constraint("starts_with(path, \"/tmp/\") && not_contains(path, \"..\")");
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], "starts_with(path, \"/tmp/\")");
    assert_eq!(parts[1], "not_contains(path, \"..\")");
}

#[test]
fn test_split_compound_single() {
    let parts = split_compound_constraint("x > 0");
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0], "x > 0");
}

#[test]
fn test_split_compound_quoted_ampersand() {
    let parts = split_compound_constraint("contains(s, \"a && b\") && x > 0");
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], "contains(s, \"a && b\")");
    assert_eq!(parts[1], "x > 0");
}

// ---- evaluate_sub_constraint tests ----

#[test]
fn test_evaluate_sub_constraint_starts_with_satisfied() {
    assert!(evaluate_sub_constraint(
        "starts_with(path, \"/tmp/\")",
        "/tmp/../etc/passwd"
    ));
}

#[test]
fn test_evaluate_sub_constraint_not_contains_violated() {
    assert!(!evaluate_sub_constraint(
        "not_contains(path, \"..\")",
        "/tmp/../etc/passwd"
    ));
}

#[test]
fn test_evaluate_sub_constraint_numeric_comparison() {
    assert!(evaluate_sub_constraint("v >= 0", "5"));
    assert!(!evaluate_sub_constraint("v >= 0", "-1"));
    assert!(evaluate_sub_constraint("v <= 120", "100"));
    assert!(!evaluate_sub_constraint("v <= 120", "150"));
}

// ---- compound constraint_to_natural_language tests ----

#[test]
fn test_constraint_to_natural_language_compound() {
    let result = constraint_to_natural_language(
        "path",
        "SafePath",
        "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")",
        "/etc/passwd",
    );
    assert!(result.contains("[1/2]"));
    assert!(result.contains("[2/2]"));
    assert!(result.contains("AND"));
}

// ---- build_semantic_feedback with sub_constraints test ----

#[test]
fn test_build_semantic_feedback_sub_constraints() {
    use crate::parser::ast::Span;
    let mappings = vec![ConstraintMapping {
        param_name: "path".to_string(),
        type_name: Some("SafePath".to_string()),
        base_type: "Str".to_string(),
        predicate_raw: "starts_with(path, \"/tmp/\") && not_contains(path, \"..\")".to_string(),
        span: Span::default(),
    }];
    let ce = serde_json::json!({
        "path": "/tmp/../etc/passwd"
    });
    let dummy_atom = crate::parser::ast::Atom {
        name: "test_atom".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: String::new(),
        forall_constraints: vec![],
        ensures: String::new(),
        body_expr: String::new(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: crate::parser::ast::TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    let feedback = build_semantic_feedback(
        &mappings,
        Some(&ce),
        &dummy_atom,
        "precondition_violated",
        None,
    )
    .unwrap();
    let vc_arr = feedback["violated_constraints"].as_array().unwrap();
    assert!(!vc_arr.is_empty());
    let vc = &vc_arr[0];
    assert!(vc.get("sub_constraints").is_some());
    let subs = vc["sub_constraints"].as_array().unwrap();
    assert_eq!(subs.len(), 2);
    assert_eq!(subs[0]["satisfied"], true);
    assert_eq!(subs[1]["satisfied"], false);
}

#[test]
fn test_build_loss_vector_returns_p9e_json_structure() {
    let mut atom = test_atom(
        "withdraw",
        vec![test_param("from", Some("i64"))],
        "true",
        "from_after == from - amount",
        "from + amount",
        Some("i64"),
    );
    atom.span = Span {
        file: "vault.mu".to_string(),
        line: 12,
        col: 1,
        len: 8,
    };
    let counterexample = json!({
        "from": 100,
        "to": 0,
        "amount": -50,
        "from_after": 150
    });

    let loss_vector = build_loss_vector(
        &atom,
        FAILURE_POSTCONDITION_VIOLATED,
        Some(&counterexample),
        &atom.span,
    );

    assert_eq!(loss_vector["status"], "verification_failed");
    assert_eq!(loss_vector["error_type"], FAILURE_POSTCONDITION_VIOLATED);
    assert_eq!(loss_vector["location"]["file"], "vault.mu");
    assert_eq!(loss_vector["location"]["line"], 12);
    assert_eq!(
        loss_vector["reconstruction_loss"]["violated_property"],
        "from_after == from - amount"
    );
    assert_eq!(
        loss_vector["reconstruction_loss"]["counter_example"]["amount"],
        -50
    );
    assert!(loss_vector["feedback_instruction"]
        .as_str()
        .unwrap()
        .contains("ensures"));
}

#[test]
fn test_build_loss_vector_enhances_feedback_for_self_correction() {
    let mut atom = test_atom(
        "withdraw",
        vec![test_param("amount", Some("i64"))],
        "true",
        "result >= 0",
        "amount",
        Some("i64"),
    );
    atom.span = Span {
        file: "vault.mu".to_string(),
        line: 12,
        col: 1,
        len: 8,
    };
    let counterexample = json!({"amount": -1});

    std::env::set_var(ENABLE_SELF_CORRECTION_ENV, "1");
    let loss_vector = build_loss_vector(
        &atom,
        FAILURE_POSTCONDITION_VIOLATED,
        Some(&counterexample),
        &atom.span,
    );
    std::env::remove_var(ENABLE_SELF_CORRECTION_ENV);

    let instruction = loss_vector["feedback_instruction"].as_str().unwrap();
    assert!(instruction.contains("Self-Correction Protocol"));
    assert!(instruction.contains("mumei verify --emit loss-vector"));
    assert!(instruction.contains("result >= 0"));
}

#[test]
fn test_is_reconstruction_loss_empty_detects_zero_loss_vector() {
    let empty = json!({
        "status": "verification_failed",
        "reconstruction_loss": {
            "violated_property": "result > 0",
            "counter_example": {}
        }
    });
    assert!(is_reconstruction_loss_empty(&empty));

    let non_empty = json!({
        "status": "verification_failed",
        "reconstruction_loss": {
            "violated_property": "result > 0",
            "counter_example": {"x": -1}
        }
    });
    assert!(!is_reconstruction_loss_empty(&non_empty));
}

#[test]
fn test_module_verification_report_serializes_loss_vector() {
    let loss_vector = json!({
        "status": "verification_failed",
        "error_type": FAILURE_POSTCONDITION_VIOLATED,
        "location": {"file": "main.mm", "line": 7},
        "reconstruction_loss": {
            "violated_property": "result > 10",
            "counter_example": {"x": 5}
        },
        "feedback_instruction": "Repair ensures."
    });
    let report = ModuleVerificationReport {
        cross_spec: None,
        decidable_fragment: None,
        loss_vector: Some(loss_vector.clone()),
    };

    let encoded = serde_json::to_value(report).expect("serialize module report");

    assert_eq!(encoded["loss_vector"], loss_vector);
}

// ---- build_contextual_suggestion tests ----

#[test]
fn test_contextual_suggestion_precondition_with_zero_counterexample() {
    let ce = json!({"b": "0"});
    let result = build_contextual_suggestion(FAILURE_PRECONDITION_VIOLATED, Some(&ce), None);
    assert!(
        result.contains("b != 0"),
        "should suggest b != 0 guard: {}",
        result
    );
    assert!(
        result.contains("requires"),
        "should mention requires: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_precondition_with_violated_constraint() {
    let ce = json!({"b": "0"});
    let unsat_core = json!([{"description": "b != 0"}]);
    let result =
        build_contextual_suggestion(FAILURE_PRECONDITION_VIOLATED, Some(&ce), Some(&unsat_core));
    assert!(
        result.contains("b != 0"),
        "should reference violated constraint: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_postcondition_with_counterexample() {
    let ce = json!({"x": "-1"});
    let result = build_contextual_suggestion(FAILURE_POSTCONDITION_VIOLATED, Some(&ce), None);
    assert!(
        result.contains("x = -1"),
        "should mention x = -1: {}",
        result
    );
    assert!(
        result.contains("ensures"),
        "should mention ensures: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_division_by_zero_with_counterexample() {
    let ce = json!({"divisor": "0"});
    let result = build_contextual_suggestion(FAILURE_DIVISION_BY_ZERO, Some(&ce), None);
    assert!(
        result.contains("divisor != 0"),
        "should suggest divisor != 0: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_invariant_with_unsat_core() {
    let unsat_core = json!([{"description": "i >= 0"}]);
    let result = build_contextual_suggestion(FAILURE_INVARIANT_VIOLATED, None, Some(&unsat_core));
    assert!(
        result.contains("i >= 0"),
        "should reference constraint: {}",
        result
    );
    assert!(
        result.contains("invariant") || result.contains("不変条件"),
        "should mention invariant: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_precondition_with_integer_counterexample() {
    // Regression test: JSON integer values (not strings) must be rendered correctly
    let ce = json!({"b": 0});
    let result = build_contextual_suggestion(FAILURE_PRECONDITION_VIOLATED, Some(&ce), None);
    assert!(
        result.contains("b != 0"),
        "should suggest b != 0 guard: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_postcondition_with_integer_counterexample() {
    // Regression test: JSON integer values in postcondition branch
    let ce = json!({"x": -1});
    let result = build_contextual_suggestion(FAILURE_POSTCONDITION_VIOLATED, Some(&ce), None);
    assert!(
        result.contains("x = -1"),
        "should mention x = -1: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_division_by_zero_with_integer_counterexample() {
    // Regression test: JSON integer values in division-by-zero branch
    let ce = json!({"divisor": 0});
    let result = build_contextual_suggestion(FAILURE_DIVISION_BY_ZERO, Some(&ce), None);
    assert!(
        result.contains("divisor != 0"),
        "should suggest divisor != 0: {}",
        result
    );
}

#[test]
fn test_contextual_suggestion_fallback_no_counterexample() {
    let result = build_contextual_suggestion(FAILURE_PRECONDITION_VIOLATED, None, None);
    // Should fall back to suggestion_for_failure_type
    let fallback = suggestion_for_failure_type(FAILURE_PRECONDITION_VIOLATED);
    assert_eq!(result, fallback);
}

#[test]
fn test_contextual_suggestion_unknown_failure_type() {
    let result = build_contextual_suggestion("unknown_type", Some(&json!({"x": "1"})), None);
    let fallback = suggestion_for_failure_type("unknown_type");
    assert_eq!(result, fallback);
}

// ---- Subsumption check unit tests ----

#[test]
fn test_subsumption_check_holds_with_requires() {
    // increment: requires x >= 0, ensures result == x + 1
    // contract: ensures result >= 0
    // With requires x >= 0: result == x + 1 ≥ 1 ≥ 0, so subsumption holds.
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "increment".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "x".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "x >= 0".to_string(),
        forall_constraints: vec![],
        ensures: "result == x + 1".to_string(),
        body_expr: "x + 1".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        Some("x >= 0"),
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_ok(),
        "subsumption should hold: x >= 0 ∧ result == x + 1 ⇒ result >= 0"
    );
}

#[test]
fn test_subsumption_check_contract_requires_missing_is_rejected() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let concrete = test_atom(
        "positive",
        vec![test_param("x", Some("i64"))],
        "x >= 0",
        "result >= 0",
        "x",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        None,
        "apply",
        "f",
        &solver,
        &ctx,
    );
    let error = result.expect_err("missing contract requires must fail subsumption");
    assert!(error.to_string().contains("contract requires"));
}

#[test]
fn test_subsumption_check_contract_requires_matches_concrete() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let concrete = test_atom(
        "positive",
        vec![test_param("x", Some("i64"))],
        "x >= 0",
        "result >= 0",
        "x",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        Some("x >= 0"),
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_ok(),
        "matching callback requires should hold: {result:?}"
    );
}

#[test]
fn test_subsumption_check_outer_callee_parameter_is_unconstrained() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let concrete = test_atom(
        "positive",
        vec![test_param("x", Some("i64"))],
        "x >= 0",
        "result >= 0",
        "x",
        Some("i64"),
    );
    let error = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        Some("x >= lo"),
        "apply",
        "f",
        &solver,
        &ctx,
    )
    .expect_err("an unbound outer callee parameter must produce a counterexample");
    let message = error.to_string();
    assert!(
        message.contains("does not imply concrete requires"),
        "expected a SAT requires-subsumption failure, got: {message}"
    );
    assert!(
        !message.contains("could not lower"),
        "unbound outer callee parameter should be unconstrained, not a lowering error: {message}"
    );
}

#[test]
fn test_subsumption_check_stronger_contract_requires_holds() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let concrete = test_atom(
        "positive",
        vec![test_param("x", Some("i64"))],
        "x >= 0",
        "result >= 0",
        "x",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        Some("x >= 1"),
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_ok(),
        "stronger callback contract requires should hold: {result:?}"
    );
}

#[test]
fn test_subsumption_check_crossed_contract_requires_names_fail() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let concrete = test_atom(
        "second",
        vec![test_param("y", Some("i64")), test_param("x", Some("i64"))],
        "x >= 0",
        "result >= 0",
        "0",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        Some("x >= 0"),
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_err(),
        "contract x must refer to the first callback argument in the requires obligation"
    );
}

#[test]
fn test_subsumption_check_bool_param_and_result() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "neg".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "b".to_string(),
            type_name: Some("bool".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: vec![],
        ensures: "result == !b".to_string(),
        body_expr: "!b".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: Some("bool".to_string()),
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result == !x",
        None,
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_ok(),
        "boolean callback parameter/result should lower during subsumption: {result:?}"
    );
}

#[test]
fn test_subsumption_check_call_ref_alias_x() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "identity".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "n".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: vec![],
        ensures: "result == n".to_string(),
        body_expr: "n".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: Some("i64".to_string()),
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result == x",
        None,
        "apply_identity",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_ok(),
        "CallRef alias x should map to the first callback parameter: {result:?}"
    );
}

#[test]
fn test_subsumption_check_call_ref_aliases_do_not_follow_concrete_names() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = test_atom(
        "second",
        vec![test_param("y", Some("i64")), test_param("x", Some("i64"))],
        "true",
        "result == x",
        "x",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result == x",
        None,
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_err(),
        "contract x must mean the first callback argument, not concrete parameter x"
    );
}

#[test]
fn test_subsumption_check_array_length_does_not_alias_caller_symbol() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let caller_len = Int::new_const(&ctx, super::translator::array_len_key("a").as_str());
    solver.assert(&caller_len._eq(&Int::from_i64(&ctx, 0)));
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = test_atom(
        "arr_len",
        vec![test_param("a", Some("[i64]"))],
        "true",
        "result == len(a)",
        "len(a)",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result == 0",
        None,
        "apply_array",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_err(),
        "callback length must not reuse the caller's len_a solver symbol"
    );
}

#[test]
fn test_subsumption_check_array_length_aliases_follow_callback_position() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = test_atom(
        "arr_len",
        vec![test_param("a", Some("[i64]"))],
        "true",
        "result == len(a)",
        "len(a)",
        Some("i64"),
    );
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result == len(x)",
        None,
        "apply_array",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_ok(),
        "contract len(x) should use the first callback array length: {result:?}"
    );
}

#[test]
fn test_subsumption_check_fails_without_requires() {
    // negate: requires x >= 0, ensures result == 0 - x
    // contract: ensures result >= 0
    // Even with requires x >= 0, result == -x ≤ 0 when x > 0, so subsumption fails.
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "negate".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "x".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "x >= 0".to_string(),
        forall_constraints: vec![],
        ensures: "result == 0 - x".to_string(),
        body_expr: "0 - x".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        None,
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_err(),
        "subsumption should fail: x >= 0 ∧ result == -x does NOT imply result >= 0"
    );
}

#[test]
fn test_subsumption_check_crossed_param_names() {
    // Regression test: atom compute(y: i64, x: i64) with ensures: result == y / x
    // Contract: ensures result >= 0
    // Without the alias-collision fix, both "x" and "y" would map to the same
    // Z3 variable, making result == var/var == 1, trivially passing.
    // With the fix, y and x are independent, so y=-1, x=1 → result=-1 is a
    // valid counterexample and subsumption should fail.
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "compute".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![
            Param {
                name: "y".to_string(),
                type_name: Some("i64".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
            Param {
                name: "x".to_string(),
                type_name: Some("i64".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
        ],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "x != 0".to_string(),
        forall_constraints: vec![],
        ensures: "result == y / x".to_string(),
        body_expr: "y / x".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        None,
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_err(),
        "subsumption should fail: y/x can be negative (e.g. y=-1, x=1)"
    );
}

#[test]
fn test_subsumption_check_trivial_contract_ensures_skipped() {
    // If contract_ensures is "true", subsumption is trivially satisfied
    // (the contract requires nothing).
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "something".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "x".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: vec![],
        ensures: "result == x".to_string(),
        body_expr: "x".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    // contract ensures is "true" → trivially satisfied, skip check
    let result =
        check_contract_subsumption(&vc, &concrete, "true", None, "apply", "f", &solver, &ctx);
    assert!(
        result.is_ok(),
        "trivial contract ensures 'true' should be skipped (returns true)"
    );
}

#[test]
fn test_subsumption_check_concrete_true_ensures_fails() {
    // If concrete_atom.ensures is "true" but contract requires "result >= 0",
    // the concrete atom guarantees nothing → subsumption should fail closed.
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: None,
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: None,
        constraint_count: None,
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: None,
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let concrete = Atom {
        name: "no_guarantee".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "x".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: vec![],
        ensures: "true".to_string(),
        body_expr: "x".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::default(),
        effect_pre: std::collections::HashMap::new(),
        effect_post: std::collections::HashMap::new(),
    };
    // concrete ensures is "true" but contract requires "result >= 0"
    // → subsumption should fail because "true" does not imply "result >= 0"
    let result = check_contract_subsumption(
        &vc,
        &concrete,
        "result >= 0",
        None,
        "apply",
        "f",
        &solver,
        &ctx,
    );
    assert!(
        result.is_err(),
        "concrete ensures 'true' cannot imply 'result >= 0' — should return an error"
    );
}

// ---- 3-a: replace_constraint_placeholder tests ----

#[test]
fn test_replace_constraint_placeholder_standalone_v() {
    // "v != 0" → "b != 0" (standalone v is replaced)
    let result = replace_constraint_placeholder("v != 0", "b");
    assert_eq!(result, "b != 0");
}

#[test]
fn test_replace_constraint_placeholder_does_not_corrupt_value() {
    // "value != 0" should NOT become "balue != 0"
    let result = replace_constraint_placeholder("value != 0", "b");
    assert_eq!(result, "value != 0");
}

#[test]
fn test_replace_constraint_placeholder_does_not_corrupt_divisor() {
    // "divisor > v" should replace only standalone v
    let result = replace_constraint_placeholder("divisor > v", "x");
    assert_eq!(result, "divisor > x");
}

#[test]
fn test_replace_constraint_placeholder_multiple_v() {
    // "v > 0 && v < 100" → "param > 0 && param < 100"
    let result = replace_constraint_placeholder("v > 0 && v < 100", "param");
    assert_eq!(result, "param > 0 && param < 100");
}

// ---- 3-b: get_traits_for_method / method_trait_index tests ----

#[test]
fn test_get_traits_for_method_single_trait() {
    let mut env = ModuleEnv::new();
    env.register_trait(&TraitDef {
        name: "Numeric".to_string(),
        methods: vec![TraitMethod {
            name: "div".to_string(),
            param_types: vec!["i64".to_string(), "i64".to_string()],
            return_type: "i64".to_string(),
            param_constraints: vec![None, Some("v != 0".to_string())],
        }],
        laws: vec![],
        span: Span::new("", 0, 0, 0),
    });
    let results = env.get_traits_for_method("div");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, "Numeric");
    assert_eq!(results[0].1.name, "div");
}

#[test]
fn test_get_traits_for_method_multiple_traits_same_method() {
    let mut env = ModuleEnv::new();
    env.register_trait(&TraitDef {
        name: "TraitA".to_string(),
        methods: vec![TraitMethod {
            name: "process".to_string(),
            param_types: vec!["i64".to_string()],
            return_type: "i64".to_string(),
            param_constraints: vec![Some("v > 0".to_string())],
        }],
        laws: vec![],
        span: Span::new("", 0, 0, 0),
    });
    env.register_trait(&TraitDef {
        name: "TraitB".to_string(),
        methods: vec![TraitMethod {
            name: "process".to_string(),
            param_types: vec!["i64".to_string()],
            return_type: "i64".to_string(),
            param_constraints: vec![None],
        }],
        laws: vec![],
        span: Span::new("", 0, 0, 0),
    });
    // Both traits should be returned
    let results = env.get_traits_for_method("process");
    assert_eq!(results.len(), 2);
    let trait_names: Vec<&str> = results.iter().map(|(tn, _)| *tn).collect();
    assert!(trait_names.contains(&"TraitA"));
    assert!(trait_names.contains(&"TraitB"));
}

#[test]
fn test_get_traits_for_method_selects_correct_with_find_impl() {
    let mut env = ModuleEnv::new();
    env.register_trait(&TraitDef {
        name: "TraitA".to_string(),
        methods: vec![TraitMethod {
            name: "process".to_string(),
            param_types: vec!["i64".to_string()],
            return_type: "i64".to_string(),
            param_constraints: vec![Some("v > 0".to_string())],
        }],
        laws: vec![],
        span: Span::new("", 0, 0, 0),
    });
    env.register_trait(&TraitDef {
        name: "TraitB".to_string(),
        methods: vec![TraitMethod {
            name: "process".to_string(),
            param_types: vec!["Str".to_string()],
            return_type: "Str".to_string(),
            param_constraints: vec![None],
        }],
        laws: vec![],
        span: Span::new("", 0, 0, 0),
    });
    // Only TraitA has an impl for i64
    env.register_impl(&ImplDef {
        trait_name: "TraitA".to_string(),
        target_type: "i64".to_string(),
        method_bodies: vec![],
        span: Span::new("", 0, 0, 0),
    });
    let candidates = env.get_traits_for_method("process");
    let matched = candidates
        .iter()
        .find(|(tn, _)| env.find_impl(tn, "i64").is_some());
    assert!(matched.is_some());
    assert_eq!(matched.unwrap().0, "TraitA");
}

// ---- 3-c: infer_requires callee argument substitution tests ----

#[test]
fn test_infer_requires_substitutes_callee_params() {
    use std::collections::HashMap;
    let mut env = ModuleEnv::new();
    // Register callee atom with requires: x > 0
    env.register_atom(&Atom {
        name: "callee".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![Param {
            name: "x".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        }],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "x > 0".to_string(),
        forall_constraints: vec![],
        ensures: "true".to_string(),
        body_expr: "x + 1".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::new("", 0, 0, 0),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    });
    // Caller atom that calls callee(a + b)
    let caller = Atom {
        name: "caller".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![
            Param {
                name: "a".to_string(),
                type_name: Some("i64".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
            Param {
                name: "b".to_string(),
                type_name: Some("i64".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
        ],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: vec![],
        ensures: "true".to_string(),
        body_expr: "callee(a + b)".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        decreases: None,
        span: Span::new("", 0, 0, 0),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    };
    let inferred = infer_requires(&caller, &env);
    // Should contain "(a + b) > 0" not "x > 0"
    assert!(
        inferred
            .iter()
            .any(|r| r.contains("a + b") && r.contains("> 0")),
        "Expected substituted requires with 'a + b', got: {:?}",
        inferred
    );
    assert!(
        !inferred.iter().any(|r| r == "x > 0"),
        "Should not contain raw callee param 'x > 0', got: {:?}",
        inferred
    );
}

fn quantified_needs_atom() -> Atom {
    use std::collections::HashMap;
    Atom {
        name: "needs".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![
            Param {
                name: "arr".to_string(),
                type_name: Some("[i64]".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
            Param {
                name: "n".to_string(),
                type_name: Some("i64".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
        ],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "n >= 0 && true".to_string(),
        decreases: None,
        forall_constraints: vec![Quantifier {
            q_type: QuantifierType::ForAll,
            var: "i".to_string(),
            start: "0".to_string(),
            end: "n".to_string(),
            condition: "arr[i] > 0".to_string(),
        }],
        ensures: "result > 0".to_string(),
        body_expr: "arr[0]".to_string(),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        span: Span::new("", 0, 0, 0),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    }
}

fn caller_calling_needs(arg_scalar: &str, call_args: &str) -> Atom {
    use std::collections::HashMap;
    Atom {
        name: "caller".to_string(),
        type_params: vec![],
        where_bounds: vec![],
        params: vec![
            Param {
                name: "xs".to_string(),
                type_name: Some("[i64]".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
            Param {
                name: arg_scalar.to_string(),
                type_name: Some("i64".to_string()),
                type_ref: None,
                is_ref: false,
                is_ref_mut: false,
                consume: false,
                fn_contract_requires: None,
                fn_contract_ensures: None,
                fn_contract_resources: None,
                fn_contract_termination: None,
            },
        ],
        trace_id: None,
        spec_metadata: std::collections::HashMap::new(),
        clause_labels: Vec::new(),
        clause_modes: Vec::new(),
        covers: Vec::new(),
        requires: "true".to_string(),
        forall_constraints: vec![],
        decreases: None,
        ensures: "true".to_string(),
        body_expr: format!("needs(xs, {call_args})"),
        body_span: None,
        perform_effect_substitutions: Default::default(),
        consumed_params: vec![],
        resources: vec![],
        is_async: false,
        trust_level: TrustLevel::Verified,
        max_unroll: None,
        str_bound: None,
        invariant: None,
        effects: vec![],
        return_type: None,
        span: Span::new("", 0, 0, 0),
        effect_pre: HashMap::new(),
        effect_post: HashMap::new(),
    }
}

#[test]
fn test_infer_requires_alpha_renames_colliding_quantifier_var() {
    let mut env = ModuleEnv::new();
    env.register_atom(&quantified_needs_atom());
    // The caller passes its own `i` as `n`; the callee's bound `i` would be
    // captured by the parameter substitution, so it is alpha-renamed.
    let caller = caller_calling_needs("i", "i");
    let inferred = infer_requires(&caller, &env);
    assert!(
        inferred
            .iter()
            .any(|r| r == "(i >= 0 && true) && (forall(i_q, 0, i, xs[i_q] > 0))"),
        "Expected alpha-renamed quantified obligation, got: {:?}",
        inferred
    );
}

#[test]
fn test_infer_requires_keeps_non_colliding_quantifier_var() {
    let mut env = ModuleEnv::new();
    env.register_atom(&quantified_needs_atom());
    let caller = caller_calling_needs("m", "m");
    let inferred = infer_requires(&caller, &env);
    assert!(
        inferred
            .iter()
            .any(|r| r == "(m >= 0 && true) && (forall(i, 0, m, xs[i] > 0))"),
        "Expected quantified obligation with bound var kept, got: {:?}",
        inferred
    );
}

// ---- expr_to_source_string tests ----

#[test]
fn test_expr_to_source_string_basic() {
    assert_eq!(expr_to_source_string(&Expr::Number(42)), "42");
    assert_eq!(expr_to_source_string(&Expr::Variable("x".to_string())), "x");
    assert_eq!(
        expr_to_source_string(&Expr::BinaryOp(
            Box::new(Expr::Variable("a".to_string())),
            Op::Add,
            Box::new(Expr::Variable("b".to_string())),
        )),
        "(a + b)"
    );
}

// ---- collect_array_accesses tests ----
//
// These tests pin the invariants used by the forall-constraint handler
// when it synthesises Z3 patterns and `len_arr > idx` bounds from the
// body of a `forall(...)` expression extracted out of a `requires` clause.

#[test]
fn test_collect_array_accesses_simple() {
    // forall(i, 0, n, arr[i] >= 0) — body is `arr[i] >= 0`
    let body = Expr::BinaryOp(
        Box::new(Expr::ArrayAccess(
            "arr".to_string(),
            Box::new(Expr::Variable("i".to_string())),
        )),
        Op::Ge,
        Box::new(Expr::Number(0)),
    );
    let accesses = collect_array_accesses(&body);
    assert_eq!(accesses.len(), 1);
    assert_eq!(accesses[0].0, "arr");
    match &accesses[0].1 {
        Expr::Variable(v) => assert_eq!(v, "i"),
        other => panic!("expected Variable(\"i\"), got {:?}", other),
    }
}

#[test]
fn test_collect_array_accesses_pair() {
    // forall(i, 0, n-1, arr[i] <= arr[i + 1])
    let body = Expr::BinaryOp(
        Box::new(Expr::ArrayAccess(
            "arr".to_string(),
            Box::new(Expr::Variable("i".to_string())),
        )),
        Op::Le,
        Box::new(Expr::ArrayAccess(
            "arr".to_string(),
            Box::new(Expr::BinaryOp(
                Box::new(Expr::Variable("i".to_string())),
                Op::Add,
                Box::new(Expr::Number(1)),
            )),
        )),
    );
    let accesses = collect_array_accesses(&body);
    assert_eq!(accesses.len(), 2);
    assert_eq!(accesses[0].0, "arr");
    assert_eq!(accesses[1].0, "arr");
    match &accesses[0].1 {
        Expr::Variable(v) => assert_eq!(v, "i"),
        other => panic!("expected Variable(\"i\"), got {:?}", other),
    }
    match &accesses[1].1 {
        Expr::BinaryOp(_, Op::Add, _) => {}
        other => panic!("expected i + 1 BinaryOp, got {:?}", other),
    }
}

#[test]
fn test_collect_array_accesses_multi_array_names() {
    // forall(i, 0, n, arr[i] == data[i]) — two distinct array names.
    let body = Expr::BinaryOp(
        Box::new(Expr::ArrayAccess(
            "arr".to_string(),
            Box::new(Expr::Variable("i".to_string())),
        )),
        Op::Eq,
        Box::new(Expr::ArrayAccess(
            "data".to_string(),
            Box::new(Expr::Variable("i".to_string())),
        )),
    );
    let accesses = collect_array_accesses(&body);
    assert_eq!(accesses.len(), 2);
    assert_eq!(accesses[0].0, "arr");
    assert_eq!(accesses[1].0, "data");
}

#[test]
fn test_collect_array_accesses_nested_index() {
    // arr[arr[i]] — the outer access must be captured, and the inner
    // nested ArrayAccess inside the index expression must also surface.
    let body = Expr::ArrayAccess(
        "arr".to_string(),
        Box::new(Expr::ArrayAccess(
            "arr".to_string(),
            Box::new(Expr::Variable("i".to_string())),
        )),
    );
    let accesses = collect_array_accesses(&body);
    assert_eq!(accesses.len(), 2);
    assert_eq!(accesses[0].0, "arr");
    assert_eq!(accesses[1].0, "arr");
}

#[test]
fn test_collect_array_accesses_recurses_into_while_body() {
    let while_stmt = crate::parser::Stmt::While {
        cond: Box::new(Expr::Variable("cond".to_string())),
        invariant: Box::new(Expr::Variable("invariant".to_string())),
        decreases: None,
        body: Box::new(crate::parser::Stmt::Block(
            vec![crate::parser::Stmt::Expr(
                Expr::ArrayAccess("arr".to_string(), Box::new(Expr::Variable("i".to_string()))),
                Span::default(),
            )],
            Span::default(),
        )),
        span: Span::default(),
    };

    let mut accesses = Vec::new();
    collect_array_accesses_in_stmt(&while_stmt, &mut accesses);

    assert_eq!(accesses.len(), 1);
    assert_eq!(accesses[0].0, "arr");
    match &accesses[0].1 {
        Expr::Variable(v) => assert_eq!(v, "i"),
        other => panic!("expected Variable(\"i\"), got {:?}", other),
    }
}

#[test]
fn test_collect_array_accesses_none() {
    // No array access at all → empty
    let body = Expr::BinaryOp(
        Box::new(Expr::Variable("n".to_string())),
        Op::Ge,
        Box::new(Expr::Number(0)),
    );
    let accesses = collect_array_accesses(&body);
    assert!(accesses.is_empty());
}

// ---- Variable("true") / Variable("false") as Z3 Bool ----
//
// strip_quantifiers replaces `forall(...)` with the literal token `true`
// when extracting forall constraints from a `requires` clause. Without
// Bool sort for Variable("true")/("false"), the remaining `... && true`
// fails to typecheck as a Z3 Bool and the atom can't be verified.

#[test]
fn test_expr_to_z3_true_false_are_bool() {
    use z3::{Config, Context, Solver};

    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let linearity_ctx_cell = std::cell::RefCell::new(LinearityCtx::new());
    let effect_ctx_cell = std::cell::RefCell::new(EffectCtx::new(std::collections::HashSet::new()));
    let constraint_count_cell = std::cell::Cell::new(0usize);
    let has_string_constraints_cell = std::cell::Cell::new(false);
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: Some(&linearity_ctx_cell),
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: Some(&effect_ctx_cell),
        constraint_count: Some(&constraint_count_cell),
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: Some(&has_string_constraints_cell),
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let mut env: Env = HashMap::new();

    // Variable("true") → Bool, And'able with another Bool
    let true_expr = Expr::Variable("true".to_string());
    let true_z3 = expr_to_z3(&vc, &true_expr, &mut env, Some(&solver)).unwrap();
    assert!(
        true_z3.as_bool().is_some(),
        "Variable(\"true\") must yield Bool sort"
    );

    let false_expr = Expr::Variable("false".to_string());
    let false_z3 = expr_to_z3(&vc, &false_expr, &mut env, Some(&solver)).unwrap();
    assert!(
        false_z3.as_bool().is_some(),
        "Variable(\"false\") must yield Bool sort"
    );

    // `x > 0 && true` — mirrors the shape of `strip_quantifiers`-processed requires.
    let composite = Expr::BinaryOp(
        Box::new(Expr::BinaryOp(
            Box::new(Expr::Variable("x".to_string())),
            Op::Gt,
            Box::new(Expr::Number(0)),
        )),
        Op::And,
        Box::new(Expr::Variable("true".to_string())),
    );
    let composite_z3 = expr_to_z3(&vc, &composite, &mut env, Some(&solver))
        .expect("composite `>  && true` must parse when Variable(true) is Bool");
    assert!(composite_z3.as_bool().is_some());
}

#[test]
fn test_expr_to_z3_pow_constant_folds_full_precision() {
    use crate::parser::parse_expression;
    use z3::{Config, Context, Solver};

    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let linearity_ctx_cell = std::cell::RefCell::new(LinearityCtx::new());
    let effect_ctx_cell = std::cell::RefCell::new(EffectCtx::new(std::collections::HashSet::new()));
    let constraint_count_cell = std::cell::Cell::new(0usize);
    let has_string_constraints_cell = std::cell::Cell::new(false);
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: Some(&linearity_ctx_cell),
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: Some(&effect_ctx_cell),
        constraint_count: Some(&constraint_count_cell),
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: Some(&has_string_constraints_cell),
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let mut env: Env = HashMap::new();

    let folded_64 = expr_to_z3(
        &vc,
        &parse_expression("2 ** 64 - 1"),
        &mut env,
        Some(&solver),
    )
    .expect("2**64-1 should fold");
    assert_eq!(folded_64.to_string(), "18446744073709551615");

    let folded_256 = expr_to_z3(
        &vc,
        &parse_expression("2 ** 256 - 1"),
        &mut env,
        Some(&solver),
    )
    .expect("2**256-1 should fold");
    assert_eq!(
        folded_256.to_string(),
        "115792089237316195423570985008687907853269984665640564039457584007913129639935"
    );
}

#[test]
fn test_tuple_result_indexing_uses_typed_components() {
    use crate::parser::parse_expression;
    use crate::verification::spec_validation::is_unsupported_clause_error;
    use z3::{Config, Context, Solver};

    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let linearity_ctx_cell = std::cell::RefCell::new(LinearityCtx::new());
    let effect_ctx_cell = std::cell::RefCell::new(EffectCtx::new(std::collections::HashSet::new()));
    let constraint_count_cell = std::cell::Cell::new(0usize);
    let has_string_constraints_cell = std::cell::Cell::new(false);
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: Some(&linearity_ctx_cell),
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: Some(&effect_ctx_cell),
        constraint_count: Some(&constraint_count_cell),
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: Some(&has_string_constraints_cell),
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let mut env: Env = HashMap::new();
    seed_tuple_result_components(&vc, &mut env, "result", Some("(u64, bool)"));

    let bool_clause = expr_to_z3(
        &vc,
        &parse_expression("result[1] == false"),
        &mut env,
        Some(&solver),
    )
    .expect("bool tuple component should lower")
    .as_bool()
    .expect("tuple component comparison should be boolean");
    solver.assert(&bool_clause);
    assert_eq!(solver.check(), SatResult::Sat);

    let first = expr_to_z3(
        &vc,
        &parse_expression("result[0] == 7"),
        &mut env,
        Some(&solver),
    )
    .expect("integer tuple component should lower")
    .as_bool()
    .expect("tuple component comparison should be boolean");
    let conflicting = expr_to_z3(
        &vc,
        &parse_expression("result[0] == 8"),
        &mut env,
        Some(&solver),
    )
    .expect("integer tuple component should lower")
    .as_bool()
    .expect("tuple component comparison should be boolean");
    solver.assert(&first);
    solver.assert(&conflicting);
    assert_eq!(solver.check(), SatResult::Unsat);

    let out_of_range = expr_to_z3(&vc, &parse_expression("result[2] == 0"), &mut env, None)
        .expect_err("out-of-range tuple index should be unsupported");
    assert!(is_unsupported_clause_error(&out_of_range));

    let symbolic = expr_to_z3(&vc, &parse_expression("result[x] == 0"), &mut env, None)
        .expect_err("symbolic tuple index should be unsupported");
    assert!(is_unsupported_clause_error(&symbolic));

    let bare_result = expr_to_z3(&vc, &parse_expression("result == 0"), &mut env, None)
        .expect_err("bare tuple result should be unsupported");
    assert!(is_unsupported_clause_error(&bare_result));

    let dot_bool_clause = expr_to_z3(
        &vc,
        &parse_expression("result._1 == false"),
        &mut env,
        Some(&solver),
    )
    .expect("bool tuple component dot access should lower")
    .as_bool()
    .expect("dot tuple component comparison should be boolean");
    assert!(dot_bool_clause.to_string().contains("false"));

    let dot_solver = Solver::new(&ctx);
    let dot_first = expr_to_z3(
        &vc,
        &parse_expression("result._0 == 7"),
        &mut env,
        Some(&dot_solver),
    )
    .expect("integer tuple component dot access should lower")
    .as_bool()
    .expect("dot tuple component comparison should be boolean");
    let dot_conflicting = expr_to_z3(
        &vc,
        &parse_expression("result._0 == 8"),
        &mut env,
        Some(&dot_solver),
    )
    .expect("integer tuple component dot access should lower")
    .as_bool()
    .expect("dot tuple component comparison should be boolean");
    dot_solver.assert(&dot_first);
    dot_solver.assert(&dot_conflicting);
    assert_eq!(dot_solver.check(), SatResult::Unsat);

    let dot_out_of_range = expr_to_z3(&vc, &parse_expression("result._9 == 0"), &mut env, None)
        .expect_err("out-of-range tuple dot index should be unsupported");
    assert!(is_unsupported_clause_error(&dot_out_of_range));

    let mut plain_struct_env: Env = HashMap::new();
    let struct_field = Int::new_const(&ctx, "__struct_result_field");
    plain_struct_env.insert("__struct_result_field".to_string(), struct_field.into());
    let plain_struct_access = expr_to_z3(
        &vc,
        &parse_expression("result.field == 7"),
        &mut plain_struct_env,
        None,
    )
    .expect("non-tuple struct field access should retain existing semantics")
    .as_bool()
    .expect("struct field comparison should be boolean");
    assert!(plain_struct_access
        .to_string()
        .contains("__struct_result_field"));

    let mut plain_env: Env = HashMap::new();
    let plain_array_access = expr_to_z3(
        &vc,
        &parse_expression("result[0] == 7"),
        &mut plain_env,
        None,
    )
    .expect("non-tuple result indexing should retain array semantics")
    .as_bool()
    .expect("generic array comparison should be boolean");
    assert!(plain_array_access.to_string().contains("result"));
}

#[test]
fn test_chained_comparison_normalizes_before_lowering() {
    use crate::parser::expr::normalize_comparison_chains;
    use crate::parser::parse_expression;
    use z3::{Config, Context, Solver};

    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let module_env = ModuleEnv::new();
    let linearity_ctx_cell = std::cell::RefCell::new(LinearityCtx::new());
    let effect_ctx_cell = std::cell::RefCell::new(EffectCtx::new(std::collections::HashSet::new()));
    let constraint_count_cell = std::cell::Cell::new(0usize);
    let has_string_constraints_cell = std::cell::Cell::new(false);
    let vc = VCtx {
        ctx: &ctx,
        module_env: &module_env,
        current_atom: None,
        linearity_ctx: Some(&linearity_ctx_cell),
        inferred_invariants: None,
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: Some(&effect_ctx_cell),
        constraint_count: Some(&constraint_count_cell),
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: Some(&has_string_constraints_cell),
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: None,
        ieee754_f64: false,
        bitvec_i64: false,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: Default::default(),
        local_lambdas: Default::default(),
        callback_bindings: Default::default(),
        call_result_lens: Default::default(),
        call_result_fields: Default::default(),
        contracts_in_instantiation: Default::default(),
        instantiation_params: Default::default(),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global: false,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    let mut env: Env = HashMap::new();

    let sat = expr_to_z3(
        &vc,
        &normalize_comparison_chains(parse_expression("0 <= 3 <= 5")),
        &mut env,
        Some(&solver),
    )
    .expect("satisfiable chain should lower")
    .as_bool()
    .expect("chain should lower to bool");
    solver.assert(&sat);
    assert_eq!(solver.check(), SatResult::Sat);

    let unsat = expr_to_z3(
        &vc,
        &normalize_comparison_chains(parse_expression("0 <= 6 <= 5")),
        &mut env,
        Some(&solver),
    )
    .expect("refutable chain should lower")
    .as_bool()
    .expect("chain should lower to bool");
    solver.assert(&unsat);
    assert_eq!(solver.check(), SatResult::Unsat);
}

// ---- forall-over-arr + E-matching pattern end-to-end ----
//
// Exercises the full forall_constraints path by asserting
// `forall i ∈ [0, n). arr[i] ≥ 0` and checking that Z3 can then discharge
// the same claim as an ensures — this used to fail prior to the
// pattern-based instantiation hint and `len_arr > idx` bound.

#[test]
fn test_forall_arr_transfers_between_requires_and_ensures() {
    use z3::ast::Ast;
    use z3::{Config, Context, SatResult, Solver};

    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    let int_sort = z3::Sort::int(&ctx);
    let arr = Array::new_const(&ctx, "arr", &int_sort, &int_sort);

    let n = Int::new_const(&ctx, "n");
    let i = Int::new_const(&ctx, "i");
    let zero = Int::from_i64(&ctx, 0);

    // Requires forall with an explicit E-matching pattern on arr[i].
    let range_req = Bool::and(&ctx, &[&i.ge(&zero), &i.lt(&n)]);
    let ai = arr.select(&i).as_int().unwrap();
    let body_req = range_req.implies(&ai.ge(&zero));
    let pattern_ast = arr.select(&i);
    let pattern_refs: Vec<&dyn Ast> = vec![&pattern_ast as &dyn Ast];
    let pattern = z3::Pattern::new(&ctx, &pattern_refs);
    let req_forall = z3::ast::forall_const(&ctx, &[&i], &[&pattern], &body_req);
    solver.assert(&n.ge(&zero));
    solver.assert(&req_forall);

    // Ensures: same forall ⇒ must be provable (negation unsat).
    let body_ens = range_req.implies(&ai.ge(&zero));
    let ens_forall = z3::ast::forall_const(&ctx, &[&i], &[&pattern], &body_ens);
    solver.push();
    solver.assert(&ens_forall.not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "requires forall should discharge equivalent ensures forall under same pattern"
    );
    solver.pop(1);
}

// ---------------------------------------------------------------------------
// P10-D / C-2: nlsat-first execution path for bounded low-degree nonlinear atoms.
// ---------------------------------------------------------------------------

fn nlsat_env(atom: &Atom) -> ModuleEnv {
    let mut module_env = ModuleEnv::new();
    register_builtin_traits(&mut module_env);
    module_env.register_atom(atom);
    module_env
}

#[test]
fn nlsat_first_decides_bounded_low_degree_product() {
    let atom = test_atom(
        "nlsat_bounded_mul",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && a <= 1000 && b >= 0 && b <= 1000",
        "result >= 0 && result <= 1000000",
        "a * b",
        Some("i64"),
    );
    let module_env = nlsat_env(&atom);
    assert!(is_nlsat_first_candidate(&detect_logic_fragment_tags(
        &atom,
        &module_env
    )));
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    verify(&hir, Path::new("."), &module_env).unwrap();
}

#[test]
fn nlsat_first_still_refutes_false_bounded_postcondition() {
    // Guards against the z3-rs 0.12 failure mode where an unrecognized solver
    // param silently drops assertions: x = 0 must remain a counterexample.
    let atom = test_atom(
        "nlsat_bounded_square_positive",
        vec![test_param("x", Some("i64"))],
        "x >= 0 && x <= 100",
        "result >= 1",
        "x * x",
        Some("i64"),
    );
    let module_env = nlsat_env(&atom);
    assert!(is_nlsat_first_candidate(&detect_logic_fragment_tags(
        &atom,
        &module_env
    )));
    let hir = lower_atom_to_hir_with_env(&atom, Some(&module_env));
    let err = verify(&hir, Path::new("."), &module_env).unwrap_err();
    let text = err.to_string();
    assert!(
        z3_result_from_error_message(&text).is_none()
            || z3_result_from_error_message(&text) == Some("sat"),
        "expected a sat/counterexample failure, got: {text}"
    );
    assert!(
        !text.contains("nlsat first"),
        "unexpected demotion notice: {text}"
    );
}

#[test]
fn nlsat_first_unknown_message_maps_to_existing_z3_result_classes() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    // Fresh solver has no unknown reason; wording must still classify as `unknown`.
    let message =
        super::executor::nlsat_first_unknown_message(&solver, "during the final consistency check");
    assert_eq!(z3_result_from_error_message(&message), Some("unknown"));
    assert!(message.contains("demoted to Lean escalation"));

    let retried_message =
        super::executor::append_unknown_fallback_note(message, Some(SatResult::Unknown));
    assert!(retried_message.contains("; bounded smt tactic retry also returned unknown"));
    assert_eq!(
        z3_result_from_error_message(&retried_message),
        Some("unknown")
    );

    let timeout_message = "Z3 nlsat timeout during the final consistency check (bounded low-degree nonlinear arithmetic tried with nlsat first; demoted to Lean escalation, reason: timeout).";
    assert_eq!(
        z3_result_from_error_message(timeout_message),
        Some("timeout")
    );
    assert_eq!(
        z3_result_from_error_message(&super::executor::append_unknown_fallback_note(
            timeout_message.to_string(),
            Some(SatResult::Unknown),
        )),
        Some("timeout")
    );
}

#[test]
fn z3_result_from_error_message_ignores_quoted_identifiers() {
    for name in ["timeout", "spurious_candidate", "unknown", "resource_limit"] {
        let message =
            format!("Verification Error: atom '{name}' declares an unknown semantics mode 'bogus'");
        assert_eq!(
            z3_result_from_error_message(&message),
            None,
            "atom name {name:?} must not be read as a solver result"
        );
    }
    assert_eq!(
        z3_result_from_error_message(
            "Spurious counterexample detected for atom 'f'. Spurious counterexample candidate for atom 'f'"
        ),
        Some("spurious_candidate")
    );
    assert_eq!(
        z3_result_from_error_message(
            "Constraint budget exceeded for atom 'timeout': 10 constraints (limit: 5)"
        ),
        Some("resource_limit")
    );
}

#[test]
fn nlsat_first_unknown_demotes_to_lean_with_nonlinear_reason() {
    // Bounded, degree ≤ 2, ≤ 3 variables → nlsat-first candidate; if Z3 answers
    // unknown the classification must fall back to the Lean escalation reason.
    let atom = test_atom(
        "nlsat_demoted",
        vec![test_param("a", Some("i64")), test_param("b", Some("i64"))],
        "a >= 0 && a <= 1000 && b >= 0 && b <= 1000",
        "result >= 0",
        "a * b",
        Some("i64"),
    );
    let module_env = nlsat_env(&atom);
    let unknown = classify_atom_for_lean_escalation(&atom, &module_env, "unknown", "failed");
    assert!(unknown.should_escalate);
    assert_eq!(
        unknown.escalation_reason,
        Some(EscalationReason::NonlinearArithmetic)
    );
    let timeout = classify_atom_for_lean_escalation(&atom, &module_env, "timeout", "failed");
    assert!(timeout.should_escalate);
    assert_eq!(timeout.escalation_reason, Some(EscalationReason::Z3Timeout));
    // A decided (unsat) nlsat-first atom is final: no escalation candidate.
    let decided = classify_atom_for_lean_escalation(&atom, &module_env, "unsat", "verified");
    assert!(!decided.should_escalate);
    assert_eq!(decided.escalation_reason, None);
}

// ---------------------------------------------------------------------------
// P10-C: finite non-recursive enums → native Z3 datatype sorts
// ---------------------------------------------------------------------------

fn test_enum_def(
    name: &str,
    variants: &[(&str, &[&str])],
    type_params: &[&str],
    is_recursive: bool,
) -> EnumDef {
    EnumDef {
        name: name.to_string(),
        type_params: type_params.iter().map(|s| s.to_string()).collect(),
        variants: variants
            .iter()
            .map(|(vname, fields)| EnumVariant {
                name: vname.to_string(),
                fields: fields.iter().map(|s| s.to_string()).collect(),
                field_types: fields
                    .iter()
                    .map(|s| crate::parser::item::parse_type_ref(s))
                    .collect(),
                is_recursive: false,
            })
            .collect(),
        is_recursive,
        span: Span::default(),
    }
}

#[test]
fn test_finite_enum_param_does_not_tag_inductive() {
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "Color".to_string(),
        test_enum_def(
            "Color",
            &[("Red", &[]), ("Green", &[]), ("Blue", &[])],
            &[],
            false,
        ),
    );
    let atom = test_atom(
        "code_of",
        vec![test_param("c", Some("Color"))],
        "true",
        "result >= 0",
        "match c { Red => 0, Green => 1, Blue => 2 }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(
        !tags.iter().any(|tag| tag == "inductive_data_type"),
        "finite ADT enum param should stay decidable, got tags: {tags:?}"
    );
}

#[test]
fn test_recursive_enum_param_keeps_inductive_tag() {
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "IntList".to_string(),
        test_enum_def(
            "IntList",
            &[("Nil", &[]), ("Cons", &["i64", "IntList"])],
            &[],
            true,
        ),
    );
    let atom = test_atom(
        "head_or",
        vec![test_param("l", Some("IntList"))],
        "true",
        "true",
        "match l { Nil => 0, Cons(h, t) => h }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(tags.iter().any(|tag| tag == "inductive_data_type"));
}

#[test]
fn test_generic_enum_param_keeps_inductive_tag() {
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "Option".to_string(),
        test_enum_def("Option", &[("Some", &["T"]), ("None", &[])], &["T"], false),
    );
    let atom = test_atom(
        "unwrap_or",
        vec![test_param("o", Some("Option"))],
        "true",
        "true",
        "match o { Some(x) => x, None => 0 }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(
        tags.iter().any(|tag| tag == "inductive_data_type"),
        "generic Option<T> must keep the inductive tag until monomorphisation exists"
    );
}

#[test]
fn test_enum_payload_field_tag() {
    // An enum with a non-scalar payload whose inner enum is itself not a
    // finite ADT (array payload) stays on the Int-tag path — only a finite
    // inner enum makes the outer a finite ADT (pure-i64-composite/v23).
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "Inner".to_string(),
        test_enum_def("Inner", &[("I", &["[i64; 2]"])], &[], false),
    );
    module_env.enums.insert(
        "Outer".to_string(),
        test_enum_def("Outer", &[("Wrap", &["Inner"])], &[], false),
    );
    let atom = test_atom(
        "unwrap",
        vec![test_param("o", Some("Outer"))],
        "true",
        "true",
        "match o { Wrap(i) => 0 }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(tags.iter().any(|tag| tag == "inductive_data_type"));
}

#[test]
fn test_finite_adt_match_in_body_does_not_tag() {
    // Body-only `match` on a *variable* of finite-ADT type: the arm patterns
    // resolving to a finite enum keep the atom decidable even without an
    // enum-typed parameter.
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "Level".to_string(),
        test_enum_def("Level", &[("Low", &[]), ("High", &[])], &[], false),
    );
    let atom = test_atom(
        "lvl",
        vec![test_param("x", Some("i64"))],
        "true",
        "result >= 0",
        "{ let l = Level::Low; match l { Low => 0, High => 1 } }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(
        !tags.iter().any(|tag| tag == "inductive_data_type"),
        "match on a finite ADT is decidable, got tags: {tags:?}"
    );
}

#[test]
fn test_empty_enum_param_keeps_inductive_tag() {
    // An empty enum cannot form a Z3 datatype (`DatatypeBuilder` requires ≥1
    // variant); `is_finite_adt` must reject it rather than let the vacuous
    // field check claim it — otherwise verification panics.
    let mut module_env = ModuleEnv::new();
    module_env
        .enums
        .insert("Empty".to_string(), test_enum_def("Empty", &[], &[], false));
    let atom = test_atom(
        "exfalso",
        vec![test_param("e", Some("Empty"))],
        "true",
        "result == 0",
        "0",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(tags.iter().any(|tag| tag == "inductive_data_type"));
}

#[test]
fn test_colliding_variant_uses_declared_param_type() {
    // `Hot` collides between two enums with different tag indices — without
    // the declared-type hint the owner is ambiguous and the match would
    // stay tagged inductive even though the finite-ADT path verifies it.
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "E1".to_string(),
        test_enum_def("E1", &[("Hot", &[]), ("Cold", &[])], &[], false),
    );
    module_env.enums.insert(
        "E2".to_string(),
        test_enum_def("E2", &[("Cold", &[]), ("Hot", &[])], &[], false),
    );
    let atom = test_atom(
        "code_of",
        vec![test_param("c", Some("E1"))],
        "true",
        "result >= 0",
        "match c { Hot => 1, Cold => 0 }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(
        !tags.iter().any(|tag| tag == "inductive_data_type"),
        "declared param type should pin the colliding variant's owner, got tags: {tags:?}"
    );
}

#[test]
fn test_colliding_variant_uses_let_binding_type() {
    // Same collision via a `let`-bound constructor — the binding's inferred
    // enum type must disambiguate the match arms.
    let mut module_env = ModuleEnv::new();
    module_env.enums.insert(
        "E1".to_string(),
        test_enum_def("E1", &[("Hot", &[]), ("Cold", &[])], &[], false),
    );
    module_env.enums.insert(
        "E2".to_string(),
        test_enum_def("E2", &[("Cold", &[]), ("Hot", &[])], &[], false),
    );
    let atom = test_atom(
        "code_of",
        vec![test_param("x", Some("i64"))],
        "true",
        "result >= 0",
        "{ let c = E1::Hot; match c { Hot => 1, Cold => 0 } }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(
        !tags.iter().any(|tag| tag == "inductive_data_type"),
        "let-bound constructor type should pin the colliding variant's owner, got tags: {tags:?}"
    );
}

#[test]
fn test_scalar_match_still_tags_inductive() {
    // Conservative: a `match` whose arms carry no Variant pattern keeps the
    // historic `inductive_data_type` tag (Lean handles it).
    let module_env = ModuleEnv::new();
    let atom = test_atom(
        "classify",
        vec![test_param("n", Some("i64"))],
        "true",
        "result >= 0",
        "match n { 0 => 0, _ => 1 }",
        Some("i64"),
    );
    let tags = detect_logic_fragment_tags(&atom, &module_env);
    assert!(tags.iter().any(|tag| tag == "inductive_data_type"));
}

#[test]
fn quantifier_binder_in_detects_bound_variable_through_terms() {
    let cfg = Config::new();
    let ctx = Context::new(&cfg);
    let module_env = ModuleEnv::new();
    let vc = test_subsumption_vc(&ctx, &module_env);
    let i = Int::new_const(&ctx, "i");
    let k = Int::new_const(&ctx, "k");
    let arr = Array::new_const(&ctx, "arr", &z3::Sort::int(&ctx), &z3::Sort::int(&ctx));
    let arr_i: z3::ast::Dynamic = arr.select(&(&i + &Int::from_i64(&ctx, 1)));
    let k_dyn: z3::ast::Dynamic = k.clone().into();

    assert_eq!(vc.quantifier_binder_in(std::slice::from_ref(&arr_i)), None);
    vc.quantifier_binders
        .borrow_mut()
        .push(("i".to_string(), i.clone().into()));
    assert_eq!(
        vc.quantifier_binder_in(std::slice::from_ref(&arr_i)),
        Some("i".to_string())
    );
    assert_eq!(vc.quantifier_binder_in(std::slice::from_ref(&k_dyn)), None);
    assert!(vc.reject_quantifier_dependent_call("f", &[k_dyn]).is_ok());

    let err = vc
        .reject_quantifier_dependent_call("f", &[arr_i])
        .expect_err("call on a bound variable must be rejected");
    assert!(is_unverifiable_error_message(&err.to_string()));
    assert!(crate::verification::spec_validation::is_unsupported_clause_error(&err));
}
