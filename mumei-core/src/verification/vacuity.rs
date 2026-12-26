use crate::controls::{mutate_at_site, site_mutants, MutationKind};
use crate::hir::{lower_stmt_with_env, HirAtom};
use crate::mir::{lower_hir_to_mir_with_env, MirBody};
use crate::parser::{Atom, Op};
use crate::verification::executor::{verify_inner_for_vacuity, VerifyInnerOptions};
use crate::verification::module_env::ModuleEnv;
use crate::verification::mutation::{MutationOperator, MutationResult};
use crate::verification::types::{MumeiError, VerdictKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct VacuityCheckResult {
    pub is_vacuous: bool,
    pub mutation_results: Vec<MutationResult>,
    pub vacuous_mutations: Vec<MutationOperator>,
    pub total_mutations_tested: usize,
    pub killed_mutations: usize,
    pub survived_mutations: usize,
    pub unanalyzable_mutations: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VacuityError {
    pub atom_name: String,
    pub reason: String,
    pub vacuous_mutations: Vec<MutationOperator>,
}

pub fn check_spec_vacuity_for_hir(
    atom: &Atom,
    hir_atom: &HirAtom,
    mir_body: &MirBody,
    module_env: &ModuleEnv,
    max_mutations: usize,
    timeout_ms: u64,
) -> Result<VacuityCheckResult, VacuityError> {
    let options = VerifyInnerOptions::for_vacuity(timeout_ms);
    check_spec_vacuity_for_hir_with_options(
        atom,
        hir_atom,
        mir_body,
        module_env,
        max_mutations,
        &options,
    )
}

pub(crate) fn check_spec_vacuity_for_hir_with_options(
    atom: &Atom,
    hir_atom: &HirAtom,
    _mir_body: &MirBody,
    module_env: &ModuleEnv,
    max_mutations: usize,
    options: &VerifyInnerOptions<'_>,
) -> Result<VacuityCheckResult, VacuityError> {
    let mutants = site_mutants(&hir_atom.body_stmt)
        .into_iter()
        .take(max_mutations)
        .collect::<Vec<_>>();
    let total_mutations_tested = mutants.len();
    let mut mutation_results = Vec::with_capacity(mutants.len());
    let mut vacuous_mutations = Vec::new();
    let mut surviving_ids = Vec::new();
    let mut killed_mutations = 0;
    let mut unanalyzable_mutations = 0;

    for mutant in mutants {
        let operator = mutation_operator(&mutant.kind);
        // Single-site mutations preserve identifiers, and spurious replay reads body_stmt.
        let mut mutated_hir = hir_atom.clone();
        let changed = mutate_at_site(&mut mutated_hir.body_stmt, mutant.site, &mutant.kind);
        if changed {
            mutated_hir.body = lower_stmt_with_env(&mutated_hir.body_stmt, Some(module_env));
        }
        let mutated_body = lower_hir_to_mir_with_env(&mutated_hir, Some(module_env));
        let outcome = if !changed {
            MutantOutcome::Unanalyzable
        } else {
            match tempfile::tempdir() {
                Ok(output_dir) => classify_verification_result(verify_inner_for_vacuity(
                    &mutated_hir,
                    output_dir.path(),
                    module_env,
                    options,
                )),
                Err(_) => MutantOutcome::Unanalyzable,
            }
        };

        match outcome {
            MutantOutcome::Killed => killed_mutations += 1,
            MutantOutcome::Survived => {
                vacuous_mutations.push(operator.clone());
                surviving_ids.push(mutant.id.clone());
            }
            MutantOutcome::Unanalyzable => unanalyzable_mutations += 1,
        }
        mutation_results.push(MutationResult {
            operator,
            location: format!("mir_body_{}:{}", atom.name, mutant.id),
            mutated_body,
            verification_passed: outcome == MutantOutcome::Survived,
        });
    }

    let result = finish_verified_mutants(
        atom,
        mutation_results,
        vacuous_mutations,
        total_mutations_tested,
        killed_mutations,
        surviving_ids,
        unanalyzable_mutations,
    );
    if let Ok(result) = &result {
        if let Some(warning) = inconclusive_warning(
            &atom.name,
            result.total_mutations_tested,
            result.killed_mutations,
            result.unanalyzable_mutations,
        ) {
            eprintln!("{warning}");
        }
    }
    result
}

fn mutation_operator(kind: &MutationKind) -> MutationOperator {
    match kind {
        MutationKind::BinaryOp(op) => MutationOperator::BinaryOpFlip(op.clone()),
        MutationKind::ConditionFlip(op) => MutationOperator::ConditionFlip(op.clone()),
        MutationKind::ArrayIndex => MutationOperator::ArrayIndexOffset(1),
        MutationKind::ConstantZero => MutationOperator::ConstantZero,
        MutationKind::ConstantOne => MutationOperator::ConstantOne,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MutantOutcome {
    Killed,
    Survived,
    Unanalyzable,
}

fn classify_verification_result(result: Result<(), MumeiError>) -> MutantOutcome {
    match result {
        Ok(()) => MutantOutcome::Survived,
        Err(error) if error.verdict() == Some(VerdictKind::Rejected) => MutantOutcome::Killed,
        Err(_) => MutantOutcome::Unanalyzable,
    }
}

fn finish_verified_mutants(
    atom: &Atom,
    mutation_results: Vec<MutationResult>,
    vacuous_mutations: Vec<MutationOperator>,
    total_mutations_tested: usize,
    killed_mutations: usize,
    surviving_ids: Vec<String>,
    unanalyzable_mutations: usize,
) -> Result<VacuityCheckResult, VacuityError> {
    if surviving_ids.is_empty() {
        Ok(VacuityCheckResult {
            is_vacuous: false,
            mutation_results,
            vacuous_mutations,
            total_mutations_tested,
            killed_mutations,
            survived_mutations: 0,
            unanalyzable_mutations,
        })
    } else {
        Err(VacuityError {
            atom_name: atom.name.clone(),
            reason: format!(
                "Specification is vacuous: surviving mutants [{}]; tested {}, killed {}, unanalyzable {}.",
                surviving_ids.join(", "),
                total_mutations_tested,
                killed_mutations,
                unanalyzable_mutations
            ),
            vacuous_mutations,
        })
    }
}

fn inconclusive_warning(
    atom_name: &str,
    tested: usize,
    killed: usize,
    unanalyzable: usize,
) -> Option<String> {
    (killed == 0 && unanalyzable > 0).then(|| {
        format!(
            "warning: vacuity check for '{atom_name}' was inconclusive: tested {tested}, killed {killed}, unanalyzable {unanalyzable}"
        )
    })
}

pub(crate) fn flip_binary_op(op: &Op) -> Op {
    match op {
        Op::Add => Op::Sub,
        Op::Sub => Op::Add,
        Op::Mul => Op::Div,
        Op::Div => Op::Mul,
        Op::Rem => Op::Div,
        Op::Pow => Op::Pow,
        Op::Lt => Op::Ge,
        Op::Le => Op::Gt,
        Op::Gt => Op::Le,
        Op::Ge => Op::Lt,
        Op::Eq => Op::Neq,
        Op::Neq => Op::Eq,
        Op::And => Op::Or,
        Op::Or => Op::And,
        Op::Implies => Op::And,
        Op::BitAnd => Op::BitOr,
        Op::BitOr => Op::BitAnd,
        Op::BitXor => Op::BitAnd,
        Op::Shl => Op::Shr,
        Op::Shr => Op::Shl,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::lower_atom_to_hir_with_env;
    use crate::mir::{lower_hir_to_mir, lower_hir_to_mir_with_env};
    use crate::parser::{parse_atom, parse_body_expr, parse_module, Item};

    #[test]
    fn shared_site_generator_includes_array_index_mutants() {
        let mutants = site_mutants(&parse_body_expr("items[index]"));
        assert!(mutants
            .iter()
            .any(|mutant| mutant.id.starts_with("array-index:+1@")));
    }

    #[test]
    fn trivial_contract_reports_surviving_mutant_ids_and_counts() {
        let atom = parse_atom(
            r#"
atom evasive(x: i64) -> i64
  requires: true;
  ensures: true;
  body: x + 1;
"#,
        );
        let mut module_env = ModuleEnv::new();
        module_env.register_atom(&atom);
        let hir_atom = lower_atom_to_hir_with_env(&atom, Some(&module_env));
        let mir_body = lower_hir_to_mir(&hir_atom);

        let err = check_spec_vacuity_for_hir(&atom, &hir_atom, &mir_body, &module_env, 10, 1000)
            .unwrap_err();
        assert_eq!(err.atom_name, "evasive");
        assert!(err.reason.contains("constant:1->0@"));
        assert!(err.reason.contains("tested "));
        assert!(err.reason.contains("killed "));
        assert!(err.reason.contains("unanalyzable "));
        assert!(!err.vacuous_mutations.is_empty());
    }

    #[test]
    fn meaningful_postcondition_kills_mutated_implementations() {
        let atom = parse_atom(
            r#"
atom increment(x: i64) -> i64
  requires: true;
  ensures: result == x + 1;
  body: x + 1;
"#,
        );
        let mut module_env = ModuleEnv::new();
        module_env.register_atom(&atom);
        let hir_atom = lower_atom_to_hir_with_env(&atom, Some(&module_env));
        let mir_body = lower_hir_to_mir(&hir_atom);

        let result =
            check_spec_vacuity_for_hir(&atom, &hir_atom, &mir_body, &module_env, 10, 1000).unwrap();
        assert!(!result.is_vacuous);
        assert_eq!(result.survived_mutations, 0);
        assert!(result.killed_mutations > 0);
    }

    #[test]
    fn returned_mutated_mir_resolves_type_alias_parameters() {
        let items = parse_module(
            r#"
type Quantity = i64;
atom increment(x: Quantity) -> Quantity
  requires: true;
  ensures: result == x + 1;
  body: x + 1;
"#,
        );
        let atom = items
            .iter()
            .find_map(|item| match item {
                Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("atom");
        let mut module_env = ModuleEnv::new();
        for item in &items {
            match item {
                Item::Atom(atom) => module_env.register_atom(atom),
                Item::TypeDef(alias) => module_env.register_type(alias),
                _ => {}
            }
        }
        let hir_atom = lower_atom_to_hir_with_env(atom, Some(&module_env));
        let original_mir = lower_hir_to_mir_with_env(&hir_atom, Some(&module_env));
        let mutant = site_mutants(&hir_atom.body_stmt)
            .into_iter()
            .next()
            .expect("site mutant");
        let mutant_id = mutant.id.clone();
        let mut expected_hir = hir_atom.clone();
        assert!(mutate_at_site(
            &mut expected_hir.body_stmt,
            mutant.site,
            &mutant.kind
        ));
        expected_hir.body = lower_stmt_with_env(&expected_hir.body_stmt, Some(&module_env));
        let expected_mir = lower_hir_to_mir_with_env(&expected_hir, Some(&module_env));
        assert_ne!(expected_mir, lower_hir_to_mir(&expected_hir));

        let result =
            check_spec_vacuity_for_hir(atom, &hir_atom, &original_mir, &module_env, 10, 1000)
                .expect("verified mutants");
        let returned_mir = &result
            .mutation_results
            .iter()
            .find(|result| result.location.ends_with(&mutant_id))
            .expect("matching mutation result")
            .mutated_body;
        assert_eq!(returned_mir, &expected_mir);
    }

    #[test]
    fn inconclusive_verdict_is_unanalyzable_and_does_not_fail() {
        let error =
            MumeiError::verification("solver unknown").with_verdict(VerdictKind::Inconclusive);
        assert_eq!(
            classify_verification_result(Err(error)),
            MutantOutcome::Unanalyzable
        );

        let atom = parse_atom(
            r#"
atom unknown(x: i64) -> i64
  requires: true;
  ensures: true;
  body: x;
"#,
        );
        let result =
            finish_verified_mutants(&atom, Vec::new(), Vec::new(), 2, 0, Vec::new(), 2).unwrap();
        assert!(!result.is_vacuous);
        assert_eq!(result.killed_mutations, 0);
        assert_eq!(result.unanalyzable_mutations, 2);
        assert!(inconclusive_warning(
            &atom.name,
            result.total_mutations_tested,
            result.killed_mutations,
            result.unanalyzable_mutations
        )
        .unwrap()
        .contains("was inconclusive"));
    }

    fn run_vacuity_on_source(
        source: &str,
        max_mutations: usize,
    ) -> Result<VacuityCheckResult, VacuityError> {
        let atom = parse_atom(source);
        let mut module_env = ModuleEnv::new();
        module_env.register_atom(&atom);
        let hir_atom = lower_atom_to_hir_with_env(&atom, Some(&module_env));
        let mir_body = lower_hir_to_mir_with_env(&hir_atom, Some(&module_env));
        check_spec_vacuity_for_hir(
            &atom,
            &hir_atom,
            &mir_body,
            &module_env,
            max_mutations,
            1000,
        )
    }

    #[test]
    fn non_trivial_tautology_postconditions_are_rejected_as_vacuous() {
        for (name, source) in [
            (
                "reflexive_result",
                r#"
atom reflexive_result(x: i64) -> i64
  requires: x >= 0;
  ensures: result == result;
  body: x + 1;
"#,
            ),
            (
                "reflexive_param",
                r#"
atom reflexive_param(x: i64) -> i64
  requires: true;
  ensures: x == x;
  body: x + 1;
"#,
            ),
        ] {
            let err = run_vacuity_on_source(source, 10).unwrap_err();
            assert_eq!(err.atom_name, name);
            assert!(!err.vacuous_mutations.is_empty());
            assert!(err.reason.contains("surviving mutants"));
            assert!(err.reason.contains("killed 0"));
        }
    }

    #[test]
    fn weak_postcondition_reports_mixed_killed_and_surviving_mutants() {
        let err = run_vacuity_on_source(
            r#"
atom weak_inc(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= 0;
  body: x + 1;
"#,
            10,
        )
        .unwrap_err();
        assert_eq!(err.atom_name, "weak_inc");
        assert!(err.reason.contains("constant:1->0@"));
        assert!(err.reason.contains("killed 1"));
        assert!(!err.vacuous_mutations.is_empty());
    }

    #[test]
    fn max_mutations_budget_caps_tested_mutants() {
        let source = r#"
atom inc(x: i64) -> i64
  requires: true;
  ensures: result == x + 1;
  body: x + 1;
"#;
        let zero = run_vacuity_on_source(source, 0).unwrap();
        assert!(!zero.is_vacuous);
        assert_eq!(zero.total_mutations_tested, 0);
        assert_eq!(zero.killed_mutations, 0);
        assert_eq!(zero.survived_mutations, 0);
        assert_eq!(zero.unanalyzable_mutations, 0);
        assert!(zero.mutation_results.is_empty());

        let one = run_vacuity_on_source(source, 1).unwrap();
        assert!(!one.is_vacuous);
        assert_eq!(one.total_mutations_tested, 1);
        assert_eq!(one.killed_mutations, 1);
        assert_eq!(one.survived_mutations, 0);
        assert_eq!(one.mutation_results.len(), 1);
        assert!(one.mutation_results[0]
            .location
            .starts_with("mir_body_inc:"));
        assert!(!one.mutation_results[0].verification_passed);
    }

    #[test]
    fn atom_without_mutation_sites_passes_with_zero_counts() {
        let result = run_vacuity_on_source(
            r#"
atom identity(x: i64) -> i64
  requires: true;
  ensures: result == x;
  body: x;
"#,
            10,
        )
        .unwrap();
        assert!(!result.is_vacuous);
        assert_eq!(result.total_mutations_tested, 0);
        assert_eq!(result.killed_mutations, 0);
        assert_eq!(result.survived_mutations, 0);
        assert_eq!(result.unanalyzable_mutations, 0);
        assert!(result.mutation_results.is_empty());
    }

    #[test]
    fn condition_flip_mutants_killed_by_strong_spec_and_survive_weak_spec() {
        let strong = run_vacuity_on_source(
            r#"
atom sign_bit(x: i64) -> i64
  requires: true;
  ensures: (x > 0 && result == 1) || (x <= 0 && result == 0);
  body: if x > 0 { 1 } else { 0 };
"#,
            10,
        )
        .unwrap();
        assert!(!strong.is_vacuous);
        assert!(strong.killed_mutations > 0);
        assert_eq!(strong.survived_mutations, 0);
        assert!(strong.mutation_results.iter().any(|r| {
            matches!(r.operator, MutationOperator::ConditionFlip(_)) && !r.verification_passed
        }));

        let weak_err = run_vacuity_on_source(
            r#"
atom sign_bit_weak(x: i64) -> i64
  requires: true;
  ensures: result >= 0;
  body: if x > 0 { 1 } else { 0 };
"#,
            10,
        )
        .unwrap_err();
        assert_eq!(weak_err.atom_name, "sign_bit_weak");
        assert!(weak_err
            .vacuous_mutations
            .iter()
            .any(|op| matches!(op, MutationOperator::ConditionFlip(_))));
    }

    #[test]
    fn classify_verification_result_covers_all_verdict_kinds() {
        assert_eq!(
            classify_verification_result(Ok(())),
            MutantOutcome::Survived
        );
        assert_eq!(
            classify_verification_result(Err(
                MumeiError::verification("failed").with_verdict(VerdictKind::Rejected)
            )),
            MutantOutcome::Killed
        );
        assert_eq!(
            classify_verification_result(Err(
                MumeiError::verification("timeout").with_verdict(VerdictKind::Inconclusive)
            )),
            MutantOutcome::Unanalyzable
        );
        assert_eq!(
            classify_verification_result(Err(MumeiError::verification("no verdict"))),
            MutantOutcome::Unanalyzable
        );
    }

    #[test]
    fn mutation_operator_maps_every_mutation_kind() {
        assert_eq!(
            mutation_operator(&MutationKind::BinaryOp(Op::Add)),
            MutationOperator::BinaryOpFlip(Op::Add)
        );
        assert_eq!(
            mutation_operator(&MutationKind::ConditionFlip(Op::Lt)),
            MutationOperator::ConditionFlip(Op::Lt)
        );
        assert_eq!(
            mutation_operator(&MutationKind::ArrayIndex),
            MutationOperator::ArrayIndexOffset(1)
        );
        assert_eq!(
            mutation_operator(&MutationKind::ConstantZero),
            MutationOperator::ConstantZero
        );
        assert_eq!(
            mutation_operator(&MutationKind::ConstantOne),
            MutationOperator::ConstantOne
        );
    }

    #[test]
    fn inconclusive_warning_triggers_only_when_zero_killed_and_some_unanalyzable() {
        assert!(inconclusive_warning("a", 3, 0, 2).is_some());
        assert!(inconclusive_warning("a", 3, 1, 2).is_none());
        assert!(inconclusive_warning("a", 0, 0, 0).is_none());
        assert!(inconclusive_warning("a", 2, 2, 0).is_none());
    }

    #[test]
    fn finish_verified_mutants_handles_killed_and_surviving_cases() {
        let atom = parse_atom(
            r#"
atom sample(x: i64) -> i64
  requires: true;
  ensures: result == x;
  body: x;
"#,
        );
        let ok =
            finish_verified_mutants(&atom, Vec::new(), Vec::new(), 3, 2, Vec::new(), 1).unwrap();
        assert!(!ok.is_vacuous);
        assert_eq!(ok.total_mutations_tested, 3);
        assert_eq!(ok.killed_mutations, 2);
        assert_eq!(ok.survived_mutations, 0);
        assert_eq!(ok.unanalyzable_mutations, 1);

        let err = finish_verified_mutants(
            &atom,
            Vec::new(),
            vec![
                MutationOperator::ConstantZero,
                MutationOperator::ConstantOne,
            ],
            5,
            2,
            vec!["m1".to_string(), "m2".to_string()],
            1,
        )
        .unwrap_err();
        assert_eq!(err.atom_name, "sample");
        assert_eq!(err.vacuous_mutations.len(), 2);
        assert!(err.reason.contains("[m1, m2]"));
        assert!(err.reason.contains("tested 5, killed 2, unanalyzable 1"));
    }

    #[test]
    fn flip_binary_op_maps_every_operator_variant() {
        let cases = [
            (Op::Add, Op::Sub),
            (Op::Sub, Op::Add),
            (Op::Mul, Op::Div),
            (Op::Div, Op::Mul),
            (Op::Rem, Op::Div),
            (Op::Pow, Op::Pow),
            (Op::Lt, Op::Ge),
            (Op::Le, Op::Gt),
            (Op::Gt, Op::Le),
            (Op::Ge, Op::Lt),
            (Op::Eq, Op::Neq),
            (Op::Neq, Op::Eq),
            (Op::And, Op::Or),
            (Op::Or, Op::And),
            (Op::Implies, Op::And),
            (Op::BitAnd, Op::BitOr),
            (Op::BitOr, Op::BitAnd),
            (Op::BitXor, Op::BitAnd),
            (Op::Shl, Op::Shr),
            (Op::Shr, Op::Shl),
        ];
        for (input, expected) in cases {
            assert_eq!(flip_binary_op(&input), expected);
        }
    }
}
