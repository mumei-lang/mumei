use crate::hir::lower_atom_to_hir_with_env;
use crate::parser::{parse_atom_body_checked, Atom, Expr, Op, Param, Stmt, TrustLevel};
use crate::structured_feedback::{
    OutcomeClass, RepairCandidate, RepairCandidateKind, RepairValidationStatus, StructuredFeedback,
};
use crate::verification::{
    phase_artifacts, resource_limit, take_solver_runtime, verify_with_verification_config,
    with_verifier_resource_limit, with_visualizer_report_capture, ModuleEnv, VerificationConfig,
};
use serde_json::{Map, Value};
use std::num::NonZeroU32;

const MAX_INPUTS: usize = 4;
const MAX_CANDIDATES: usize = 8;
const MAX_SCALAR_SOURCE_BYTES: usize = 512;
const VALIDATION_TIMEOUT_MS: u64 = 250;
const VALIDATION_RESOURCE_LIMIT: NonZeroU32 = NonZeroU32::new(50_000).unwrap();

/// Enrich a refutation with bounded, advisory requires-clause experiments.
pub fn search(
    feedback: &mut StructuredFeedback,
    atom: &Atom,
    counterexample: Option<&Map<String, Value>>,
    module_env: &ModuleEnv,
    config: &VerificationConfig,
) {
    if feedback.outcome_class != OutcomeClass::Refuted || !is_small_scalar(atom) {
        return;
    }
    let error_type = feedback.error_type.as_deref();
    if !matches!(
        error_type,
        Some("division_by_zero" | "postcondition_violated" | "precondition_violated")
    ) {
        return;
    }
    let model_value = |name: &str| {
        feedback
            .reconstruction_loss
            .as_ref()
            .and_then(|loss| loss.counter_example.get(name))
            .or_else(|| counterexample.and_then(|values| values.get(name)))
            .and_then(scalar_value)
    };
    let inputs = atom
        .params
        .iter()
        .filter_map(|param| {
            let name = param.name.as_str();
            let value = model_value(name).or_else(|| {
                feedback.violated_constraints.iter().find_map(|constraint| {
                    (constraint["param"].as_str() == Some(name))
                        .then(|| scalar_value(&constraint["value"]))
                        .flatten()
                })
            })?;
            Some((name, value))
        })
        .collect::<Vec<_>>();

    let mut candidates = if error_type == Some("division_by_zero") {
        let mut divisors = Vec::new();
        if let Ok(body) = parse_atom_body_checked(atom) {
            collect_divisors_from_stmt(&body, &mut divisors);
            divisors.sort_unstable();
            divisors.dedup();
        }
        atom.params
            .iter()
            .filter(|param| {
                let name = param.name.as_str();
                divisors.iter().any(|divisor| divisor == name)
                    && (model_value(name) == Some(0)
                        || (divisors.len() == 1 && model_value("divisor") == Some(0)))
            })
            .map(|param| {
                requires_candidate(
                    atom,
                    RepairCandidateKind::AddDomainGuard,
                    format!("{} != 0", param.name),
                    "Exclude a zero divisor from the input domain.",
                )
            })
            .collect()
    } else {
        scalar_requirements(atom, &inputs)
    };
    candidates.truncate(MAX_CANDIDATES);
    validate_requires(&mut candidates, atom, module_env, config);

    if error_type == Some("postcondition_violated")
        && !inputs.is_empty()
        && inputs.len() == atom.params.len()
        && candidates
            .iter()
            .all(|candidate| candidate.validation != RepairValidationStatus::Validated)
    {
        let original = feedback.failed_clause.as_deref().unwrap_or(&atom.ensures);
        let example = inputs
            .iter()
            .map(|(name, value)| format!("{name} == {value}"))
            .collect::<Vec<_>>()
            .join(" && ");
        candidates.push(RepairCandidate {
            kind: RepairCandidateKind::PostconditionWeakeningReview,
            clause: format!("({original}) || ({example})"),
            rationale: "Exception for the observed inputs; confirm intended behavior before changing the guarantee."
                .into(),
            weakens_contract: true,
            review_only: true,
            validation: RepairValidationStatus::NotValidated,
            original_clause: Some(original.to_owned()),
        });
    }

    if let Some(triage) = feedback.failure_triage.as_mut() {
        triage.set_repair_candidates(candidates);
    }
}

fn is_small_scalar(atom: &Atom) -> bool {
    atom.trust_level == TrustLevel::Verified
        && (1..=MAX_INPUTS).contains(&atom.params.len())
        && atom.params.iter().all(|param: &Param| {
            matches!(param.type_name.as_deref(), None | Some("i64"))
                && !param.consume
                && !param.is_ref
                && !param.is_ref_mut
                && !param.has_callback_contract()
        })
        && matches!(atom.return_type.as_deref(), None | Some("i64" | "bool"))
        && atom.effects.is_empty()
        && atom.resources.is_empty()
        && atom.type_params.is_empty()
        && atom.clause_modes.is_empty()
        && atom.forall_constraints.is_empty()
        && atom.body_expr.len() + atom.requires.len() + atom.ensures.len()
            <= MAX_SCALAR_SOURCE_BYTES
}

fn scalar_value(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|value| *value != i64::MIN)
}

fn collect_divisors_from_stmt(stmt: &Stmt, divisors: &mut Vec<String>) {
    match stmt {
        Stmt::Expr(expr, _) => collect_divisors(expr, divisors),
        Stmt::Block(stmts, _) => {
            for stmt in stmts {
                collect_divisors_from_stmt(stmt, divisors);
            }
        }
        _ => {}
    }
}

fn collect_divisors(expr: &Expr, divisors: &mut Vec<String>) {
    match expr {
        Expr::BinaryOp(left, op, right) => {
            if let (Op::Div | Op::Rem, Expr::Variable(name)) = (op, right.as_ref()) {
                divisors.push(name.clone());
            }
            collect_divisors(left, divisors);
            collect_divisors(right, divisors);
        }
        Expr::Paren(inner) => collect_divisors(inner, divisors),
        Expr::Block(stmt) => collect_divisors_from_stmt(stmt, divisors),
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_divisors(cond, divisors);
            collect_divisors_from_stmt(then_branch, divisors);
            collect_divisors_from_stmt(else_branch, divisors);
        }
        _ => {}
    }
}

fn scalar_requirements(atom: &Atom, inputs: &[(&str, i64)]) -> Vec<RepairCandidate> {
    let mut candidates = Vec::new();
    for (index, &(left, left_value)) in inputs.iter().enumerate() {
        for &(right, right_value) in &inputs[index + 1..] {
            if left_value == right_value {
                continue;
            }
            let (greater, lesser) = if left_value > right_value {
                (left, right)
            } else {
                (right, left)
            };
            candidates.push(requires_candidate(
                atom,
                RepairCandidateKind::AddPrecondition,
                format!("{greater} <= {lesser}"),
                "Test an input ordering that excludes the counterexample.",
            ));
        }
    }
    for &(name, value) in inputs {
        if value < 0 {
            candidates.push(requires_candidate(
                atom,
                RepairCandidateKind::AddPrecondition,
                format!("{name} >= 0"),
                "Test a nonnegative input bound that excludes the counterexample.",
            ));
        }
    }
    candidates
}

fn requires_candidate(
    atom: &Atom,
    kind: RepairCandidateKind,
    clause: String,
    rationale: &str,
) -> RepairCandidate {
    RepairCandidate {
        kind,
        clause,
        rationale: rationale.to_owned(),
        weakens_contract: false,
        review_only: false,
        validation: RepairValidationStatus::NotValidated,
        original_clause: Some(atom.requires.clone()),
    }
}

fn validate_requires(
    candidates: &mut [RepairCandidate],
    atom: &Atom,
    module_env: &ModuleEnv,
    config: &VerificationConfig,
) {
    if candidates.is_empty() {
        return;
    }
    let Ok(output_dir) = tempfile::tempdir() else {
        return;
    };
    let validation_config = VerificationConfig {
        timeout_ms: if config.timeout_ms == 0 {
            VALIDATION_TIMEOUT_MS
        } else {
            config.timeout_ms.min(VALIDATION_TIMEOUT_MS)
        },
        ignore_ambient_verification_timeout: true,
        property_based_test: None,
        enable_vacuity_check: false,
        ..config.clone()
    };
    let limit = resource_limit::report().map_or(VALIDATION_RESOURCE_LIMIT, |current| {
        current.limit.min(VALIDATION_RESOURCE_LIMIT)
    });
    let _suspension = phase_artifacts::suspend_capture();
    for candidate in candidates {
        let mut experiment = atom.clone();
        experiment.requires = format!("({}) && ({})", atom.requires, candidate.clause);
        let hir = lower_atom_to_hir_with_env(&experiment, Some(module_env));
        let ((result, report), _) = with_verifier_resource_limit(Some(limit), || {
            with_visualizer_report_capture(true, || {
                verify_with_verification_config(
                    &hir,
                    output_dir.path(),
                    module_env,
                    &validation_config,
                )
            })
        });
        let _ = take_solver_runtime(&experiment.name);
        candidate.validation = if result.is_ok()
            && report.is_some_and(|report| {
                report["status"] == "success"
                    && report["skipped_clauses"].as_u64().unwrap_or(0) == 0
            }) {
            RepairValidationStatus::Validated
        } else {
            RepairValidationStatus::Rejected
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_module, Item};
    use crate::reconstruction_loss::ReconstructionLoss;
    use crate::verification::MumeiError;
    use serde_json::json;

    fn parse_atom(source: &str) -> Atom {
        parse_module(source)
            .into_iter()
            .find_map(|item| match item {
                Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("parse repair test atom")
    }

    #[test]
    fn validates_ordering_and_divisor_guards_without_modifying_original_atom() {
        for (source, clause, kind) in [
            (
                "atom withdraw(balance: i64, amount: i64) -> i64
                 requires: balance >= 0 && amount >= 0;
                 ensures: result >= 0; effects: []; body: balance - amount;",
                "amount <= balance",
                RepairCandidateKind::AddPrecondition,
            ),
            (
                "atom div(a: i64, b: i64) -> i64
                 requires: true; ensures: true; effects: []; body: a / b;",
                "b != 0",
                RepairCandidateKind::AddDomainGuard,
            ),
        ] {
            let atom = parse_atom(source);
            let original = (
                atom.requires.clone(),
                atom.ensures.clone(),
                atom.body_expr.clone(),
            );
            let env = ModuleEnv::new();
            let config = VerificationConfig::default();
            let dir = tempfile::tempdir().unwrap();
            let hir = lower_atom_to_hir_with_env(&atom, Some(&env));
            let (result, report) = with_visualizer_report_capture(true, || {
                verify_with_verification_config(&hir, dir.path(), &env, &config)
            });
            let MumeiError::VerificationError { counterexample, .. } = result.unwrap_err() else {
                panic!("expected refutation");
            };
            let mut feedback = StructuredFeedback::from_report(&report.unwrap());
            assert_eq!(feedback.outcome_class, OutcomeClass::Refuted);
            search(
                &mut feedback,
                &atom,
                counterexample.as_ref().and_then(Value::as_object),
                &env,
                &config,
            );
            let triage = feedback.failure_triage.unwrap();
            assert!(
                triage.repair_candidates.iter().any(|candidate| {
                    candidate.clause == clause
                        && candidate.kind == kind
                        && candidate.validation == RepairValidationStatus::Validated
                        && candidate.original_clause.as_deref() == Some(original.0.as_str())
                        && !candidate.weakens_contract
                        && !candidate.review_only
                }),
                "{triage:?}"
            );
            assert!(!triage.weakening_warning);
            assert_eq!((atom.requires, atom.ensures, atom.body_expr), original);
        }
    }

    #[test]
    fn contradictory_candidate_is_rejected_and_weaker_guarantee_is_review_only() {
        let atom = parse_atom(
            "atom f(x: i64) -> i64
             requires: x < 0; ensures: result < 0; effects: []; body: x + 1;",
        );
        let loss = ReconstructionLoss::from_counter_example(
            atom.ensures.clone(),
            [("x".to_string(), json!(-1))].into(),
        );
        let mut feedback = StructuredFeedback::verification_failed(
            Some("postcondition_violated".into()),
            None,
            Some(loss),
            None,
        );
        search(
            &mut feedback,
            &atom,
            None,
            &ModuleEnv::new(),
            &VerificationConfig::default(),
        );
        let triage = feedback.failure_triage.unwrap();
        let [strengthening, weakening] = triage.repair_candidates.as_slice() else {
            panic!("expected a rejected strengthening and a review candidate: {triage:?}");
        };
        assert_eq!(strengthening.clause, "x >= 0");
        assert_eq!(strengthening.validation, RepairValidationStatus::Rejected);
        assert_eq!(
            weakening.kind,
            RepairCandidateKind::PostconditionWeakeningReview
        );
        assert_eq!(weakening.clause, "(result < 0) || (x == -1)");
        assert_eq!(weakening.original_clause.as_deref(), Some("result < 0"));
        assert_eq!(weakening.validation, RepairValidationStatus::NotValidated);
        assert!(weakening.weakens_contract && weakening.review_only);
        assert!(triage.weakening_warning && triage.requires_human_review);
    }

    #[test]
    fn missing_or_inconclusive_evidence_does_not_propose_repairs() {
        let atom = parse_atom(
            "atom f(x: i64) -> i64
             requires: true; ensures: result >= 0; effects: []; body: x;",
        );
        let counterexample = json!({"x": -1});
        for outcome in [
            OutcomeClass::Refuted,
            OutcomeClass::Unknown,
            OutcomeClass::Timeout,
            OutcomeClass::ResourceLimit,
            OutcomeClass::UnsupportedFragment,
            OutcomeClass::EncodingError,
        ] {
            let mut feedback = StructuredFeedback::verification_failed(
                Some("postcondition_violated".into()),
                None,
                None,
                None,
            );
            feedback.set_outcome_class(outcome);
            search(
                &mut feedback,
                &atom,
                (outcome != OutcomeClass::Refuted).then(|| counterexample.as_object().unwrap()),
                &ModuleEnv::new(),
                &VerificationConfig::default(),
            );
            assert!(feedback
                .failure_triage
                .unwrap()
                .repair_candidates
                .is_empty());
        }
    }
}
