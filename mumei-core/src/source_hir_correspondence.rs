//! Bounded, deterministic source→HIR correspondence checking.
//!
//! This module is read-only evidence generation. It compares source syntax and
//! the already lowered HIR representation inside a deliberately small pure
//! scalar fragment. It does not run solver queries, establish semantic
//! equivalence, validate certificates, or extend MIR/LLVM verification.

use crate::canonical_contract::{
    canonical_contract_atom_with_name, CanonicalContractAtom, CANONICAL_CONTRACT_HASH_ALGORITHM,
    CANONICAL_CONTRACT_HASH_SCOPE,
};
use crate::hir::{
    infer_expr_type_name, lower_atom_to_hir_with_env, HirAtom, HirClauseKind, HirClauseMode,
    HirExpr, HirRefKind, HirStmt,
};
use crate::parser::{
    parse_body_expr_checked, parse_expression_checked, Atom, ClauseKind, ClauseTrustMode, Expr, Op,
    Stmt, TrustLevel,
};
use crate::transformation_edge::{
    BackendIdentity, ConsumerRecheck, EdgeEndpoint, EdgeStatus, LegacyVocabulary,
    ProjectionMetadata, ProjectionSurface, RecheckState, RelationKind, TransformationEdge,
    PROJECTION_BOUNDARY, SCHEMA_VERSION as TRANSFORMATION_EDGE_SCHEMA_VERSION,
};
use crate::verification::contract_view::conjunct_modes;
use crate::verification::executor::clause_label_for_atom;
use crate::verification::ModuleEnv;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const SOURCE_HIR_CORRESPONDENCE_SCHEMA: &str = "mumei.source-hir-correspondence/v1";
pub const SOURCE_HIR_PURE_SCALAR_PROFILE: &str = "mumei.source-hir-pure-scalar/v1";
pub const SOURCE_HIR_CORRESPONDENCE_BOUNDARY: &str = "read-only bounded source-to-HIR representation correspondence evidence; it is not semantic equivalence, a solver verdict, proof acceptance, termination evidence, runtime correctness evidence, or certificate validation";
pub const HIR_FINGERPRINT_ALGORITHM: &str = "sha256(hir-lowered-representation-debug-v1)";
pub const HIR_FINGERPRINT_SCOPE: &str =
    "compiler_local_hir_representation_not_semantic_equivalence";
pub const SOURCE_HIR_INPUT_DOMAIN: &str = "individual atoms with explicit scalar i64/bool or resolved scalar refined types, plain requires/ensures/cover clauses and refinement predicates composed only of numeric literals, variables, and supported arithmetic/comparison/boolean binary operators, and bodies composed only of numeric literals, variables, supported arithmetic/comparison/boolean binary operators, let bindings, nested blocks, and if expressions";
pub const SOURCE_HIR_EXCLUDED_BEHAVIOR: &[&str] = &[
    "generics_and_where_bounds",
    "async_effects_resources_and_effect_state",
    "consumed_or_borrowed_parameters",
    "higher_order_function_contracts",
    "quantifiers_invariants_decreases_and_trusted_or_unverified_atoms",
    "assignments_loops_arrays_structs_enums_unions_matches_and_atom_calls",
    "scalar_numeric_widths_other_than_i64",
    "float_string_bitwise_power_and_other_non_scalar_or_unsupported_operators",
    "implicit_return_types_and_spec_metadata_overrides",
    "expression_blocks",
    "clause_assume_check_modes",
];

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionStatus {
    InProfile,
    OutsideProfile,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CorrespondenceStatus {
    Checked,
    Unchecked,
    Unsupported,
    Inconsistent,
}

impl CorrespondenceStatus {
    fn edge_status(self) -> EdgeStatus {
        match self {
            Self::Checked => EdgeStatus::Checked,
            Self::Unchecked => EdgeStatus::Unchecked,
            Self::Unsupported => EdgeStatus::Unsupported,
            Self::Inconsistent => EdgeStatus::Inconsistent,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Fail,
    NotChecked,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MismatchKind {
    BinderCapture,
    ContractDrop,
    TypeErasure,
    RefinementErasure,
    NameResolutionDrift,
    ShapeMismatch,
    IdentityMismatch,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirProfile {
    pub name: String,
    pub input_domain: String,
    pub excluded_behavior: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirAdmission {
    pub status: AdmissionStatus,
    pub reasons: Vec<String>,
    pub unavailable_reasons: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirAtomIdentity {
    pub name: String,
    pub atom_content_hash: String,
    pub canonical_contract_hash: String,
    pub canonical_contract_hash_algorithm: String,
    pub canonical_contract_hash_scope: String,
    pub hir_fingerprint: String,
    pub hir_fingerprint_algorithm: String,
    pub hir_fingerprint_scope: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirMismatch {
    pub kind: MismatchKind,
    pub path: String,
    pub expected: String,
    pub actual: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirCheck {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
    pub mismatches: Vec<SourceHirMismatch>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirAtomEvidence {
    pub identity: SourceHirAtomIdentity,
    pub admission: SourceHirAdmission,
    pub status: CorrespondenceStatus,
    pub checks: Vec<SourceHirCheck>,
    pub transformation_edge: TransformationEdge,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirSummary {
    pub total_atoms: usize,
    pub checked: usize,
    pub unchecked: usize,
    pub unsupported: usize,
    pub inconsistent: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceHirCorrespondenceReport {
    pub schema_version: String,
    pub boundary: String,
    pub file: String,
    pub profile: SourceHirProfile,
    pub atoms: Vec<SourceHirAtomEvidence>,
    pub summary: SourceHirSummary,
}

fn profile() -> SourceHirProfile {
    SourceHirProfile {
        name: SOURCE_HIR_PURE_SCALAR_PROFILE.to_owned(),
        input_domain: SOURCE_HIR_INPUT_DOMAIN.to_owned(),
        excluded_behavior: SOURCE_HIR_EXCLUDED_BEHAVIOR
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
    }
}

pub fn report(file: &str, atoms: Vec<SourceHirAtomEvidence>) -> SourceHirCorrespondenceReport {
    let count = |status| atoms.iter().filter(|atom| atom.status == status).count();
    SourceHirCorrespondenceReport {
        schema_version: SOURCE_HIR_CORRESPONDENCE_SCHEMA.to_owned(),
        boundary: SOURCE_HIR_CORRESPONDENCE_BOUNDARY.to_owned(),
        file: file.to_owned(),
        profile: profile(),
        summary: SourceHirSummary {
            total_atoms: atoms.len(),
            checked: count(CorrespondenceStatus::Checked),
            unchecked: count(CorrespondenceStatus::Unchecked),
            unsupported: count(CorrespondenceStatus::Unsupported),
            inconsistent: count(CorrespondenceStatus::Inconsistent),
        },
        atoms,
    }
}

pub fn check_atom(atom: &Atom, module_env: &ModuleEnv) -> SourceHirAtomEvidence {
    check_atom_with_name(atom, module_env, atom.name.clone())
}

pub fn check_atom_with_name(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
) -> SourceHirAtomEvidence {
    let mut lowered_source = atom.clone();
    lowered_source.name = display_name.clone();
    let hir = lower_atom_to_hir_with_env(&lowered_source, Some(module_env));
    check_atom_hir_with_name(atom, &hir, module_env, display_name)
}

/// Checks an explicitly supplied HIR atom against its source atom. Tests use
/// this form to inspect mutated HIR without changing compiler lowering or
/// verification behavior.
pub(crate) fn check_atom_hir_with_name(
    atom: &Atom,
    hir: &HirAtom,
    module_env: &ModuleEnv,
    display_name: String,
) -> SourceHirAtomEvidence {
    let canonical = canonical_contract_atom_with_name(atom, module_env, display_name.clone());
    let admission = admit_atom(atom, module_env);
    let identity = SourceHirAtomIdentity {
        name: display_name.clone(),
        atom_content_hash: canonical.atom_content_hash.clone(),
        canonical_contract_hash: canonical.canonical_contract_hash.clone(),
        canonical_contract_hash_algorithm: CANONICAL_CONTRACT_HASH_ALGORITHM.to_owned(),
        canonical_contract_hash_scope: CANONICAL_CONTRACT_HASH_SCOPE.to_owned(),
        hir_fingerprint: hir_fingerprint(hir),
        hir_fingerprint_algorithm: HIR_FINGERPRINT_ALGORITHM.to_owned(),
        hir_fingerprint_scope: HIR_FINGERPRINT_SCOPE.to_owned(),
    };

    let mut checks = Vec::new();
    if admission.status == AdmissionStatus::InProfile {
        checks.push(check_identity_binding(&canonical, hir));
        checks.push(check_signature(atom, hir, &display_name));
        checks.push(check_refined_domain(atom, module_env, &canonical));
        checks.push(check_contract(atom, hir, module_env));
        checks.push(check_body(atom, hir, module_env));
    }

    let status = if admission.status == AdmissionStatus::OutsideProfile {
        CorrespondenceStatus::Unsupported
    } else if checks.iter().any(|check| check.status == CheckStatus::Fail) {
        CorrespondenceStatus::Inconsistent
    } else if !admission.unavailable_reasons.is_empty()
        || checks
            .iter()
            .any(|check| check.status == CheckStatus::NotChecked)
    {
        CorrespondenceStatus::Unchecked
    } else {
        CorrespondenceStatus::Checked
    };

    let transformation_edge = project_edge(&identity, &admission, status, &checks);
    SourceHirAtomEvidence {
        identity,
        admission,
        status,
        checks,
        transformation_edge,
    }
}

pub(crate) fn admit_atom(atom: &Atom, module_env: &ModuleEnv) -> SourceHirAdmission {
    let mut reasons = Vec::new();
    let mut unavailable = Vec::new();

    if !atom.type_params.is_empty() || !atom.where_bounds.is_empty() {
        reasons.push("generic_or_where_bound_atom".to_owned());
    }
    if atom.trace_id.is_some()
        || atom
            .spec_metadata
            .keys()
            .any(|key| key != "source_file" && !Atom::is_clause_provenance_key(key))
    {
        reasons.push("trace_or_spec_metadata_override".to_owned());
    }
    if !atom.clause_modes.is_empty() {
        reasons.push("explicit_clause_assume_check_mode".to_owned());
    }
    if !atom.forall_constraints.is_empty() {
        reasons.push("top_level_quantifier".to_owned());
    }
    if atom.has_consumed_params()
        || atom
            .params
            .iter()
            .any(|param| param.is_ref || param.is_ref_mut)
    {
        reasons.push("ownership_or_reference_parameter".to_owned());
    }
    if atom
        .params
        .iter()
        .any(|param| param.fn_contract_requires.is_some() || param.fn_contract_ensures.is_some())
    {
        reasons.push("higher_order_function_contract".to_owned());
    }
    if !atom.resources.is_empty()
        || atom.is_async
        || atom.trust_level != TrustLevel::Verified
        || atom.max_unroll.is_some()
        || atom.str_bound.is_some()
        || atom.invariant.is_some()
        || !atom.effects.is_empty()
        || !atom.effect_pre.is_empty()
        || !atom.effect_post.is_empty()
        || atom.decreases.is_some()
    {
        reasons.push("effect_resource_async_trusted_or_control_plane_metadata".to_owned());
    }
    if atom.return_type.is_none() {
        reasons.push("implicit_return_type".to_owned());
    }
    if atom.params.iter().any(|param| param.type_name.is_none()) {
        reasons.push("implicit_parameter_type".to_owned());
    }

    for (position, type_name) in atom
        .params
        .iter()
        .filter_map(|param| param.type_name.as_deref())
        .map(|type_name| ("parameter".to_owned(), type_name))
        .chain(
            atom.return_type
                .as_deref()
                .map(|type_name| ("return".to_owned(), type_name)),
        )
    {
        match scalar_type_domain(type_name, module_env) {
            TypeDomain::Scalar => {}
            TypeDomain::Unsupported(reason) => reasons.push(format!("{position}_type_{reason}")),
            TypeDomain::Unknown(reason) => {
                unavailable.push(format!("{position}_type_{reason}"));
            }
        }
    }

    for (surface, text) in [
        ("requires", atom.requires.as_str()),
        ("ensures", atom.ensures.as_str()),
    ]
    .into_iter()
    .chain(
        atom.covers
            .iter()
            .map(|cover| ("cover", cover.clause.as_str())),
    ) {
        match parse_expression_checked(text) {
            Ok(expr) => {
                if let Err(reason) = supported_expr(&expr, false) {
                    reasons.push(format!("{surface}_expression_{reason}"));
                }
            }
            Err(_) => reasons.push(format!("{surface}_expression_not_closed_parse")),
        }
    }

    match parse_body_expr_checked(&atom.body_expr) {
        Ok(body) => {
            if let Err(reason) = supported_stmt(&body) {
                reasons.push(format!("body_{reason}"));
            }
        }
        Err(_) => reasons.push("body_not_closed_parse".to_owned()),
    }

    reasons.sort();
    reasons.dedup();
    unavailable.sort();
    unavailable.dedup();
    SourceHirAdmission {
        status: if reasons.is_empty() {
            AdmissionStatus::InProfile
        } else {
            AdmissionStatus::OutsideProfile
        },
        reasons,
        unavailable_reasons: unavailable,
    }
}

enum TypeDomain {
    Scalar,
    Unsupported(String),
    Unknown(String),
}

fn scalar_type_domain(type_name: &str, module_env: &ModuleEnv) -> TypeDomain {
    if matches!(type_name, "i64" | "bool") {
        return TypeDomain::Scalar;
    }
    if module_env.get_struct(type_name).is_some()
        || module_env.get_enum(type_name).is_some()
        || module_env.get_resource(type_name).is_some()
        || module_env.get_capability(type_name).is_some()
        || type_name.starts_with('[')
        || type_name.starts_with("atom_ref(")
        || type_name.starts_with('(')
        || type_name.contains('<')
        || matches!(
            type_name,
            "Str"
                | "String"
                | "f32"
                | "f64"
                | "i8"
                | "i16"
                | "i32"
                | "i128"
                | "isize"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "Int"
        )
    {
        return TypeDomain::Unsupported("non_scalar_type".to_owned());
    }
    let chain = match module_env.refined_chain(type_name) {
        Ok(chain) => chain,
        Err(_) => return TypeDomain::Unknown("cyclic_refined_type".to_owned()),
    };
    if chain.is_empty() {
        return TypeDomain::Unknown("type_declaration_unavailable".to_owned());
    }
    let terminal = chain
        .last()
        .map(|refined| refined._base_type.as_str())
        .unwrap_or(type_name);
    if !matches!(terminal, "i64" | "bool") {
        return TypeDomain::Unsupported("refined_type_not_scalar".to_owned());
    }
    for refined in chain {
        if refined.unit.is_some() {
            return TypeDomain::Unsupported("unit_refined_type".to_owned());
        }
        match parse_expression_checked(&refined.predicate_raw) {
            Ok(expr) => {
                if let Err(reason) = supported_expr(&expr, false) {
                    return TypeDomain::Unsupported(format!("refinement_predicate_{reason}"));
                }
            }
            Err(_) => {
                return TypeDomain::Unknown("refinement_predicate_not_closed_parse".to_owned());
            }
        }
    }
    TypeDomain::Scalar
}

fn supported_expr(expr: &Expr, allow_if: bool) -> Result<(), String> {
    match expr {
        Expr::Paren(inner) => supported_expr(inner, allow_if),
        Expr::Number(_) | Expr::Variable(_) => Ok(()),
        Expr::BinaryOp(left, op, right) => {
            if matches!(
                op,
                Op::Add
                    | Op::Sub
                    | Op::Mul
                    | Op::Div
                    | Op::Rem
                    | Op::Eq
                    | Op::Neq
                    | Op::Gt
                    | Op::Lt
                    | Op::Ge
                    | Op::Le
                    | Op::And
                    | Op::Or
                    | Op::Implies
            ) {
                supported_expr(left, allow_if).and_then(|_| supported_expr(right, allow_if))
            } else {
                Err("unsupported_binary_operator".to_owned())
            }
        }
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            if !allow_if {
                return Err("if_expression".to_owned());
            }
            supported_expr(cond, allow_if)
                .and_then(|_| supported_stmt(then_branch))
                .and_then(|_| supported_stmt(else_branch))
        }
        Expr::Float(_) => Err("float_literal".to_owned()),
        Expr::StringLit(_) => Err("string_literal".to_owned()),
        Expr::ArrayLit(_) | Expr::ArrayAccess(_, _) => Err("array_expression".to_owned()),
        Expr::Block(_) => Err("expression_block".to_owned()),
        Expr::Call(_, _) | Expr::AtomRef { .. } | Expr::CallRef { .. } => {
            Err("call_or_atom_reference".to_owned())
        }
        Expr::StructInit { .. } | Expr::FieldAccess(_, _) => Err("struct_expression".to_owned()),
        Expr::Match { .. } => Err("match_expression".to_owned()),
        Expr::Async { .. } | Expr::Await { .. } => Err("async_expression".to_owned()),
        Expr::Perform { .. } => Err("effect_perform".to_owned()),
        Expr::Lambda { .. } => Err("lambda".to_owned()),
        Expr::ChanSend { .. } | Expr::ChanRecv { .. } => Err("channel_expression".to_owned()),
    }
}

fn supported_stmt(stmt: &Stmt) -> Result<(), String> {
    match stmt {
        Stmt::Let { value, .. } => supported_expr(value, true),
        Stmt::Block(stmts, _) => stmts.iter().try_for_each(supported_stmt),
        Stmt::Expr(expr, _) => supported_expr(expr, true),
        Stmt::Assign { .. } | Stmt::ArrayStore { .. } => Err("assignment_or_store".to_owned()),
        Stmt::While { .. } => Err("while_loop".to_owned()),
        Stmt::Acquire { .. } => Err("resource_acquire".to_owned()),
        Stmt::Task { .. } | Stmt::TaskGroup { .. } | Stmt::Cancel { .. } => {
            Err("task_or_cancel".to_owned())
        }
    }
}

fn check_identity_binding(canonical: &CanonicalContractAtom, hir: &HirAtom) -> SourceHirCheck {
    let mut mismatches = Vec::new();
    if canonical.atom_content_hash != hir.meta.content_hash {
        mismatches.push(SourceHirMismatch {
            kind: MismatchKind::IdentityMismatch,
            path: "identity.atom_content_hash".to_owned(),
            expected: canonical.atom_content_hash.clone(),
            actual: hir.meta.content_hash.clone(),
        });
    }
    finish_check(
        "identity_binding",
        mismatches,
        "source atom content hash is bound to the supplied HIR metadata",
    )
}

fn check_signature(atom: &Atom, hir: &HirAtom, display_name: &str) -> SourceHirCheck {
    let mut mismatches = Vec::new();
    if hir.signature.name != display_name {
        push_mismatch(
            &mut mismatches,
            MismatchKind::NameResolutionDrift,
            "signature.name",
            display_name,
            &hir.signature.name,
        );
    }
    if hir.signature.params.len() != atom.params.len() {
        push_mismatch(
            &mut mismatches,
            MismatchKind::ShapeMismatch,
            "signature.params.len",
            &atom.params.len().to_string(),
            &hir.signature.params.len().to_string(),
        );
    }
    for (index, (source, actual)) in atom
        .params
        .iter()
        .zip(hir.signature.params.iter())
        .enumerate()
    {
        let prefix = format!("signature.params[{index}]");
        if source.name != actual.name {
            push_mismatch(
                &mut mismatches,
                MismatchKind::NameResolutionDrift,
                &format!("{prefix}.name"),
                &source.name,
                &actual.name,
            );
        }
        if source.type_name != actual.ty {
            push_mismatch(
                &mut mismatches,
                MismatchKind::TypeErasure,
                &format!("{prefix}.type"),
                &source
                    .type_name
                    .clone()
                    .unwrap_or_else(|| "<none>".to_owned()),
                &actual.ty.clone().unwrap_or_else(|| "<none>".to_owned()),
            );
        }
        if source.consume != actual.consume {
            push_mismatch(
                &mut mismatches,
                MismatchKind::ShapeMismatch,
                &format!("{prefix}.consume"),
                &source.consume.to_string(),
                &actual.consume.to_string(),
            );
        }
        let expected_ref = if source.is_ref_mut {
            HirRefKind::RefMut
        } else if source.is_ref {
            HirRefKind::Ref
        } else {
            HirRefKind::Value
        };
        if expected_ref != actual.by_ref {
            push_mismatch(
                &mut mismatches,
                MismatchKind::ShapeMismatch,
                &format!("{prefix}.reference"),
                &format!("{expected_ref:?}"),
                &format!("{:?}", actual.by_ref),
            );
        }
    }
    if atom.return_type != hir.signature.return_type {
        push_mismatch(
            &mut mismatches,
            MismatchKind::TypeErasure,
            "signature.return_type",
            &atom
                .return_type
                .clone()
                .unwrap_or_else(|| "<none>".to_owned()),
            &hir.signature
                .return_type
                .clone()
                .unwrap_or_else(|| "<none>".to_owned()),
        );
    }
    if atom.is_async != hir.signature.is_async {
        push_mismatch(
            &mut mismatches,
            MismatchKind::ShapeMismatch,
            "signature.is_async",
            &atom.is_async.to_string(),
            &hir.signature.is_async.to_string(),
        );
    }
    finish_check(
        "signature",
        mismatches,
        "parameter names, scalar types, ownership shape, and return type correspond",
    )
}

fn check_refined_domain(
    atom: &Atom,
    module_env: &ModuleEnv,
    canonical: &CanonicalContractAtom,
) -> SourceHirCheck {
    let mut mismatches = Vec::new();
    let mut unavailable = Vec::new();
    let used_types = atom
        .params
        .iter()
        .filter_map(|param| param.type_name.clone())
        .chain(atom.return_type.clone())
        .collect::<BTreeSet<_>>();
    for type_name in used_types {
        if matches!(type_name.as_str(), "i64" | "bool") {
            continue;
        }
        let chain = match module_env.refined_chain(&type_name) {
            Ok(chain) if !chain.is_empty() => chain,
            Ok(_) => {
                unavailable.push(format!(
                    "type `{type_name}` declaration unavailable in module environment"
                ));
                continue;
            }
            Err(error) => {
                unavailable.push(format!(
                    "type `{type_name}` refined chain unavailable: {error}"
                ));
                continue;
            }
        };
        let Some(canonical_contract) = canonical
            .canonical
            .type_contracts
            .iter()
            .find(|contract| contract.type_name == type_name)
        else {
            mismatches.push(SourceHirMismatch {
                kind: MismatchKind::RefinementErasure,
                path: format!("type_contracts.{type_name}"),
                expected: "resolved refined type contract".to_owned(),
                actual: "<missing>".to_owned(),
            });
            continue;
        };
        if canonical_contract.resolution_status != "resolved" {
            mismatches.push(SourceHirMismatch {
                kind: MismatchKind::RefinementErasure,
                path: format!("type_contracts.{type_name}.resolution_status"),
                expected: "resolved".to_owned(),
                actual: canonical_contract.resolution_status.clone(),
            });
        }
        if canonical_contract.refined_chain.len() != chain.len() {
            mismatches.push(SourceHirMismatch {
                kind: MismatchKind::RefinementErasure,
                path: format!("type_contracts.{type_name}.refined_chain.len"),
                expected: chain.len().to_string(),
                actual: canonical_contract.refined_chain.len().to_string(),
            });
        }
        for (index, (expected, actual)) in chain
            .iter()
            .zip(canonical_contract.refined_chain.iter())
            .enumerate()
        {
            let prefix = format!("type_contracts.{type_name}.refined_chain[{index}]");
            for (field, expected_value, actual_value) in [
                ("name", expected.name.as_str(), actual.name.as_str()),
                (
                    "base_type",
                    expected._base_type.as_str(),
                    actual.base_type.as_str(),
                ),
                (
                    "operand",
                    expected.operand.as_str(),
                    actual.operand.as_str(),
                ),
                (
                    "predicate",
                    expected.predicate_raw.as_str(),
                    actual.predicate.as_str(),
                ),
            ] {
                if expected_value != actual_value {
                    push_mismatch(
                        &mut mismatches,
                        MismatchKind::RefinementErasure,
                        &format!("{prefix}.{field}"),
                        expected_value,
                        actual_value,
                    );
                }
            }
            if expected.unit != actual.unit {
                push_mismatch(
                    &mut mismatches,
                    MismatchKind::RefinementErasure,
                    &format!("{prefix}.unit"),
                    &format!("{:?}", expected.unit),
                    &format!("{:?}", actual.unit),
                );
            }
        }
    }

    if !unavailable.is_empty() {
        return SourceHirCheck {
            name: "refinement_domain".to_owned(),
            status: CheckStatus::NotChecked,
            detail: unavailable.join("; "),
            mismatches,
        };
    }
    finish_check(
        "refinement_domain",
        mismatches,
        "resolved scalar refined-type chains are preserved in canonical contract evidence",
    )
}

fn check_contract(atom: &Atom, hir: &HirAtom, module_env: &ModuleEnv) -> SourceHirCheck {
    let mut mismatches = Vec::new();
    if hir.contract.requires_text != atom.requires {
        push_mismatch(
            &mut mismatches,
            MismatchKind::ContractDrop,
            "contract.requires_text",
            &atom.requires,
            &hir.contract.requires_text,
        );
    }
    if hir.contract.ensures_text != atom.ensures {
        push_mismatch(
            &mut mismatches,
            MismatchKind::ContractDrop,
            "contract.ensures_text",
            &atom.ensures,
            &hir.contract.ensures_text,
        );
    }
    let expected = expected_clauses(atom);
    if expected.len() != hir.contract.clauses.len() {
        push_mismatch(
            &mut mismatches,
            MismatchKind::ContractDrop,
            "contract.clauses.len",
            &expected.len().to_string(),
            &hir.contract.clauses.len().to_string(),
        );
    }
    for (index, (expected, actual)) in expected.iter().zip(hir.contract.clauses.iter()).enumerate()
    {
        let prefix = format!("contract.clauses[{index}]");
        if expected.kind != actual.kind {
            push_mismatch(
                &mut mismatches,
                MismatchKind::ContractDrop,
                &format!("{prefix}.kind"),
                &format!("{:?}", expected.kind),
                &format!("{:?}", actual.kind),
            );
        }
        if expected.mode != actual.mode {
            push_mismatch(
                &mut mismatches,
                MismatchKind::ContractDrop,
                &format!("{prefix}.mode"),
                &format!("{:?}", expected.mode),
                &format!("{:?}", actual.mode),
            );
        }
        if expected.label != actual.label {
            push_mismatch(
                &mut mismatches,
                MismatchKind::ContractDrop,
                &format!("{prefix}.label"),
                &format!("{:?}", expected.label),
                &format!("{:?}", actual.label),
            );
        }
        if expected.text != actual.text {
            push_mismatch(
                &mut mismatches,
                MismatchKind::ContractDrop,
                &format!("{prefix}.text"),
                &expected.text,
                &actual.text,
            );
        }
        let Ok(source_expr) = parse_expression_checked(&expected.text) else {
            continue;
        };
        match &actual.expr {
            Some(actual_expr) => compare_expr(
                &source_expr,
                actual_expr,
                &format!("{prefix}.expr"),
                &mut mismatches,
                module_env,
            ),
            None => push_mismatch(
                &mut mismatches,
                MismatchKind::ContractDrop,
                &format!("{prefix}.expr"),
                "lowered expression",
                "<missing>",
            ),
        }
    }
    finish_check(
        "contract_clauses",
        mismatches,
        "requires, ensures, and cover clauses preserve order, text, labels, modes, and expression shape",
    )
}

struct ExpectedClause {
    kind: HirClauseKind,
    mode: HirClauseMode,
    label: Option<String>,
    text: String,
}

fn expected_clauses(atom: &Atom) -> Vec<ExpectedClause> {
    let mut clauses = Vec::new();
    for kind in [ClauseKind::Requires, ClauseKind::Ensures] {
        let hir_kind = match kind {
            ClauseKind::Requires => HirClauseKind::Requires,
            ClauseKind::Ensures => HirClauseKind::Ensures,
        };
        for (text, mode) in conjunct_modes(atom, kind.clone()) {
            clauses.push(ExpectedClause {
                kind: hir_kind.clone(),
                mode: match mode {
                    Some(ClauseTrustMode::Assume) => HirClauseMode::Assume,
                    Some(ClauseTrustMode::Check) => HirClauseMode::Check,
                    None => HirClauseMode::Plain,
                },
                label: clause_label_for_atom(atom, kind.clone(), &text).map(str::to_owned),
                text,
            });
        }
    }
    clauses.extend(atom.covers.iter().map(|cover| ExpectedClause {
        kind: HirClauseKind::Cover,
        mode: HirClauseMode::Plain,
        label: cover.label.clone(),
        text: cover.clause.clone(),
    }));
    clauses
}

fn check_body(atom: &Atom, hir: &HirAtom, module_env: &ModuleEnv) -> SourceHirCheck {
    let mut mismatches = Vec::new();
    match parse_body_expr_checked(&atom.body_expr) {
        Ok(source_body) => {
            compare_stmt(&source_body, &hir.body, "body", &mut mismatches, module_env)
        }
        Err(errors) => push_mismatch(
            &mut mismatches,
            MismatchKind::ShapeMismatch,
            "body",
            "closed-parse body",
            &errors.join("; "),
        ),
    }
    finish_check(
        "body",
        mismatches,
        "body statements and expressions preserve deterministic source shape",
    )
}

fn compare_stmt(
    source: &Stmt,
    actual: &HirStmt,
    path: &str,
    mismatches: &mut Vec<SourceHirMismatch>,
    module_env: &ModuleEnv,
) {
    match (source, actual) {
        (
            Stmt::Let {
                var: source_var,
                value: source_value,
                ..
            },
            HirStmt::Let {
                var: actual_var,
                ty: actual_type,
                value: actual_value,
            },
        ) => {
            if source_var != actual_var {
                push_mismatch(
                    mismatches,
                    MismatchKind::BinderCapture,
                    &format!("{path}.let.var"),
                    source_var,
                    actual_var,
                );
            }
            let expected_type = infer_expr_type_name(actual_value, Some(module_env));
            if expected_type.as_deref() != actual_type.as_deref() {
                push_mismatch(
                    mismatches,
                    MismatchKind::TypeErasure,
                    &format!("{path}.let.type"),
                    &expected_type.unwrap_or_else(|| "<inference-unavailable>".to_owned()),
                    &actual_type
                        .clone()
                        .unwrap_or_else(|| "<inference-unavailable>".to_owned()),
                );
            }
            compare_expr(
                source_value,
                actual_value,
                &format!("{path}.let.value"),
                mismatches,
                module_env,
            );
        }
        (Stmt::Block(source_stmts, _), HirStmt::Block { stmts, tail_expr }) => {
            let tail_is_expr = source_stmts
                .last()
                .is_some_and(|stmt| matches!(stmt, Stmt::Expr(_, _)));
            let expected_statement_count = source_stmts.len() - usize::from(tail_is_expr);
            if stmts.len() != expected_statement_count {
                push_mismatch(
                    mismatches,
                    MismatchKind::ShapeMismatch,
                    &format!("{path}.block.stmts.len"),
                    &expected_statement_count.to_string(),
                    &stmts.len().to_string(),
                );
            }
            for (index, (source_stmt, actual_stmt)) in source_stmts
                .iter()
                .take(expected_statement_count)
                .zip(stmts.iter())
                .enumerate()
            {
                compare_stmt(
                    source_stmt,
                    actual_stmt,
                    &format!("{path}.block.stmts[{index}]"),
                    mismatches,
                    module_env,
                );
            }
            match (tail_is_expr, tail_expr) {
                (true, Some(actual_tail)) => {
                    if let Some(Stmt::Expr(source_tail, _)) = source_stmts.last() {
                        compare_expr(
                            source_tail,
                            actual_tail,
                            &format!("{path}.block.tail_expr"),
                            mismatches,
                            module_env,
                        );
                    }
                }
                (true, None) => push_mismatch(
                    mismatches,
                    MismatchKind::ShapeMismatch,
                    &format!("{path}.block.tail_expr"),
                    "tail expression",
                    "<missing>",
                ),
                (false, Some(_)) => push_mismatch(
                    mismatches,
                    MismatchKind::ShapeMismatch,
                    &format!("{path}.block.tail_expr"),
                    "<none>",
                    "tail expression",
                ),
                (false, None) => {}
            }
        }
        (Stmt::Expr(source_expr, _), HirStmt::Expr(actual_expr)) => {
            compare_expr(
                source_expr,
                actual_expr,
                &format!("{path}.expr"),
                mismatches,
                module_env,
            );
        }
        _ => push_mismatch(
            mismatches,
            MismatchKind::ShapeMismatch,
            path,
            &format!("{source:?}"),
            &format!("{actual:?}"),
        ),
    }
}

fn compare_expr(
    source: &Expr,
    actual: &HirExpr,
    path: &str,
    mismatches: &mut Vec<SourceHirMismatch>,
    module_env: &ModuleEnv,
) {
    if let Expr::Paren(inner) = source {
        compare_expr(inner, actual, path, mismatches, module_env);
        return;
    }
    match (source, actual) {
        (Expr::Number(expected), HirExpr::Number(actual_value)) => {
            if expected != actual_value {
                push_mismatch(
                    mismatches,
                    MismatchKind::ShapeMismatch,
                    path,
                    &expected.to_string(),
                    &actual_value.to_string(),
                );
            }
        }
        (Expr::Variable(expected), HirExpr::Variable(actual_name)) => {
            if expected != actual_name {
                push_mismatch(
                    mismatches,
                    MismatchKind::NameResolutionDrift,
                    path,
                    expected,
                    actual_name,
                );
            }
        }
        (
            Expr::BinaryOp(expected_left, expected_op, expected_right),
            HirExpr::BinaryOp(actual_left, actual_op, actual_right),
        ) => {
            if *expected_op != Op::from(*actual_op) {
                push_mismatch(
                    mismatches,
                    MismatchKind::ShapeMismatch,
                    &format!("{path}.op"),
                    &format!("{expected_op:?}"),
                    &format!("{actual_op:?}"),
                );
            }
            compare_expr(
                expected_left,
                actual_left,
                &format!("{path}.left"),
                mismatches,
                module_env,
            );
            compare_expr(
                expected_right,
                actual_right,
                &format!("{path}.right"),
                mismatches,
                module_env,
            );
        }
        (
            Expr::IfThenElse {
                cond: expected_cond,
                then_branch: expected_then,
                else_branch: expected_else,
            },
            HirExpr::IfThenElse {
                cond: actual_cond,
                then_branch: actual_then,
                else_branch: actual_else,
            },
        ) => {
            compare_expr(
                expected_cond,
                actual_cond,
                &format!("{path}.cond"),
                mismatches,
                module_env,
            );
            compare_stmt(
                expected_then,
                actual_then,
                &format!("{path}.then"),
                mismatches,
                module_env,
            );
            compare_stmt(
                expected_else,
                actual_else,
                &format!("{path}.else"),
                mismatches,
                module_env,
            );
        }
        _ => push_mismatch(
            mismatches,
            MismatchKind::ShapeMismatch,
            path,
            &format!("{source:?}"),
            &format!("{actual:?}"),
        ),
    }
}

fn finish_check(
    name: &str,
    mismatches: Vec<SourceHirMismatch>,
    pass_detail: &str,
) -> SourceHirCheck {
    let status = if mismatches.is_empty() {
        CheckStatus::Pass
    } else {
        CheckStatus::Fail
    };
    let detail = if mismatches.is_empty() {
        pass_detail.to_owned()
    } else {
        format!(
            "{} correspondence mismatch{} detected",
            mismatches.len(),
            if mismatches.len() == 1 { "" } else { "es" }
        )
    };
    SourceHirCheck {
        name: name.to_owned(),
        status,
        detail,
        mismatches,
    }
}

fn push_mismatch(
    mismatches: &mut Vec<SourceHirMismatch>,
    kind: MismatchKind,
    path: &str,
    expected: &str,
    actual: &str,
) {
    mismatches.push(SourceHirMismatch {
        kind,
        path: path.to_owned(),
        expected: expected.to_owned(),
        actual: actual.to_owned(),
    });
}

fn hir_fingerprint(hir: &HirAtom) -> String {
    let representation = format!(
        "signature={:?}\ncontract={:?}\nbody={:?}",
        hir.signature, hir.contract, hir.body
    );
    hex::encode(Sha256::digest(representation.as_bytes()))
}

fn project_edge(
    identity: &SourceHirAtomIdentity,
    admission: &SourceHirAdmission,
    status: CorrespondenceStatus,
    checks: &[SourceHirCheck],
) -> TransformationEdge {
    let edge_status = status.edge_status();
    let mut excluded = SOURCE_HIR_EXCLUDED_BEHAVIOR
        .iter()
        .map(|value| (*value).to_owned())
        .collect::<BTreeSet<_>>();
    for reason in &admission.reasons {
        excluded.insert(format!("outside_profile:{reason}"));
    }
    let primary_detail = if admission.status == AdmissionStatus::OutsideProfile {
        format!("outside_profile: {}", admission.reasons.join(", "))
    } else if let Some(failure) = checks
        .iter()
        .find(|check| check.status == CheckStatus::Fail)
    {
        format!(
            "inconsistent correspondence in {}: {}",
            failure.name, failure.detail
        )
    } else if !admission.unavailable_reasons.is_empty() {
        format!(
            "unchecked because required input evidence is unavailable: {}",
            admission.unavailable_reasons.join(", ")
        )
    } else if let Some(not_checked) = checks
        .iter()
        .find(|check| check.status == CheckStatus::NotChecked)
    {
        format!(
            "unchecked because {} evidence is incomplete: {}",
            not_checked.name, not_checked.detail
        )
    } else {
        "deterministic bounded source-to-HIR comparison passed".to_owned()
    };
    let legacy_status = match status {
        CorrespondenceStatus::Checked => "checked_correspondence",
        CorrespondenceStatus::Unchecked => "unchecked_incomplete_evidence",
        CorrespondenceStatus::Unsupported => "outside_profile",
        CorrespondenceStatus::Inconsistent => "inconsistent_correspondence",
    };
    let edge = TransformationEdge {
        schema_version: TRANSFORMATION_EDGE_SCHEMA_VERSION.to_owned(),
        edge_id: format!(
            "source_hir_correspondence:{}:{}:source_atom->hir:pure_scalar_lowering",
            identity.name, identity.atom_content_hash
        ),
        from: EdgeEndpoint {
            node: "source_atom".to_owned(),
            sha256: Some(identity.atom_content_hash.clone()),
            identity: None,
        },
        to: EdgeEndpoint {
            node: "hir".to_owned(),
            sha256: Some(identity.hir_fingerprint.clone()),
            identity: None,
        },
        relation_kind: RelationKind::Identity,
        status: edge_status,
        bounded_profile: Some(SOURCE_HIR_PURE_SCALAR_PROFILE.to_owned()),
        input_domain: Some(SOURCE_HIR_INPUT_DOMAIN.to_owned()),
        evidence: None,
        excluded_behavior: excluded.into_iter().collect(),
        failure_mapping: None,
        assumptions: vec![
            "comparison is representation correspondence, not semantic equivalence".to_owned(),
            "canonical contract hashes and HIR fingerprints are representation identities only".to_owned(),
            "the compiler parser, resolver environment, and lowering input are shared trusted inputs".to_owned(),
        ],
        backend: BackendIdentity {
            toolchain: "mumei-compiler".to_owned(),
            compiler_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            llvm_version: None,
            z3_version: None,
            target_triple: None,
        },
        consumer_recheck: ConsumerRecheck {
            state: RecheckState::Available,
            procedure: Some(
                "run `mumei inspect-source-hir <source.mm> --format json` with the same compiler version and compare per-atom status, atom content hash, canonical contract hash, HIR fingerprint, and transformation-edge status"
                    .to_owned(),
            ),
            reason: "the deterministic checker reruns from source and HIR without producer-supplied verdicts".to_owned(),
            linkage: None,
        },
        projection: ProjectionMetadata {
            surface: ProjectionSurface::SourceHirCorrespondence,
            surface_schema_version: SOURCE_HIR_CORRESPONDENCE_SCHEMA.to_owned(),
            legacy: LegacyVocabulary {
                relation: Some("source_hir_pure_scalar_lowering".to_owned()),
                validation: Some("deterministic_source_hir_comparison".to_owned()),
                result: None,
                status: Some(legacy_status.to_owned()),
                reason: Some(primary_detail),
            },
        },
        boundary: PROJECTION_BOUNDARY.to_owned(),
    };
    edge.validate().unwrap_or_else(|error| {
        panic!("internally projected source-HIR edge must validate: {error}")
    });
    edge
}

#[cfg(test)]
mod tests;
