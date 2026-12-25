use crate::parser::{parse_body_expr_checked, parse_expression_checked, Atom, Expr, Op, Stmt};
use crate::source_hir_correspondence::AdmissionStatus;
use crate::verification::fragment::{
    atom_requires_bitvector_semantics_in_module, unsupported_semantics_value,
};
use crate::verification::ModuleEnv;
use serde::Serialize;
use std::collections::BTreeSet;

pub const CORE_SOURCE_SEMANTICS_VERSION: &str = "mumei.core-source-semantics/v2";
pub const CORE_SOURCE_SEMANTICS_BOUNDARY: &str = "read-only admission to a documented mathematical source subset; not a solver verdict, proof of verifier-encoding soundness, compiler correctness, runtime correctness, termination evidence, certificate validation, or routing decision";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoreSemanticsAdmission {
    pub version: &'static str,
    pub in_subset: bool,
    pub exclusions: Vec<String>,
    pub definedness_obligations: Vec<String>,
}

pub fn classify_atom(atom: &Atom, module_env: &ModuleEnv) -> CoreSemanticsAdmission {
    let source_admission = crate::source_hir_correspondence::admit_atom(atom, module_env);
    let mut exclusions = source_admission.reasons;
    exclusions.extend(source_admission.unavailable_reasons);
    let operators = atom_arithmetic_operators(atom, module_env);
    let mut definedness_obligations = Vec::new();

    if source_admission.status == AdmissionStatus::OutsideProfile && exclusions.is_empty() {
        exclusions.push("source_hir_admission_failed".to_owned());
    }
    if unsupported_semantics_value(atom).is_some() {
        exclusions.push("unsupported_semantics_value".to_owned());
    }
    if atom_requires_bitvector_semantics_in_module(atom, module_env) {
        exclusions.push("bitvector_semantics_required".to_owned());
    }
    if operators.contains(&ArithmeticOperator::Div) || operators.contains(&ArithmeticOperator::Rem)
    {
        definedness_obligations.push("divisor_nonzero".to_owned());
    }
    if operators.contains(&ArithmeticOperator::Add)
        || operators.contains(&ArithmeticOperator::Sub)
        || operators.contains(&ArithmeticOperator::Mul)
    {
        definedness_obligations.push("i64_arithmetic_no_overflow".to_owned());
    }
    if operators.contains(&ArithmeticOperator::Div) {
        definedness_obligations.push("signed_division_no_overflow".to_owned());
    }
    if atom_references_shadowed_builtin_scalar(atom, module_env) {
        exclusions.push("builtin_scalar_type_shadowed".to_owned());
    }

    exclusions.sort();
    exclusions.dedup();
    definedness_obligations.sort();
    definedness_obligations.dedup();
    CoreSemanticsAdmission {
        version: CORE_SOURCE_SEMANTICS_VERSION,
        in_subset: source_admission.status == AdmissionStatus::InProfile && exclusions.is_empty(),
        exclusions,
        definedness_obligations,
    }
}

fn atom_references_shadowed_builtin_scalar(atom: &Atom, module_env: &ModuleEnv) -> bool {
    let signature_types = atom
        .params
        .iter()
        .filter_map(|param| param.type_name.as_deref())
        .chain(atom.return_type.as_deref());

    signature_types.into_iter().any(|type_name| {
        ["i64", "bool"].iter().any(|builtin| {
            module_env.types.contains_key(*builtin)
                && type_chain_references_name(type_name, builtin, module_env)
        })
    })
}

fn type_chain_references_name(type_name: &str, name: &str, module_env: &ModuleEnv) -> bool {
    let mut current = type_name;
    for _ in 0..=module_env.types.len() {
        if current == name {
            return true;
        }
        let Some(refined) = module_env.types.get(current) else {
            return false;
        };
        current = &refined._base_type;
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ArithmeticOperator {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

fn atom_arithmetic_operators(atom: &Atom, module_env: &ModuleEnv) -> BTreeSet<ArithmeticOperator> {
    let mut operators = BTreeSet::new();
    collect_expression_text_operators(&atom.requires, &mut operators);
    collect_expression_text_operators(&atom.ensures, &mut operators);
    for cover in &atom.covers {
        collect_expression_text_operators(&cover.clause, &mut operators);
    }
    if let Ok(body) = parse_body_expr_checked(&atom.body_expr) {
        collect_statement_operators(&body, &mut operators);
    }
    for refined in atom
        .params
        .iter()
        .filter_map(|param| param.type_name.as_deref())
        .chain(atom.return_type.as_deref())
        .filter_map(|type_name| module_env.refined_chain(type_name).ok())
        .flatten()
    {
        collect_expression_text_operators(&refined.predicate_raw, &mut operators);
    }
    operators
}

fn collect_expression_text_operators(source: &str, operators: &mut BTreeSet<ArithmeticOperator>) {
    if let Ok(expr) = parse_expression_checked(source) {
        collect_expression_operators(&expr, operators);
    }
}

fn collect_expression_operators(expr: &Expr, operators: &mut BTreeSet<ArithmeticOperator>) {
    match expr {
        Expr::BinaryOp(left, op, right) => {
            let operator = match op {
                Op::Add => Some(ArithmeticOperator::Add),
                Op::Sub => Some(ArithmeticOperator::Sub),
                Op::Mul => Some(ArithmeticOperator::Mul),
                Op::Div => Some(ArithmeticOperator::Div),
                Op::Rem => Some(ArithmeticOperator::Rem),
                _ => None,
            };
            if let Some(operator) = operator {
                operators.insert(operator);
            }
            collect_expression_operators(left, operators);
            collect_expression_operators(right, operators);
        }
        Expr::Paren(inner) => collect_expression_operators(inner, operators),
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_expression_operators(cond, operators);
            collect_statement_operators(then_branch, operators);
            collect_statement_operators(else_branch, operators);
        }
        Expr::Block(stmt) => collect_statement_operators(stmt, operators),
        _ => {}
    }
}

fn collect_statement_operators(stmt: &Stmt, operators: &mut BTreeSet<ArithmeticOperator>) {
    match stmt {
        Stmt::Let { value, .. } => collect_expression_operators(value, operators),
        Stmt::Expr(value, _) => collect_expression_operators(value, operators),
        Stmt::Block(stmts, _) => {
            for stmt in stmts {
                collect_statement_operators(stmt, operators);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_module_checked, Item};
    use crate::verification::ModuleEnv;

    fn parse_fixture(source: &str, atom_name: &str) -> (Atom, ModuleEnv) {
        let items = parse_module_checked(source).expect("parse fixture");
        let mut module_env = ModuleEnv::new();
        let mut target = None;
        for item in items {
            match item {
                Item::TypeDef(refined) => {
                    module_env.types.insert(refined.name.clone(), refined);
                }
                Item::Atom(atom) => {
                    if atom.name == atom_name {
                        target = Some(atom.clone());
                    }
                    module_env.atoms.insert(atom.name.clone(), atom);
                }
                _ => {}
            }
        }
        (target.expect("atom fixture"), module_env)
    }

    fn assert_excluded(source: &str, expected_exclusion: &str) {
        let (atom, module_env) = parse_fixture(source, "f");
        let admission = classify_atom(&atom, &module_env);
        assert!(!admission.in_subset, "{source}: {admission:?}");
        assert!(
            admission
                .exclusions
                .iter()
                .any(|exclusion| exclusion == expected_exclusion),
            "{source}: expected {expected_exclusion}, got {:?}",
            admission.exclusions
        );
    }

    #[test]
    fn scalar_integer_atom_is_in_subset() {
        let (atom, module_env) = parse_fixture(
            "atom inc(x: i64) -> i64 requires: x > 0; ensures: result > x; body: x + 1;",
            "inc",
        );
        let admission = classify_atom(&atom, &module_env);
        assert_eq!(admission.version, CORE_SOURCE_SEMANTICS_VERSION);
        assert!(admission.in_subset);
        assert!(admission.exclusions.is_empty());
        assert_eq!(
            admission.definedness_obligations,
            vec!["i64_arithmetic_no_overflow".to_owned()]
        );
    }

    #[test]
    fn scalar_boolean_and_refined_types_are_in_subset() {
        let (atom, module_env) = parse_fixture(
            "type Positive = i64 where v > 0; atom f(x: Positive, ok: bool) -> bool requires: ok; ensures: result == ok; body: if ok { true } else { false };",
            "f",
        );
        assert!(classify_atom(&atom, &module_env).in_subset);
    }

    #[test]
    fn unsupported_constructs_are_excluded() {
        let fixtures = [
            (
                "atom f(x: i64) -> i64 requires: true; ensures: true; body: { while x > 0 invariant: x >= 0 { x = x - 1 }; x; }",
                "body_while_loop",
            ),
            (
                "atom f(x: i64) -> i64 requires: true; ensures: true; body: g(x); atom g(x: i64) -> i64 requires: true; ensures: true; body: x;",
                "body_call_or_atom_reference",
            ),
            (
                "atom f(x: i64) -> i64 requires: true; ensures: true; body: { let xs = [x]; xs[0]; }",
                "body_array_expression",
            ),
            (
                "atom f<T>(x: T) -> T requires: true; ensures: true; body: x;",
                "generic_or_where_bound_atom",
            ),
            (
                "effect Audit; atom f(x: i64) -> i64 effects: [Audit]; requires: true; ensures: true; body: x;",
                "effect_resource_async_trusted_or_control_plane_metadata",
            ),
            (
                "trusted atom f(x: i64) -> i64 requires: true; ensures: true; body: x;",
                "effect_resource_async_trusted_or_control_plane_metadata",
            ),
            (
                "atom f(x: i64) -> i64 semantics: bitvec; requires: true; ensures: true; body: x;",
                "bitvector_semantics_required",
            ),
            (
                "atom f(x: i64) -> i64 requires: forall(i, 0, x, i >= 0); ensures: true; body: x;",
                "top_level_quantifier",
            ),
            (
                "atom f(x: i64) -> i64 semantics: bitvector; requires: true; ensures: true; body: x;",
                "unsupported_semantics_value",
            ),
        ];

        for (source, expected_exclusion) in fixtures {
            assert_excluded(source, expected_exclusion);
        }
    }

    #[test]
    fn classification_is_deterministic() {
        let (atom, module_env) = parse_fixture(
            "atom inc(x: i64) -> i64 requires: x > 0; ensures: result > x; body: x + 1;",
            "inc",
        );
        assert_eq!(
            classify_atom(&atom, &module_env),
            classify_atom(&atom, &module_env)
        );
    }

    #[test]
    fn division_and_remainder_have_operator_specific_definedness_obligations() {
        let (atom, module_env) = parse_fixture(
            "atom f(x: i64, y: i64) -> i64 requires: true; ensures: true; body: x / y;",
            "f",
        );
        let admission = classify_atom(&atom, &module_env);
        assert!(admission.in_subset);
        assert!(admission.exclusions.is_empty());
        assert_eq!(
            admission.definedness_obligations,
            vec![
                "divisor_nonzero".to_owned(),
                "signed_division_no_overflow".to_owned()
            ]
        );

        let (atom, module_env) = parse_fixture(
            "atom f(x: i64, y: i64) -> i64 requires: true; ensures: true; body: x % y;",
            "f",
        );
        let admission = classify_atom(&atom, &module_env);
        assert!(admission.in_subset);
        assert_eq!(
            admission.definedness_obligations,
            vec!["divisor_nonzero".to_owned()]
        );

        let (atom, module_env) = parse_fixture(
            "atom f(x: i64, y: i64) -> i64 requires: true; ensures: true; body: x / y + x / y;",
            "f",
        );
        assert_eq!(
            classify_atom(&atom, &module_env).definedness_obligations,
            vec![
                "divisor_nonzero".to_owned(),
                "i64_arithmetic_no_overflow".to_owned(),
                "signed_division_no_overflow".to_owned()
            ]
        );
    }

    #[test]
    fn definedness_operators_are_collected_from_each_source_location() {
        let (atom, module_env) = parse_fixture(
            "atom f(x: i64, y: i64) -> i64 requires: true; ensures: result == x + 1; body: x;",
            "f",
        );
        assert_eq!(
            classify_atom(&atom, &module_env).definedness_obligations,
            vec!["i64_arithmetic_no_overflow".to_owned()]
        );

        let (atom, module_env) = parse_fixture(
            "atom f(ok: bool) -> bool requires: true; ensures: true; body: if ok { true } else { false };",
            "f",
        );
        assert!(classify_atom(&atom, &module_env)
            .definedness_obligations
            .is_empty());

        let (atom, module_env) = parse_fixture(
            "type Quotient = i64 where v / 2 > 0; atom f(x: Quotient) -> i64 requires: true; ensures: true; body: x;",
            "f",
        );
        let admission = classify_atom(&atom, &module_env);
        assert!(admission.in_subset, "{admission:?}");
        assert_eq!(
            admission.definedness_obligations,
            vec![
                "divisor_nonzero".to_owned(),
                "signed_division_no_overflow".to_owned()
            ]
        );
    }

    #[test]
    fn shadowed_builtin_scalar_types_are_excluded() {
        let (atom, module_env) = parse_fixture(
            "type i64 = f64; atom f(x: i64) -> i64 requires: true; ensures: true; body: x;",
            "f",
        );
        let admission = classify_atom(&atom, &module_env);
        assert!(!admission.in_subset);
        assert!(admission
            .exclusions
            .contains(&"builtin_scalar_type_shadowed".to_owned()));

        let (atom, module_env) = parse_fixture(
            "type i64 = f64; type Positive = i64 where v > 0; atom f(x: Positive) -> i64 requires: true; ensures: true; body: x;",
            "f",
        );
        let admission = classify_atom(&atom, &module_env);
        assert!(!admission.in_subset);
        assert!(admission
            .exclusions
            .contains(&"builtin_scalar_type_shadowed".to_owned()));
    }
}
