use super::*;
use crate::hir::{lower_atom_to_hir_with_env, HirExpr, HirStmt};
use crate::parser::{parse_module_checked, Item};
use crate::transformation_edge::EdgeStatus;
use crate::verification::ModuleEnv;

fn parse_atom(source: &str) -> Atom {
    let items = parse_module_checked(source).expect("parse fixture");
    items
        .into_iter()
        .find_map(|item| match item {
            Item::Atom(atom) => Some(atom),
            _ => None,
        })
        .expect("atom fixture")
}

fn env_from_source(source: &str) -> ModuleEnv {
    let items = parse_module_checked(source).expect("parse fixture");
    let mut env = ModuleEnv::new();
    for item in items {
        match item {
            Item::TypeDef(refined) => {
                env.types.insert(refined.name.clone(), refined);
            }
            Item::StructDef(struct_def) => env.register_struct(&struct_def),
            Item::EnumDef(enum_def) => env.register_enum(&enum_def),
            Item::Atom(atom) => {
                env.atoms.insert(atom.name.clone(), atom);
            }
            _ => {}
        }
    }
    env
}

fn checked_fixture() -> (Atom, ModuleEnv) {
    let source = r#"
type Nat = i64 where value >= 0;
atom clamp_positive(x: Nat, limit: i64) -> i64
  requires: x >= 0 && limit >= 0;
  ensures: result >= 0;
  cover: x <= limit;
  body: {
    let excess = x - limit;
    let zero = 0;
    if excess > 0 {
      x - excess
    } else {
      x + zero
    }
  }
"#;
    (parse_atom(source), env_from_source(source))
}

fn check_by_name<'a>(evidence: &'a SourceHirAtomEvidence, name: &str) -> &'a SourceHirCheck {
    evidence
        .checks
        .iter()
        .find(|check| check.name == name)
        .expect("check present")
}

#[test]
fn pure_scalar_fragment_is_checked_deterministically() {
    let (atom, env) = checked_fixture();
    let first = check_atom(&atom, &env);
    let second = check_atom(&atom, &env);
    assert_eq!(first.status, CorrespondenceStatus::Checked);
    assert_eq!(first, second);
    assert_eq!(first.admission.status, AdmissionStatus::InProfile);
    assert!(first
        .checks
        .iter()
        .all(|check| check.status == CheckStatus::Pass));
    assert_eq!(first.transformation_edge.status, EdgeStatus::Checked);
    first.transformation_edge.validate().expect("valid edge");
    assert_eq!(
        first.identity.canonical_contract_hash_algorithm,
        CANONICAL_CONTRACT_HASH_ALGORITHM
    );
    assert_eq!(first.identity.hir_fingerprint_scope, HIR_FINGERPRINT_SCOPE);
}

#[test]
fn supported_scalar_operator_surface_is_checked() {
    let fixtures = [
        (
            "multiplication",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: x * 2;",
        ),
        (
            "division",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: x / 2;",
        ),
        (
            "remainder",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: x % 2;",
        ),
        (
            "inequality",
            "atom f(x: i64) -> i64 requires: x != 0; ensures: true; body: x;",
        ),
        (
            "disjunction",
            "atom f(x: i64) -> i64 requires: x == 0 || x > 0; ensures: true; body: x;",
        ),
        (
            "implication",
            "atom f(x: i64) -> i64 requires: (x > 0) => (x >= 0); ensures: true; body: x;",
        ),
    ];
    for (name, source) in fixtures {
        let atom = parse_atom(source);
        let evidence = check_atom(&atom, &ModuleEnv::new());
        assert_eq!(evidence.status, CorrespondenceStatus::Checked, "{name}");
        assert!(
            evidence
                .checks
                .iter()
                .all(|check| check.status == CheckStatus::Pass),
            "{name}: {:?}",
            evidence.checks
        );
    }
}

#[test]
fn let_binder_mutation_is_reported_as_binder_capture() {
    let (atom, env) = checked_fixture();
    let mut hir = lower_atom_to_hir_with_env(&atom, Some(&env));
    let HirStmt::Block { stmts, .. } = &mut hir.body else {
        panic!("fixture body is a block")
    };
    let HirStmt::Let { var, .. } = &mut stmts[0] else {
        panic!("first statement is a let")
    };
    *var = "limit".to_owned();
    let evidence = check_atom_hir_with_name(&atom, &hir, &env, atom.name.clone());
    assert_eq!(evidence.status, CorrespondenceStatus::Inconsistent);
    assert!(check_by_name(&evidence, "body")
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::BinderCapture));
    assert_eq!(
        evidence.transformation_edge.status,
        EdgeStatus::Inconsistent
    );
}

#[test]
fn erased_inferred_let_type_is_inconsistent() {
    let (atom, env) = checked_fixture();
    let mut hir = lower_atom_to_hir_with_env(&atom, Some(&env));
    let HirStmt::Block { stmts, .. } = &mut hir.body else {
        panic!("fixture body is a block")
    };
    let HirStmt::Let { ty, .. } = &mut stmts[0] else {
        panic!("first statement is a let")
    };
    *ty = None;
    let evidence = check_atom_hir_with_name(&atom, &hir, &env, atom.name.clone());
    assert_eq!(evidence.status, CorrespondenceStatus::Inconsistent);
    assert!(check_by_name(&evidence, "body")
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::TypeErasure
            && mismatch.path.ends_with("let.type")));
}

#[test]
fn variable_mutation_is_reported_as_name_resolution_drift() {
    let (atom, env) = checked_fixture();
    let mut hir = lower_atom_to_hir_with_env(&atom, Some(&env));
    let HirStmt::Block { stmts, .. } = &mut hir.body else {
        panic!("fixture body is a block")
    };
    let HirStmt::Let { value, .. } = &mut stmts[0] else {
        panic!("first statement is a let")
    };
    let HirExpr::BinaryOp(left, _, _) = value.as_mut() else {
        panic!("let value is binary")
    };
    *left.as_mut() = HirExpr::Variable("limit".to_owned());
    let evidence = check_atom_hir_with_name(&atom, &hir, &env, atom.name.clone());
    assert_eq!(evidence.status, CorrespondenceStatus::Inconsistent);
    assert!(check_by_name(&evidence, "body")
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::NameResolutionDrift));
}

#[test]
fn dropped_contract_clause_and_unlowered_clause_are_inconsistent() {
    let (atom, env) = checked_fixture();
    let mut hir = lower_atom_to_hir_with_env(&atom, Some(&env));
    hir.contract.clauses.pop();
    let evidence = check_atom_hir_with_name(&atom, &hir, &env, atom.name.clone());
    assert_eq!(evidence.status, CorrespondenceStatus::Inconsistent);
    assert!(check_by_name(&evidence, "contract_clauses")
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::ContractDrop));

    let mut hir = lower_atom_to_hir_with_env(&atom, Some(&env));
    hir.contract.clauses[0].expr = None;
    let evidence = check_atom_hir_with_name(&atom, &hir, &env, atom.name.clone());
    assert_eq!(evidence.status, CorrespondenceStatus::Inconsistent);
    assert!(check_by_name(&evidence, "contract_clauses")
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::ContractDrop));
}

#[test]
fn refined_type_erasure_in_hir_signature_is_inconsistent() {
    let (atom, env) = checked_fixture();
    let mut hir = lower_atom_to_hir_with_env(&atom, Some(&env));
    hir.signature.params[0].ty = Some("i64".to_owned());
    let evidence = check_atom_hir_with_name(&atom, &hir, &env, atom.name.clone());
    assert_eq!(evidence.status, CorrespondenceStatus::Inconsistent);
    assert!(check_by_name(&evidence, "signature")
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::TypeErasure));
}

#[test]
fn mutated_refinement_chain_is_reported_as_refinement_erasure() {
    let (atom, env) = checked_fixture();
    let mut canonical = canonical_contract_atom_with_name(&atom, &env, atom.name.clone());
    let contract = canonical
        .canonical
        .type_contracts
        .iter_mut()
        .find(|contract| contract.type_name == "Nat")
        .expect("Nat type contract");
    contract.refined_chain[0].predicate = "value >= 1".to_owned();
    let check = check_refined_domain(&atom, &env, &canonical);
    assert_eq!(check.status, CheckStatus::Fail);
    assert!(check
        .mismatches
        .iter()
        .any(|mismatch| mismatch.kind == MismatchKind::RefinementErasure
            && mismatch.path.contains("predicate")));
}

#[test]
fn unresolved_refined_type_is_unchecked_not_checked_or_unsupported() {
    let atom =
        parse_atom("atom positive(x: Nat) -> i64 requires: x >= 0; ensures: result >= 0; body: x;");
    let env = ModuleEnv::new();
    let evidence = check_atom(&atom, &env);
    assert_eq!(evidence.status, CorrespondenceStatus::Unchecked);
    assert_eq!(evidence.admission.status, AdmissionStatus::InProfile);
    assert!(evidence
        .admission
        .unavailable_reasons
        .iter()
        .any(|reason| reason.contains("type_declaration_unavailable")));
    assert_eq!(evidence.transformation_edge.status, EdgeStatus::Unchecked);
    evidence.transformation_edge.validate().expect("valid edge");
}

#[test]
fn unsupported_fragments_are_fail_closed_and_distinct_from_unchecked() {
    let fixtures = [
        (
            "array",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { let xs = [x]; xs[0]; }",
            "array_expression",
        ),
        (
            "struct type",
            "struct Point { x: i64 } atom f(x: Point) -> i64 requires: true; ensures: true; body: 0;",
            "non_scalar_type",
        ),
        (
            "enum type",
            "enum Choice { Yes, No } atom f(x: Choice) -> i64 requires: true; ensures: true; body: 0;",
            "non_scalar_type",
        ),
        (
            "u64 type",
            "atom f(x: u64) -> u64 requires: true; ensures: true; body: x;",
            "non_scalar_type",
        ),
        (
            "function type",
            "atom f(callback: atom_ref(i64) -> i64, x: i64) -> i64 requires: true; ensures: true; body: x;",
            "non_scalar_type",
        ),
        (
            "while",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { while x > 0 invariant: x >= 0 { x = x - 1 }; x; }",
            "while_loop",
        ),
        (
            "call",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: g(x); atom g(x: i64) -> i64 requires: true; ensures: true; body: x;",
            "call_or_atom_reference",
        ),
        (
            "quantifier",
            "atom f(x: i64) -> i64 requires: forall(i, 0, x, i >= 0); ensures: true; body: x;",
            "top_level_quantifier",
        ),
        (
            "implicit return",
            "atom f(x: i64) requires: true; ensures: true; body: x;",
            "implicit_return_type",
        ),
        (
            "assignment",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { let y = x; y = y + 1; y; }",
            "assignment_or_store",
        ),
        (
            "float",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { let y = 1.5; x; }",
            "float_literal",
        ),
        (
            "expression block",
            "atom f(x: i64) -> i64 requires: true; ensures: true; body: { let y = { x }; y; }",
            "body_expression_block",
        ),
        (
            "contract if",
            "atom f(x: i64) -> i64 requires: (if x > 0 { true } else { false }); ensures: true; body: x;",
            "requires_expression_if_expression",
        ),
        (
            "bitwise",
            "atom f(x: i64) -> i64 requires: (x & 1) == 0; ensures: true; body: x;",
            "unsupported_binary_operator",
        ),
        (
            "assume mode",
            "atom f(x: i64) -> i64 requires assume: x >= 0; ensures: true; body: x;",
            "explicit_clause_assume_check_mode",
        ),
    ];
    for (name, source, expected_reason) in fixtures {
        let atom = parse_atom(source);
        let env = env_from_source(source);
        let evidence = check_atom(&atom, &env);
        assert_eq!(evidence.status, CorrespondenceStatus::Unsupported, "{name}");
        assert_eq!(
            evidence.admission.status,
            AdmissionStatus::OutsideProfile,
            "{name}"
        );
        assert!(
            evidence
                .admission
                .reasons
                .iter()
                .any(|reason| reason.contains(expected_reason)),
            "{name}: {:?} missing {expected_reason}",
            evidence.admission.reasons
        );
        assert!(evidence.checks.is_empty(), "{name}");
        assert_eq!(
            evidence.transformation_edge.status,
            EdgeStatus::Unsupported,
            "{name}"
        );
        evidence
            .transformation_edge
            .validate()
            .unwrap_or_else(|error| panic!("{name} edge validates: {error}"));
    }
}

#[test]
fn transformation_edge_projection_uses_bounded_profile_and_recheck() {
    let (atom, env) = checked_fixture();
    let evidence = check_atom(&atom, &env);
    let edge = &evidence.transformation_edge;
    assert_eq!(
        edge.bounded_profile.as_deref(),
        Some(SOURCE_HIR_PURE_SCALAR_PROFILE)
    );
    assert_eq!(edge.input_domain.as_deref(), Some(SOURCE_HIR_INPUT_DOMAIN));
    assert_eq!(edge.relation_kind, RelationKind::Identity);
    assert_eq!(
        edge.projection.surface,
        ProjectionSurface::SourceHirCorrespondence
    );
    assert_eq!(
        edge.projection.surface_schema_version,
        SOURCE_HIR_CORRESPONDENCE_SCHEMA
    );
    assert_eq!(edge.consumer_recheck.state, RecheckState::Available);
    assert!(edge
        .consumer_recheck
        .procedure
        .as_deref()
        .is_some_and(|procedure| procedure.contains("inspect-source-hir")));
    assert_eq!(
        edge.from.sha256.as_deref(),
        Some(evidence.identity.atom_content_hash.as_str())
    );
    assert_eq!(edge.from.identity, None);
    assert_eq!(
        edge.to.sha256.as_deref(),
        Some(evidence.identity.hir_fingerprint.as_str())
    );
}

#[test]
fn report_counts_statuses_without_upgrading_them() {
    let (checked_atom, checked_env) = checked_fixture();
    let unsupported_atom = parse_atom(
        "atom uses_array(x: i64) -> i64 requires: true; ensures: true; body: { let xs = [x]; xs[0]; }",
    );
    let unchecked_atom = parse_atom(
        "atom unknown_refined(x: Missing) -> i64 requires: true; ensures: true; body: x;",
    );
    let checked = check_atom(&checked_atom, &checked_env);
    let unsupported = check_atom(&unsupported_atom, &ModuleEnv::new());
    let unchecked = check_atom(&unchecked_atom, &ModuleEnv::new());
    let output = report("fixture.mm", vec![checked, unsupported, unchecked]);
    assert_eq!(output.schema_version, SOURCE_HIR_CORRESPONDENCE_SCHEMA);
    assert_eq!(output.summary.total_atoms, 3);
    assert_eq!(output.summary.checked, 1);
    assert_eq!(output.summary.unsupported, 1);
    assert_eq!(output.summary.unchecked, 1);
    assert_eq!(output.summary.inconsistent, 0);
}
