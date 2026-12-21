//! Spec-only vacuity escape analysis foundation (mumei#1680).
//!
//! Solver-level catalog of escape classes over specification clauses alone —
//! never requiring, synthesizing, mutating, or treating any implementation
//! body or witness as evidence. Body-relative mutation vacuity analysis
//! remains separate heuristic evidence; this module is the body-independent
//! complement.
//!
//! Honest vocabulary discipline: the strongest positive outcome is
//! `no_cataloged_escape_detected` — never `non_vacuous`, adequacy,
//! correctness, implementation approval, defect detection, semantic
//! equivalence, or intent fidelity. Every query reports its own admission,
//! solver status, and coverage metadata; shapes the catalog cannot examine
//! are explicit negative space, never silent success.

use serde::{Deserialize, Serialize};
use z3::{Config, SatResult, Solver};

use super::module_env::ModuleEnv;
use super::spec_validation::{
    assert_clause, assert_negated_clause, assert_parameter_refinements, check_with_deadline,
    seed_env, split_top_level_conjunctions, type_name_is_known, validation_ctx,
    ClauseLoweringOutcome,
};
use super::types::Env;
use crate::parser::Atom;

pub const ESCAPE_ANALYSIS_SCHEMA: &str = "mumei.spec-escape-analysis/v0";
pub const ESCAPE_CATALOG_VERSION: &str = "spec-escape-catalog/v0";
pub const ESCAPE_ANALYSIS_TIMEOUT_MS: u64 = 5_000;

/// Per-query outcome vocabulary. `NoCatalogedEscapeDetected` is the
/// strongest positive — bounded strictly to the cataloged classes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EscapeOutcome {
    CatalogedEscapeDetected,
    NoCatalogedEscapeDetected,
    NotCheckable,
    Unknown,
    NotEstablished,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EscapeQueryReport {
    /// Catalog query identity, e.g. `requires_satisfiability`.
    pub query: String,
    /// Whether the bounded fragment admitted this query at all.
    pub admission: String,
    /// Raw solver status observed: `sat` / `unsat` / `unknown` / `not_run`.
    pub solver_status: String,
    pub outcome: EscapeOutcome,
    /// Machine-readable escape class when detected, e.g.
    /// `requires_unsatisfiable`; otherwise the not-checkable/negative-space
    /// reason. Never a free-text verdict.
    pub classification: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EscapeAnalysisReport {
    pub schema: String,
    pub catalog_version: String,
    pub atom: String,
    /// Solver/binary provenance for digest-pinned evidence.
    pub z3_version: String,
    pub queries: Vec<EscapeQueryReport>,
    /// Roll-up over admitted queries only — the strongest positive is
    /// `no_cataloged_escape_detected`, never global non-vacuity.
    pub summary_outcome: EscapeOutcome,
    /// Escape classes or fragments the catalog did not examine for this
    /// atom — explicit negative space, never implied coverage.
    pub negative_space: Vec<String>,
    pub trust_boundary: String,
}

fn solver_status_name(result: SatResult) -> &'static str {
    match result {
        SatResult::Sat => "sat",
        SatResult::Unsat => "unsat",
        SatResult::Unknown => "unknown",
    }
}

fn query_report(
    query: &str,
    admission: &str,
    solver_status: &str,
    outcome: EscapeOutcome,
    classification: &str,
    detail: &str,
) -> EscapeQueryReport {
    EscapeQueryReport {
        query: query.to_string(),
        admission: admission.to_string(),
        solver_status: solver_status.to_string(),
        outcome,
        classification: classification.to_string(),
        detail: detail.to_string(),
    }
}

enum ClauseSetup {
    /// requires and ensures both lowered; env/solver carry requires already.
    Ready,
    /// A clause was skipped or failed — the queries degrading to
    /// not_checkable carry this reason.
    NotCheckable(String),
}

/// Shared spec-only solver setup: fresh context, seeded environment with
/// params and `result` symbols — never any body-derived fact. Parameter
/// refinements and struct invariants are specification content, so they are
/// asserted; nothing about the body is consulted.
fn setup_solver(ctx: &Config) -> z3::Context {
    z3::Context::new(ctx)
}

#[allow(clippy::too_many_arguments)]
fn prepare<'a>(
    vc: &super::translator::VCtx<'a>,
    solver: &Solver<'a>,
    env: &mut Env<'a>,
    atom: &Atom,
    module_env: &ModuleEnv,
) -> Result<ClauseSetup, String> {
    assert_parameter_refinements(vc, solver, atom, module_env, env)
        .map_err(|err| format!("parameter refinement lowering failed: {err:?}"))?;
    match assert_clause(vc, solver, env, atom, &atom.requires, "requires")
        .map_err(|err| format!("requires lowering failed: {err:?}"))?
    {
        ClauseLoweringOutcome::Applied => Ok(ClauseSetup::Ready),
        ClauseLoweringOutcome::Skipped(warning) => Ok(ClauseSetup::NotCheckable(format!(
            "requires clause outside the bounded fragment: {warning}"
        ))),
    }
}

fn ensures_skip_reason<'a>(
    vc: &super::translator::VCtx<'a>,
    solver: &Solver<'a>,
    env: &mut Env<'a>,
    atom: &Atom,
) -> Result<Option<String>, String> {
    // probe lowerability of the full ensures conjunction without asserting it:
    // each conjunct is trial-lowered on a throwaway solver scope
    solver.push();
    let mut skip: Option<String> = None;
    for clause in split_top_level_conjunctions(&atom.ensures) {
        match assert_clause(vc, solver, env, atom, &clause, "ensures")
            .map_err(|err| format!("ensures lowering failed: {err:?}"))?
        {
            ClauseLoweringOutcome::Applied => {}
            ClauseLoweringOutcome::Skipped(warning) => {
                skip = Some(format!(
                    "ensures clause outside the bounded fragment: {warning}"
                ));
                break;
            }
        }
    }
    solver.pop(1);
    Ok(skip)
}

/// Run the spec-only escape catalog over one atom. Never panics on
/// malformed specification content: unlowerable clauses degrade the
/// affected queries to `not_checkable` with explicit coverage metadata.
pub fn analyze_spec_escapes(
    atom: &Atom,
    module_env: &ModuleEnv,
    timeout_ms: u64,
) -> EscapeAnalysisReport {
    let timeout_ms = if timeout_ms == 0 {
        ESCAPE_ANALYSIS_TIMEOUT_MS
    } else {
        timeout_ms
    };
    let mut negative_space: Vec<String> = Vec::new();
    let mut queries: Vec<EscapeQueryReport> = Vec::new();

    // type admission: unknown type names have no real encoding — the whole
    // catalog is not_checkable for this atom, never silently integer-typed
    let mut type_problem: Option<String> = None;
    for param in &atom.params {
        if let Some(type_name) = param.type_name.as_deref() {
            if !type_name_is_known(type_name, module_env, &atom.type_params) {
                type_problem = Some(format!(
                    "param '{}' type '{type_name}' has no solver encoding",
                    param.name
                ));
                break;
            }
        }
    }
    if type_problem.is_none() {
        if let Some(return_type) = atom.return_type.as_deref() {
            if !type_name_is_known(return_type, module_env, &atom.type_params) {
                type_problem = Some(format!(
                    "return type '{return_type}' has no solver encoding"
                ));
            }
        }
    }

    let z3_version = super::spec_validation::linked_z3_version_string();

    if let Some(problem) = type_problem {
        for query in [
            "requires_satisfiability",
            "universal_triviality",
            "never_success_escape",
            "constant_output_degeneracy",
        ] {
            queries.push(query_report(
                query,
                "not_admitted",
                "not_run",
                EscapeOutcome::NotCheckable,
                "type_encoding_unavailable",
                &problem,
            ));
        }
        negative_space.push(format!("all escape classes: {problem}"));
        return finish(atom, z3_version, queries, negative_space);
    }

    let mut cfg = crate::verification::resource_limit::config();
    cfg.set_timeout_msec(timeout_ms);
    let ctx = setup_solver(&cfg);
    let vc = validation_ctx(&ctx, module_env, atom, false, false, false);

    // ---- query 1: requires satisfiability / contradiction shape ----
    let mut requires_skip: Option<String> = None;
    {
        let solver = Solver::new(&ctx);
        let mut env = seed_env(&vc, atom);
        match prepare(&vc, &solver, &mut env, atom, module_env) {
            Err(err) => {
                requires_skip = Some(err.clone());
            }
            Ok(ClauseSetup::NotCheckable(reason)) => {
                requires_skip = Some(reason);
            }
            Ok(ClauseSetup::Ready) => {
                let result =
                    check_with_deadline(&solver, &ctx, &vc.tracked_literals.borrow(), timeout_ms);
                let (outcome, classification, detail) = match result {
                    SatResult::Unsat => (
                        EscapeOutcome::CatalogedEscapeDetected,
                        "requires_unsatisfiable",
                        "no input satisfies the requires clause — every implementation vacuously \
                         passes because the precondition admits nothing; contradiction shape in the bounded fragment",
                    ),
                    SatResult::Sat => (
                        EscapeOutcome::NoCatalogedEscapeDetected,
                        "none",
                        "requires admits at least one input in the bounded fragment",
                    ),
                    SatResult::Unknown => (
                        EscapeOutcome::Unknown,
                        "solver_unknown",
                        "solver returned unknown within the resource bound — never read as pass or fail",
                    ),
                };
                queries.push(query_report(
                    "requires_satisfiability",
                    "admitted",
                    solver_status_name(result),
                    outcome,
                    classification,
                    detail,
                ));
            }
        }
    }
    if let Some(reason) = &requires_skip {
        queries.push(query_report(
            "requires_satisfiability",
            "not_admitted",
            "not_run",
            EscapeOutcome::NotCheckable,
            "clause_lowering_unavailable",
            reason,
        ));
        negative_space.push(format!("requires satisfiability unexamined: {reason}"));
    }

    // ---- query 2: universal triviality — does ensures constrain any output? ----
    {
        let trivially_degraded = requires_skip.is_some();
        let solver = Solver::new(&ctx);
        let mut env = seed_env(&vc, atom);
        if trivially_degraded {
            queries.push(query_report(
                "universal_triviality",
                "not_admitted",
                "not_run",
                EscapeOutcome::NotCheckable,
                "clause_lowering_unavailable",
                "requires lowering unavailable — triviality is meaningless without it",
            ));
            negative_space
                .push("universal triviality unexamined: requires unlowerable".to_string());
        } else {
            match prepare(&vc, &solver, &mut env, atom, module_env) {
                Err(err) => {
                    queries.push(query_report(
                        "universal_triviality",
                        "not_admitted",
                        "not_run",
                        EscapeOutcome::NotCheckable,
                        "clause_lowering_unavailable",
                        &err,
                    ));
                    negative_space.push(format!("universal triviality unexamined: {err}"));
                }
                Ok(ClauseSetup::NotCheckable(reason)) => {
                    queries.push(query_report(
                        "universal_triviality",
                        "not_admitted",
                        "not_run",
                        EscapeOutcome::NotCheckable,
                        "clause_lowering_unavailable",
                        &reason,
                    ));
                    negative_space.push(format!("universal triviality unexamined: {reason}"));
                }
                Ok(ClauseSetup::Ready) => {
                    // requires is already asserted; adding the NEGATED whole
                    // ensures and hitting unsat means no output can violate
                    // the spec — ensures constrains nothing under requires
                    // assert_negated_clause already applies the negation —
                    // passing the raw ensures text asserts requires ∧ ¬ensures
                    match assert_negated_clause(
                        &vc,
                        &solver,
                        &mut env,
                        atom,
                        atom.ensures.trim(),
                        "ensures",
                    ) {
                        Err(err) => {
                            queries.push(query_report(
                                "universal_triviality",
                                "not_admitted",
                                "not_run",
                                EscapeOutcome::NotCheckable,
                                "clause_lowering_unavailable",
                                &format!("ensures negation lowering failed: {err:?}"),
                            ));
                        }
                        Ok(ClauseLoweringOutcome::Skipped(warning)) => {
                            queries.push(query_report(
                                "universal_triviality",
                                "not_admitted",
                                "not_run",
                                EscapeOutcome::NotCheckable,
                                "clause_lowering_unavailable",
                                &format!("ensures outside the bounded fragment: {warning}"),
                            ));
                            negative_space
                                .push(format!("universal triviality unexamined: {warning}"));
                        }
                        Ok(ClauseLoweringOutcome::Applied) => {
                            let result = check_with_deadline(
                                &solver,
                                &ctx,
                                &vc.tracked_literals.borrow(),
                                timeout_ms,
                            );
                            let (outcome, classification, detail) = match result {
                                SatResult::Unsat => (
                                    EscapeOutcome::CatalogedEscapeDetected,
                                    "universal_triviality",
                                    "no output can violate the ensures clause under requires — the \
                                     postcondition constrains nothing and every output is admitted",
                                ),
                                SatResult::Sat => (
                                    EscapeOutcome::NoCatalogedEscapeDetected,
                                    "none",
                                    "at least one output violates ensures under requires — the \
                                     postcondition excludes something",
                                ),
                                SatResult::Unknown => (
                                    EscapeOutcome::Unknown,
                                    "solver_unknown",
                                    "solver returned unknown within the resource bound",
                                ),
                            };
                            queries.push(query_report(
                                "universal_triviality",
                                "admitted",
                                solver_status_name(result),
                                outcome,
                                classification,
                                detail,
                            ));
                        }
                    }
                }
            }
        }
    }

    // ---- query 3: never-success escape for ok: bool shaped result structs ----
    {
        let sdef = atom
            .return_type
            .as_deref()
            .and_then(|type_name| module_env.get_struct(type_name));
        let ok_shaped = sdef.map(|def| {
            def.fields
                .iter()
                .any(|field| field.name == "ok" && field.type_name == "bool")
        });
        match (sdef, ok_shaped) {
            (None, _) => {
                queries.push(query_report(
                    "never_success_escape",
                    "not_admitted",
                    "not_run",
                    EscapeOutcome::NotCheckable,
                    "result_shape_outside_catalog",
                    "return type is not a struct — the success-flag query does not apply and is \
                     never forced through",
                ));
                negative_space
                    .push("never-success escape unexamined: non-struct result shape".to_string());
            }
            (Some(_), Some(false)) | (Some(_), None) => {
                queries.push(query_report(
                    "never_success_escape",
                    "not_admitted",
                    "not_run",
                    EscapeOutcome::NotCheckable,
                    "result_shape_outside_catalog",
                    "result struct carries no `ok: bool` success flag — the query is never \
                     forced through a non-success-flag shape",
                ));
                negative_space.push(
                    "never-success escape unexamined: result struct has no ok: bool field"
                        .to_string(),
                );
            }
            (Some(_), Some(true)) => {
                let solver = Solver::new(&ctx);
                let mut env = seed_env(&vc, atom);
                let mut degraded: Option<String> = requires_skip.clone();
                if degraded.is_none() {
                    match prepare(&vc, &solver, &mut env, atom, module_env) {
                        Err(err) => degraded = Some(err),
                        Ok(ClauseSetup::NotCheckable(reason)) => degraded = Some(reason),
                        Ok(ClauseSetup::Ready) => {
                            if let Ok(Some(skip)) =
                                ensures_skip_reason(&vc, &solver, &mut env, atom)
                            {
                                degraded = Some(skip);
                            }
                        }
                    }
                }
                if let Some(reason) = degraded {
                    queries.push(query_report(
                        "never_success_escape",
                        "not_admitted",
                        "not_run",
                        EscapeOutcome::NotCheckable,
                        "clause_lowering_unavailable",
                        &reason,
                    ));
                    negative_space.push(format!("never-success escape unexamined: {reason}"));
                } else {
                    // fresh solver: requires ∧ ensures ∧ result.ok — unsat
                    // means no successful output satisfies the spec
                    let solver2 = Solver::new(&ctx);
                    let mut env2 = seed_env(&vc, atom);
                    let _ = prepare(&vc, &solver2, &mut env2, atom, module_env);
                    let mut ensures_applied = true;
                    for clause in split_top_level_conjunctions(&atom.ensures) {
                        if let Ok(ClauseLoweringOutcome::Skipped(_)) =
                            assert_clause(&vc, &solver2, &mut env2, atom, &clause, "ensures")
                        {
                            ensures_applied = false;
                        }
                    }
                    let ok_asserted =
                        assert_clause(&vc, &solver2, &mut env2, atom, "result.ok", "success flag");
                    if !ensures_applied
                        || !matches!(ok_asserted, Ok(ClauseLoweringOutcome::Applied))
                    {
                        queries.push(query_report(
                            "never_success_escape",
                            "not_admitted",
                            "not_run",
                            EscapeOutcome::NotCheckable,
                            "clause_lowering_unavailable",
                            "ensures or success-flag clause unlowerable in the bounded fragment",
                        ));
                    } else {
                        let result = check_with_deadline(
                            &solver2,
                            &ctx,
                            &vc.tracked_literals.borrow(),
                            timeout_ms,
                        );
                        let (outcome, classification, detail) = match result {
                            SatResult::Unsat => (
                                EscapeOutcome::CatalogedEscapeDetected,
                                "never_success_escape",
                                "no output with ok=true satisfies the spec — a never-success \
                                 implementation passes vacuously",
                            ),
                            SatResult::Sat => (
                                EscapeOutcome::NoCatalogedEscapeDetected,
                                "none",
                                "at least one successful output satisfies the specification",
                            ),
                            SatResult::Unknown => (
                                EscapeOutcome::Unknown,
                                "solver_unknown",
                                "solver returned unknown within the resource bound",
                            ),
                        };
                        queries.push(query_report(
                            "never_success_escape",
                            "admitted",
                            solver_status_name(result),
                            outcome,
                            classification,
                            detail,
                        ));
                    }
                }
            }
        }
    }

    // ---- query 4: constant-output degeneracy (narrow fragment) ----
    {
        let return_type = atom.return_type.as_deref().unwrap_or("");
        let scalar = matches!(return_type, "i64" | "bool" | "int");
        if !scalar {
            queries.push(query_report(
                "constant_output_degeneracy",
                "not_admitted",
                "not_run",
                EscapeOutcome::NotCheckable,
                "result_shape_outside_catalog",
                "constant-output query covers scalar int/bool results only in this catalog version",
            ));
            negative_space.push(format!(
                "constant-output degeneracy unexamined for return type '{return_type}'"
            ));
        } else if requires_skip.is_some() {
            queries.push(query_report(
                "constant_output_degeneracy",
                "not_admitted",
                "not_run",
                EscapeOutcome::NotCheckable,
                "clause_lowering_unavailable",
                "requires unlowerable",
            ));
        } else {
            let solver = Solver::new(&ctx);
            let mut env = seed_env(&vc, atom);
            let _ = prepare(&vc, &solver, &mut env, atom, module_env);
            let mut all_applied = true;
            for clause in split_top_level_conjunctions(&atom.ensures) {
                if let Ok(ClauseLoweringOutcome::Skipped(_)) =
                    assert_clause(&vc, &solver, &mut env, atom, &clause, "ensures")
                {
                    all_applied = false;
                }
            }
            if !all_applied {
                queries.push(query_report(
                    "constant_output_degeneracy",
                    "not_admitted",
                    "not_run",
                    EscapeOutcome::NotCheckable,
                    "clause_lowering_unavailable",
                    "ensures partially unlowerable — degeneracy would be measured against a \
                     weakened constraint set, never honest",
                ));
                negative_space.push(
                    "constant-output degeneracy unexamined: ensures partially unlowerable"
                        .to_string(),
                );
            } else {
                let first =
                    check_with_deadline(&solver, &ctx, &vc.tracked_literals.borrow(), timeout_ms);
                match first {
                    SatResult::Unknown => queries.push(query_report(
                        "constant_output_degeneracy",
                        "admitted",
                        "unknown",
                        EscapeOutcome::Unknown,
                        "solver_unknown",
                        "solver returned unknown within the resource bound",
                    )),
                    SatResult::Unsat => queries.push(query_report(
                        "constant_output_degeneracy",
                        "admitted",
                        "unsat",
                        EscapeOutcome::NotEstablished,
                        "infeasible_specification",
                        "requires and ensures admit no output at all — degeneracy is not \
                         established either way; the triviality/never-success classes cover this shape",
                    )),
                    SatResult::Sat => {
                        // exactly-one-output test: exclude the observed model value
                        let degenerate = probe_single_output(&ctx, &solver, &vc, atom, timeout_ms);
                        match degenerate {
                            SingleOutputProbe::Single => queries.push(query_report(
                                "constant_output_degeneracy",
                                "admitted",
                                "sat",
                                EscapeOutcome::CatalogedEscapeDetected,
                                "constant_output_degeneracy",
                                "exactly one output value satisfies the specification — the \
                                 postcondition degenerates to a constant lookup",
                            )),
                            SingleOutputProbe::Multiple => queries.push(query_report(
                                "constant_output_degeneracy",
                                "admitted",
                                "sat",
                                EscapeOutcome::NoCatalogedEscapeDetected,
                                "none",
                                "at least two distinct outputs satisfy the specification",
                            )),
                            SingleOutputProbe::Inconclusive => queries.push(query_report(
                                "constant_output_degeneracy",
                                "admitted",
                                "unknown",
                                EscapeOutcome::Unknown,
                                "solver_unknown",
                                "the exclusion query returned unknown or the model value was unreadable",
                            )),
                        }
                    }
                }
            }
        }
    }

    finish(atom, z3_version, queries, negative_space)
}

enum SingleOutputProbe {
    Single,
    Multiple,
    Inconclusive,
}

fn probe_single_output<'ctx>(
    ctx: &'ctx z3::Context,
    solver: &Solver<'ctx>,
    _vc: &super::translator::VCtx<'ctx>,
    atom: &Atom,
    timeout_ms: u64,
) -> SingleOutputProbe {
    let Some(model) = solver.get_model() else {
        return SingleOutputProbe::Inconclusive;
    };
    // read back the result symbol: scalar int/bool only (admission-gated)
    let return_type = atom.return_type.as_deref().unwrap_or("");
    let exclusion = if return_type == "bool" {
        // bool has only two values: degenerate iff the model value is forced;
        // probe by asserting the opposite boolean
        let result_ast = z3::ast::Bool::new_const(ctx, "result");
        match model.eval(&result_ast, true).and_then(|v| v.as_bool()) {
            Some(true) => "result == false".to_string(),
            Some(false) => "result == true".to_string(),
            None => return SingleOutputProbe::Inconclusive,
        }
    } else {
        let result_ast = z3::ast::Int::new_const(ctx, "result");
        match model.eval(&result_ast, true).and_then(|v| v.as_i64()) {
            Some(value) => format!("result != {value}"),
            None => return SingleOutputProbe::Inconclusive,
        }
    };
    // the exclusion clause is asserted through the same spec lowering so
    // encoding semantics match the original constraints
    solver.push();
    let vc2 = _vc;
    let mut env2 = super::spec_validation::seed_env(vc2, atom);
    let probe_outcome = match assert_clause(vc2, solver, &mut env2, atom, &exclusion, "exclusion") {
        Ok(ClauseLoweringOutcome::Applied) => {
            match check_with_deadline(solver, ctx, &vc2.tracked_literals.borrow(), timeout_ms) {
                SatResult::Unsat => SingleOutputProbe::Single,
                SatResult::Sat => SingleOutputProbe::Multiple,
                SatResult::Unknown => SingleOutputProbe::Inconclusive,
            }
        }
        _ => SingleOutputProbe::Inconclusive,
    };
    solver.pop(1);
    probe_outcome
}

fn finish(
    atom: &Atom,
    z3_version: String,
    queries: Vec<EscapeQueryReport>,
    negative_space: Vec<String>,
) -> EscapeAnalysisReport {
    let summary = if queries
        .iter()
        .any(|q| q.outcome == EscapeOutcome::CatalogedEscapeDetected)
    {
        EscapeOutcome::CatalogedEscapeDetected
    } else if queries.iter().any(|q| q.outcome == EscapeOutcome::Unknown) {
        EscapeOutcome::Unknown
    } else if queries
        .iter()
        .any(|q| q.outcome == EscapeOutcome::NotEstablished)
    {
        EscapeOutcome::NotEstablished
    } else if queries
        .iter()
        .any(|q| q.outcome == EscapeOutcome::NotCheckable)
    {
        EscapeOutcome::NotCheckable
    } else {
        // every admitted query reported no escape — bounded positive only
        EscapeOutcome::NoCatalogedEscapeDetected
    };
    EscapeAnalysisReport {
        schema: ESCAPE_ANALYSIS_SCHEMA.to_string(),
        catalog_version: ESCAPE_CATALOG_VERSION.to_string(),
        atom: atom.name.clone(),
        z3_version,
        queries,
        summary_outcome: summary,
        negative_space,
        trust_boundary: "spec-only cataloged escape analysis over a bounded fragment — \
            no_cataloged_escape_detected never implies non-vacuity, specification adequacy, \
            correctness, implementation approval, defect absence, semantic equivalence, or \
            intent fidelity; witness existence is satisfiability scaffolding only and no \
            implementation body or witness was consulted"
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_module, Item};

    fn atom_and_env(source: &str) -> (Atom, ModuleEnv) {
        let items = parse_module(source);
        let mut module_env = ModuleEnv::new();
        let mut found = None;
        for item in &items {
            match item {
                Item::StructDef(def) => module_env.register_struct(def),
                Item::TypeDef(def) => module_env.register_type(def),
                Item::Atom(atom) => {
                    module_env.register_atom(atom);
                    found = Some(atom.clone());
                }
                _ => {}
            }
        }
        (found.expect("source carries an atom"), module_env)
    }

    fn analyze(source: &str) -> EscapeAnalysisReport {
        let (atom, env) = atom_and_env(source);
        analyze_spec_escapes(&atom, &env, 2_000)
    }

    fn query<'a>(report: &'a EscapeAnalysisReport, name: &str) -> &'a EscapeQueryReport {
        report
            .queries
            .iter()
            .find(|q| q.query == name)
            .unwrap_or_else(|| panic!("query {name} present"))
    }

    const HEALTHY: &str = r#"
atom clamp_positive(x: i64) -> i64 {
    requires: x >= 0;
    ensures: result > x;
    body: { x + 1 }
}
"#;

    #[test]
    fn healthy_spec_reports_no_cataloged_escape_with_limits_intact() {
        let report = analyze(HEALTHY);
        assert_eq!(
            query(&report, "requires_satisfiability").outcome,
            EscapeOutcome::NoCatalogedEscapeDetected
        );
        assert_eq!(
            query(&report, "universal_triviality").outcome,
            EscapeOutcome::NoCatalogedEscapeDetected
        );
        // scalar results are admitted for the degeneracy query
        assert_eq!(
            query(&report, "constant_output_degeneracy").outcome,
            EscapeOutcome::NoCatalogedEscapeDetected
        );
        // non-struct result: never-success is honest negative space, never forced
        assert_eq!(
            query(&report, "never_success_escape").outcome,
            EscapeOutcome::NotCheckable
        );
        assert!(report
            .negative_space
            .iter()
            .any(|entry| entry.contains("never-success")));
    }

    #[test]
    fn contradictory_requires_is_cataloged_escape() {
        let report = analyze(
            r#"
atom impossible(x: i64) -> i64 {
    requires: x > 0 && x < 0;
    ensures: result > x;
    body: { x + 1 }
}
"#,
        );
        let q = query(&report, "requires_satisfiability");
        assert_eq!(q.outcome, EscapeOutcome::CatalogedEscapeDetected);
        assert_eq!(q.classification, "requires_unsatisfiable");
    }

    #[test]
    fn trivially_true_ensures_is_universal_triviality() {
        let report = analyze(
            r#"
atom trivial(x: i64) -> i64 {
    requires: x >= 0;
    ensures: true;
    body: { x }
}
"#,
        );
        let q = query(&report, "universal_triviality");
        assert_eq!(q.outcome, EscapeOutcome::CatalogedEscapeDetected);
        assert_eq!(q.classification, "universal_triviality");
    }

    #[test]
    fn discriminating_ensures_is_not_trivial() {
        let report = analyze(HEALTHY);
        assert_ne!(
            query(&report, "universal_triviality").classification,
            "universal_triviality"
        );
    }

    #[test]
    fn constant_output_spec_is_degenerate() {
        let report = analyze(
            r#"
atom always_forty_two(x: i64) -> i64 {
    requires: x >= 0;
    ensures: result == 42;
    body: { 42 }
}
"#,
        );
        let q = query(&report, "constant_output_degeneracy");
        assert_eq!(q.outcome, EscapeOutcome::CatalogedEscapeDetected);
        assert_eq!(q.classification, "constant_output_degeneracy");
    }

    #[test]
    fn never_success_escape_detected_for_ok_flag_struct() {
        let report = analyze(
            r#"
struct Outcome {
    ok: bool,
    value: i64
}
atom fallible(x: i64) -> Outcome {
    requires: x >= 0;
    ensures: result.ok == false;
    body: { Outcome { ok: false, value: 0 } }
}
"#,
        );
        let q = query(&report, "never_success_escape");
        assert_eq!(q.outcome, EscapeOutcome::CatalogedEscapeDetected, "{q:?}");
        assert_eq!(q.classification, "never_success_escape");
    }

    #[test]
    fn success_attainable_spec_is_no_escape() {
        let report = analyze(
            r#"
struct Outcome {
    ok: bool,
    value: i64
}
atom fallible(x: i64) -> Outcome {
    requires: x >= 0;
    ensures: result.ok == true && result.value >= 0;
    body: { Outcome { ok: true, value: x } }
}
"#,
        );
        let q = query(&report, "never_success_escape");
        assert_eq!(q.outcome, EscapeOutcome::NoCatalogedEscapeDetected, "{q:?}");
    }

    #[test]
    fn struct_without_ok_flag_is_never_forced_through() {
        let report = analyze(
            r#"
struct Plain {
    value: i64
}
atom plain(x: i64) -> Plain {
    requires: x >= 0;
    ensures: result.value >= 0;
    body: { Plain { value: x } }
}
"#,
        );
        let q = query(&report, "never_success_escape");
        assert_eq!(q.outcome, EscapeOutcome::NotCheckable);
        assert_eq!(q.classification, "result_shape_outside_catalog");
    }

    #[test]
    fn unknown_type_is_not_checkable_never_silent() {
        let report = analyze(
            r#"
atom mistyped(x: NoSuchType) -> i64 {
    requires: x >= 0;
    ensures: result >= 0;
    body: { 0 }
}
"#,
        );
        for q in &report.queries {
            assert_eq!(q.outcome, EscapeOutcome::NotCheckable, "{q:?}");
        }
        assert!(!report.negative_space.is_empty());
    }

    #[test]
    fn scalar_exclusion_for_non_scalar_result_is_coverage_metadata() {
        let report = analyze(
            r#"
struct Plain {
    value: i64
}
atom plain(x: i64) -> Plain {
    requires: x >= 0;
    ensures: result.value >= 0;
    body: { Plain { value: x } }
}
"#,
        );
        let q = query(&report, "constant_output_degeneracy");
        assert_eq!(q.outcome, EscapeOutcome::NotCheckable);
        assert_eq!(q.admission, "not_admitted");
    }

    #[test]
    fn repeated_runs_are_deterministic() {
        let first = analyze(HEALTHY);
        let second = analyze(HEALTHY);
        let a = serde_json::to_string(&first).unwrap();
        let b = serde_json::to_string(&second).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn body_identity_never_changes_analysis() {
        // same spec, different bodies — spec-only analysis is body-independent
        let variant = HEALTHY.replace("x + 1", "x + 2 - 1");
        let a = serde_json::to_string(&analyze(HEALTHY)).unwrap();
        let b = serde_json::to_string(&analyze(&variant)).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn output_uses_honest_vocabulary_only() {
        let json = serde_json::to_string(&analyze(HEALTHY)).unwrap();
        for forbidden in [
            "non_vacuous",
            "non-vacuous",
            "adequate",
            "adequacy",
            "correctness",
            "approved",
            "semantic_equivalence",
            "intent_fidelity",
        ] {
            // adequacy/correctness may appear only inside the trust_boundary
            // negation text — the machine-readable outcome fields never carry them
            assert!(
                !json.contains(&format!("\"outcome\":\"{forbidden}\"")),
                "forbidden outcome vocabulary: {forbidden}"
            );
        }
        assert!(json.contains("no_cataloged_escape_detected"));
    }

    #[test]
    fn strongest_positive_is_bounded_positive_only() {
        let report = analyze(HEALTHY);
        // never_success is not checkable here, so summary must NOT be the
        // strongest positive — coverage limits stay visible in the roll-up
        assert_eq!(report.summary_outcome, EscapeOutcome::NotCheckable);
    }
}
