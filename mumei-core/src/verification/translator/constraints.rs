#![allow(unused_imports)]
use super::super::support::*;
use super::super::*;
use super::*;
use crate::lowering::{lower, LoweredType};
use serde_json::json;

pub(crate) fn parse_closed_contract_expression(raw: &str, what: &str) -> MumeiResult<Expr> {
    crate::parser::parse_expression_checked(raw).map_err(|failures| {
        MumeiError::verification(format!(
            "{} expression '{}' is not closed: {}",
            what,
            raw,
            failures.join("; ")
        ))
        .with_verdict(crate::verification::VerdictKind::Inconclusive)
    })
}

#[inline(never)]
pub(crate) fn parse_closed_contract_expression_boxed_error(
    raw: &str,
    what: &str,
) -> Result<Expr, Box<MumeiError>> {
    parse_closed_contract_expression(raw, what).map_err(Box::new)
}

pub(crate) fn apply_refinement_constraint<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    var_name: &str,
    refined: &RefinedType,
    module_env: &crate::verification::module_env::ModuleEnv,
    global_env: &mut Env<'a>,
) -> MumeiResult<()> {
    let ctx = vc.ctx;
    // A refined type may name another declaration as its base
    // (`type Small = Pos where v < 10;`): every ancestor's predicate is a
    // conjunct of the alias, so the operand must satisfy the whole chain —
    // applying only the immediate declaration would silently drop the
    // ancestor's constraints. A cyclic base is a type error, not an alias
    // carrying no constraints.
    let chain = module_env
        .refined_chain(&refined.name)
        .map_err(|cycle| MumeiError::type_error_at(cycle, refined.span.clone()))?;
    // Type System 2.0: ベース型に基づいて変数を生成 — the chain's leaf base
    // name decides the encoding (a chained alias's `_base_type` is the next
    // declaration, not a scalar).
    // The 64-bit target's width-typed leaf folds onto its machine base:
    // `usize` carries `u64`'s unsigned domain (`resolve_base_type`
    // folds the same way), so a `usize`-based refinement binds Int and
    // gets the nonneg constraint exactly like a `u64` leaf.
    let leaf_base = match chain.last().map_or("", |decl| decl._base_type.as_str()) {
        "usize" => "u64",
        other => other,
    };
    // Reuse the caller's binding when present: a concrete assignment must
    // stay concrete so the chain predicates actually filter it — rebinding
    // to a fresh symbolic const would let an out-of-domain input satisfy
    // the precondition check (and in the symbolic path the binding is the
    // same name+sort anyway, i.e. the identical z3 const).
    let var_z3: Dynamic = match global_env.get(var_name) {
        Some(existing) => existing.clone(),
        None => match leaf_base {
            // f64 エンコーディング（デフォルト Real、`--ieee754-f64` で
            // Float）に合わせ、パラメータ側の `param_z3_value` と同一
            // ソートにする。
            "f64" if vc.ieee754_f64 => Float::new_const(ctx, var_name, 11, 53).into(),
            "f64" => Real::new_const(ctx, var_name).into(),
            "u64" => Int::new_const(ctx, var_name).into(),
            // Plan 9-7: Str base type uses Z3 String Sort for refinement constraints
            "Str" => Z3String::new_const(ctx, var_name).into(),
            // A refined `i64` keeps the encoding of the run, so a refinement alias
            // does not silently return an overflow-sensitive parameter to the
            // unbounded `Int` encoding.
            "i64" if vc.bitvec_i64 => BV::new_const(ctx, var_name, I64_BITS).into(),
            "bool" => Bool::new_const(ctx, var_name).into(),
            _ => Int::new_const(ctx, var_name).into(),
        },
    };

    // u64 parameters are non-negative regardless of whether the binding was
    // reused or freshly minted — a concrete negative input must fail this
    // assertion just as a symbolic one is constrained by it.
    if leaf_base == "u64" {
        if let Some(v) = var_z3.as_int() {
            let track_u64 = Bool::new_const(ctx, format!("track_u64_nonneg_{}", var_name).as_str());
            vc.assert_and_track(solver, &v.ge(&Int::from_i64(ctx, 0)), &track_u64);
            profile_solver_assertion(vc, &format!("u64_nonneg_{}", var_name), None);
        }
    }

    global_env.insert(var_name.to_string(), var_z3.clone());

    // Assert every conjunct in the chain — each declaration names its own
    // operand, and each binds to the same z3 variable.
    for decl in chain {
        let mut local_env = global_env.clone();
        local_env.insert(decl.operand.clone(), var_z3.clone());

        let predicate_ast = parse_expression(&decl.predicate_raw);
        let predicate_z3 = refined_predicate_to_z3(vc, decl, &predicate_ast, &mut local_env, None)?
            .as_bool()
            .ok_or(
                MumeiError::type_error_at(
                    format!("Predicate for {} must be boolean", decl.name),
                    decl.span.clone(),
                )
                .with_help(format!(
                    "型 '{}' の制約が boolean 式である必要があります",
                    decl.name
                )),
            )?;

        let track_label = format!("track_refined_type_{}::{}", var_name, decl.name);
        let track_bool = Bool::new_const(ctx, track_label.as_str());
        vc.assert_and_track(solver, &predicate_z3, &track_bool);
        profile_solver_assertion(
            vc,
            &format!("refined_type_{}::{}", var_name, decl.name),
            Some(decl.span.to_string()),
        );
    }
    Ok(())
}

// =============================================================================
// Subsumption Check: atom_ref contract implication
// =============================================================================
//
// When `atom_ref(concrete)` is passed to a parameter with `contract(f)`,
// verify that the contract's requires clause implies the concrete atom's
// requires clause, and that the concrete atom's ensures clause implies the
// contract's ensures clause under the concrete atom's precondition.  These
// are universal validity checks:
//
//   ∀ params. contract.requires ⇒ concrete.requires
//   ∀ params. (contract.requires ∧ concrete.requires ∧ concrete.ensures) ⇒ contract.ensures
//
// If the implication does not hold, verification fails closed.

/// Check that the concrete atom fulfills the callback guarantee on the domain
/// allowed by the callback's precondition.
///
/// Contract clauses are lowered only over positional callback aliases
/// (`arg{i}`, `x`, `y`, `len_*`, and `result`). References to other callee
/// parameters remain unconstrained and therefore fail closed.
///
/// Uses a Z3 solver scope (push/pop) to avoid polluting the caller's context.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_contract_subsumption<'a>(
    vc: &VCtx<'a>,
    concrete_atom: &Atom,
    contract_ensures: &str,
    contract_requires: Option<&str>,
    callee_name: &str,
    param_name: &str,
    solver: &Solver<'a>,
    ctx: &'a Context,
) -> Result<(), MumeiError> {
    // Build separate environments for the concrete atom and the contract.
    // Both environments share the same position-indexed Z3 values, but the
    // contract uses CallRef's positional aliases rather than concrete names.
    let mut concrete_env: Env<'_> = HashMap::new();
    let mut contract_env: Env<'_> = HashMap::new();
    let mut param_values = Vec::with_capacity(concrete_atom.params.len());
    let mut array_len_constraints = Vec::new();
    for (i, param) in concrete_atom.params.iter().enumerate() {
        let root_name = format!("__sub#arg{i}");
        let z3_var = crate::verification::support::datatype::param_z3_value_for_vc(
            vc,
            &root_name,
            param.type_name.as_deref(),
        );
        if param
            .type_name
            .as_deref()
            .is_some_and(|type_name| type_name.trim_start().starts_with('['))
        {
            let len = array_root_len_symbol(ctx, &root_name, vc.bitvec_i64);
            if let Some(nonneg) = nonneg_constraint(ctx, &len) {
                array_len_constraints.push(nonneg);
            }
            concrete_env.insert(array_len_key(&param.name), len.clone());
            concrete_env.insert(array_root_len_key(&root_name), len.clone());
            contract_env.insert(array_len_key(&format!("arg{i}")), len.clone());
            contract_env.insert(array_root_len_key(&root_name), len.clone());
            if i == 0 {
                contract_env.insert(array_len_key("x"), len.clone());
            } else if i == 1 {
                contract_env.insert(array_len_key("y"), len.clone());
            }
        }
        param_values.push(z3_var.clone());
        concrete_env.insert(param.name.clone(), z3_var);
    }

    for (i, value) in param_values.iter().enumerate() {
        contract_env.insert(format!("arg{i}"), value.clone());
    }
    if let Some(first) = param_values.first() {
        contract_env.insert("x".to_string(), first.clone());
    }
    if let Some(second) = param_values.get(1) {
        contract_env.insert("y".to_string(), second.clone());
    }

    // The parser represents `true` / `false` as Expr::Variable("true"|"false").
    // Pre-bind them to Z3 Bool constants so expr_to_z3 produces Bool sort
    // instead of an unbound Int, which would fail the as_bool() gate below.
    concrete_env.insert(
        "true".to_string(),
        z3::ast::Bool::from_bool(ctx, true).into(),
    );
    concrete_env.insert(
        "false".to_string(),
        z3::ast::Bool::from_bool(ctx, false).into(),
    );
    contract_env.insert(
        "true".to_string(),
        z3::ast::Bool::from_bool(ctx, true).into(),
    );
    contract_env.insert(
        "false".to_string(),
        z3::ast::Bool::from_bool(ctx, false).into(),
    );

    // --- Assert concrete atom's requires clause (precondition) ---
    // Without this, the check would ask "for ALL params, does ensures ⇒
    // contract?" which is too strong. We need "for params satisfying
    // requires, does ensures ⇒ contract?".
    // The contract's requires must imply the concrete atom's requires
    // including its quantified conjuncts; if a quantifier cannot be
    // lowered in this positional env this returns Err (fail-closed).
    let concrete_requires = crate::verification::caller_requires_obligation(concrete_atom);
    let concrete_req = concrete_requires.trim();
    let requires_bool_opt = if concrete_req != "true" && !concrete_req.is_empty() {
        let req_ast = parse_closed_contract_expression(concrete_req, "requires")?;
        let value = expr_to_z3_with_domain_obligations(vc, &req_ast, &mut concrete_env, None)
            .map_err(|error| {
                MumeiError::verification(format!(
                    "Contract subsumption could not lower {}.requires: {}",
                    concrete_atom.name, error
                ))
            })?;
        Some(value.as_bool().ok_or_else(|| {
            MumeiError::verification(format!(
                "Contract subsumption requires '{}' to be boolean",
                concrete_requires
            ))
        })?)
    } else {
        None
    };

    let contract_req = contract_requires.unwrap_or("true").trim();
    let contract_requires_bool_opt = if contract_req != "true" && !contract_req.is_empty() {
        let req_ast = parse_closed_contract_expression(contract_req, "requires")?;
        let value = expr_to_z3_with_domain_obligations(vc, &req_ast, &mut contract_env, None)
            .map_err(|error| {
                MumeiError::verification(format!(
                    "Contract subsumption could not lower contract requires '{}': {}",
                    contract_req, error
                ))
            })?;
        Some(value.as_bool().ok_or_else(|| {
            MumeiError::verification(format!(
                "Contract subsumption contract requires '{}' must be boolean",
                contract_req
            ))
        })?)
    } else {
        None
    };

    // Check: contract_requires ⇒ concrete_requires
    //        ⟺ contract_requires ∧ ¬concrete_requires is UNSAT
    // A trivially true concrete requires clause needs no obligation.
    if let Some(ref concrete_requires_bool) = requires_bool_opt {
        vc.assert_literal_contains_lemmas(solver);
        solver.push();
        for constraint in &array_len_constraints {
            solver.assert(constraint);
        }
        if let Some(ref contract_requires_bool) = contract_requires_bool_opt {
            solver.assert(contract_requires_bool);
        }
        solver.assert(&concrete_requires_bool.not());
        let sat_result = super::context::check_with_literal_lemmas(vc, solver);
        solver.pop(1);

        if sat_result == SatResult::Sat {
            return Err(MumeiError::verification(format!(
                "Contract subsumption failed: atom_ref({}) passed to {}.{} — contract requires '{}' does not imply concrete requires '{}'",
                concrete_atom.name, callee_name, param_name, contract_req, concrete_req
            ))
            .with_verdict(crate::verification::VerdictKind::Rejected));
        }
        if sat_result == SatResult::Unknown {
            return Err(MumeiError::verification(format!(
                "Contract subsumption for atom_ref({}) passed to {}.{} — contract requires '{}' could not be decided (Z3 unknown)",
                concrete_atom.name, callee_name, param_name, contract_req
            ))
            .with_verdict(crate::verification::VerdictKind::Inconclusive));
        }
    }

    // A true contract ensures clause skips only the ensures-direction check.
    if contract_ensures.trim() == "true" {
        return Ok(());
    }

    // Only postconditions bind the return slot; an input named `result` stays
    // independent of that slot and is still in scope in the precondition.
    let result_var = crate::verification::support::datatype::param_z3_value_for_vc(
        vc,
        "__sub#result",
        concrete_atom.return_type.as_deref(),
    );
    concrete_env.insert("result".to_string(), result_var.clone());
    contract_env.insert("result".to_string(), result_var);

    // Parse and evaluate the concrete atom's ensures.
    let concrete_ensures = crate::verification::contract_view(
        concrete_atom,
        crate::verification::ContractView::CallerEnsures,
    );
    let concrete_ens_ast = parse_closed_contract_expression(&concrete_ensures, "ensures")?;
    let concrete_ens_z3 =
        expr_to_z3_with_domain_obligations(vc, &concrete_ens_ast, &mut concrete_env, None)
            .map_err(|error| {
                MumeiError::verification(format!(
                    "Contract subsumption could not lower {}.ensures: {}",
                    concrete_atom.name, error
                ))
            })?;

    // Parse and evaluate the contract's ensures.
    let contract_ens_ast = parse_closed_contract_expression(contract_ensures, "ensures")?;
    let contract_ens_z3 =
        expr_to_z3_with_domain_obligations(vc, &contract_ens_ast, &mut contract_env, None)
            .map_err(|error| {
                MumeiError::verification(format!(
                    "Contract subsumption could not lower contract ensures '{}': {}",
                    contract_ensures, error
                ))
            })?;

    // Both must be booleans for an implication check.
    let (concrete_bool, contract_bool) =
        match (concrete_ens_z3.as_bool(), contract_ens_z3.as_bool()) {
            (Some(c), Some(ct)) => (c, ct),
            _ => {
                return Err(MumeiError::verification(format!(
                    "Contract subsumption ensures must be boolean: concrete '{}' and contract '{}'",
                    concrete_ensures, contract_ensures
                )))
            }
        };

    // The callback guarantee only applies on the domain allowed by its type.
    vc.assert_literal_contains_lemmas(solver);
    solver.push();
    for constraint in &array_len_constraints {
        solver.assert(constraint);
    }
    if let Some(ref req_bool) = requires_bool_opt {
        solver.assert(req_bool);
    }
    if let Some(ref req_bool) = contract_requires_bool_opt {
        solver.assert(req_bool);
    }
    solver.assert(&concrete_bool);
    solver.assert(&contract_bool.not());
    let sat_result = super::context::check_with_literal_lemmas(vc, solver);
    solver.pop(1);

    if sat_result == SatResult::Sat {
        return Err(MumeiError::verification(format!(
            "Contract subsumption failed: atom_ref({}) passed to {}.{} — concrete ensures '{}' does not imply contract ensures '{}'",
            concrete_atom.name, callee_name, param_name, concrete_ensures, contract_ensures
        ))
        .with_verdict(crate::verification::VerdictKind::Rejected));
    }
    if sat_result == SatResult::Unknown {
        return Err(MumeiError::verification(format!(
            "Contract subsumption for atom_ref({}) passed to {}.{} could not be decided (Z3 unknown)",
            concrete_atom.name, callee_name, param_name
        ))
        .with_verdict(crate::verification::VerdictKind::Inconclusive));
    }
    Ok(())
}

pub(crate) fn propagate_equality_from_ensures<'a>(
    vc: &VCtx<'a>,
    expr: &Expr,
    result_z3: &Dynamic<'a>,
    call_env: &mut Env<'a>,
    solver_opt: Option<&Solver<'a>>,
) -> MumeiResult<()> {
    match expr {
        // && で結合された複合条件: 左右を再帰的に処理
        Expr::BinaryOp(left, Op::And, right) => {
            propagate_equality_from_ensures(vc, left, result_z3, call_env, solver_opt)?;
            propagate_equality_from_ensures(vc, right, result_z3, call_env, solver_opt)?;
        }
        // result == <expr> の等式
        Expr::BinaryOp(left, Op::Eq, right) => {
            let is_result_left = matches!(left.as_ref(), Expr::Variable(ref v) if v == "result");
            let is_result_right = matches!(right.as_ref(), Expr::Variable(ref v) if v == "result");

            if is_result_left {
                if let Ok(rhs_val) = expr_to_z3(vc, right, call_env, None) {
                    if let Some(solver) = solver_opt {
                        assert_result_equality(vc, solver, result_z3, &rhs_val);
                    }
                }
            } else if is_result_right {
                if let Ok(lhs_val) = expr_to_z3(vc, left, call_env, None) {
                    if let Some(solver) = solver_opt {
                        assert_result_equality(vc, solver, result_z3, &lhs_val);
                    }
                }
            }
        }
        _ => {
            // 等式でも && でもない条件はスキップ（既に全体の ensures として assert 済み）
        }
    }
    Ok(())
}

/// `result == <expr>` の等式伝搬で、シンボリック result を値に束縛する。
/// result のソート（Int / Real / Float / Bool / String）ごとに値側を必要に
/// 応じて強制変換する。ソートが合わず強制変換もできない場合は何も
/// assert しない（全体の ensures assert には影響しない）。
pub(crate) fn assert_result_equality<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    result_z3: &Dynamic<'a>,
    value: &Dynamic<'a>,
) {
    if let (Some(res), Some(val)) = (result_z3.as_int(), value.as_int()) {
        solver.assert(&vc.call_fact_for_current_path(&res._eq(&val)));
    } else if let Some(res) = result_z3.as_real() {
        if let Some(val) = value
            .as_real()
            .or_else(|| value.as_int().map(|i| i.to_real()))
        {
            solver.assert(&vc.call_fact_for_current_path(&res._eq(&val)));
        }
    } else if let Some(res) = result_z3.as_float() {
        let rne = round_nearest_even(vc.ctx);
        if let Some(val) = coerce_to_float(vc.ctx, value, &rne) {
            solver.assert(&vc.call_fact_for_current_path(&res._eq(&val)));
        }
    } else if let (Some(res), Some(val)) = (result_z3.as_bool(), value.as_bool()) {
        solver.assert(&vc.call_fact_for_current_path(&res._eq(&val)));
    } else if let (Some(res), Some(val)) = (result_z3.as_string(), value.as_string()) {
        solver.assert(&vc.call_fact_for_current_path(&res._eq(&val)));
    }
}
