use crate::hir::{
    lower_atom_to_hir_with_env, HirClauseKind, HirClauseMode, HirQuantifierKind, HirRefKind,
};
use crate::parser::Atom;
use crate::verification::contract_view::{
    caller_requires_obligation, contract_view, dropped_conjuncts, ContractView,
};
use crate::verification::fragment::{
    atom_requires_bitvector_semantics_in_module, detect_logic_fragment_tags,
    is_outside_decidable_fragment, unsupported_semantics_value,
};
use crate::verification::spec_validation::strip_wrapping_parens;
use crate::verification::ModuleEnv;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod obligation_id;

pub const CANONICAL_CONTRACT_REPORT_SCHEMA: &str = "mumei.canonical-contract-report/v1";
pub const CANONICAL_CONTRACT_BOUNDARY: &str = "read-only elaborated contract inspection; no solver verdict, proof acceptance, termination proof, progress claim, semantic equivalence, or certificate validation";
pub const CANONICAL_CONTRACT_HASH_ALGORITHM: &str = "sha256(canonical-contract-json-v1)";
pub const CANONICAL_CONTRACT_HASH_SCOPE: &str =
    "elaborated_representation_not_semantic_equivalence";

#[derive(Debug, Serialize)]
pub struct CanonicalContractReport {
    pub schema: String,
    pub version: String,
    pub file: String,
    pub boundary: String,
    pub atoms: Vec<CanonicalContractAtom>,
    pub summary: CanonicalContractSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    obligation_id_poc: Option<obligation_id::Projection>,
}

#[derive(Debug, Serialize)]
pub struct CanonicalContractSummary {
    pub total_atoms: usize,
    pub warning_count: usize,
    pub unlowerable_clauses: usize,
    pub unlowerable_quantifiers: usize,
}

#[derive(Debug, Serialize)]
pub struct CanonicalContractAtom {
    pub name: String,
    pub surface: SurfaceContract,
    pub canonical: CanonicalContract,
    pub canonical_contract_hash: String,
    pub canonical_contract_hash_algorithm: String,
    pub canonical_contract_hash_scope: String,
    pub atom_content_hash: String,
    pub warnings: Vec<CanonicalContractWarning>,
    #[serde(skip)]
    obligation_ids: Vec<obligation_id::Obligation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    higher_order_transfers: Vec<crate::verification::higher_order::Transfer>,
}

#[derive(Debug, Serialize)]
pub struct SurfaceContract {
    pub requires: String,
    pub ensures: String,
    pub covers: Vec<SurfaceCover>,
    pub decreases: Option<String>,
    pub effects: Vec<SurfaceEffect>,
    pub effect_pre: BTreeMap<String, String>,
    pub effect_post: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct SurfaceCover {
    pub label: Option<String>,
    pub clause: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct SurfaceEffect {
    pub name: String,
    pub negated: bool,
    pub params: Vec<SurfaceEffectParam>,
}

#[derive(Debug, Serialize, Clone)]
pub struct SurfaceEffectParam {
    pub value: String,
    pub refinement: Option<String>,
    pub is_constant: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalContract {
    pub signature: CanonicalSignature,
    pub clauses: Vec<CanonicalClause>,
    pub quantifiers: Vec<CanonicalQuantifier>,
    pub hir_requires_text: String,
    pub hir_ensures_text: String,
    pub caller_requires_obligation: String,
    pub verification_views: VerificationViews,
    pub decreases: Option<String>,
    pub invariant: Option<String>,
    pub effects: Vec<SurfaceEffect>,
    pub effect_pre: BTreeMap<String, String>,
    pub effect_post: BTreeMap<String, String>,
    pub resources: Vec<String>,
    pub type_contracts: Vec<CanonicalTypeContract>,
    pub consumed_params: Vec<String>,
    pub max_unroll: Option<usize>,
    pub str_bound: Option<usize>,
    pub trust_level: String,
    pub trust_boundaries: Vec<String>,
    pub semantic_mode: String,
    pub unsupported_semantics_value: Option<String>,
    pub logic_fragment_tags: Vec<String>,
    pub decidable_fragment_status: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalSignature {
    pub name: String,
    pub type_params: Vec<String>,
    pub where_bounds: Vec<CanonicalTypeParamBound>,
    pub params: Vec<CanonicalParam>,
    pub return_type: Option<String>,
    pub inferred_return_type: Option<String>,
    pub is_async: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalTypeParamBound {
    pub param: String,
    pub bounds: Vec<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalTypeContract {
    pub type_name: String,
    pub parameters: Vec<String>,
    pub applies_to_result: bool,
    pub resolution_status: String,
    pub refined_chain: Vec<CanonicalRefinedType>,
    pub struct_field_constraints: Vec<CanonicalStructFieldConstraint>,
    pub struct_field_type_contracts: Vec<CanonicalStructFieldTypeContract>,
    pub struct_invariants: Vec<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalStructFieldTypeContract {
    pub field: String,
    pub type_name: String,
    pub resolution_status: String,
    pub refined_chain: Vec<CanonicalRefinedType>,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalRefinedType {
    pub name: String,
    pub base_type: String,
    pub operand: String,
    pub predicate: String,
    pub unit: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalStructFieldConstraint {
    pub field: String,
    pub type_name: String,
    pub constraint: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalParam {
    pub name: String,
    pub type_name: Option<String>,
    pub consume: bool,
    pub reference: String,
    pub fn_contract_requires: Option<String>,
    pub fn_contract_ensures: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalClause {
    pub kind: String,
    pub mode: String,
    pub label: Option<String>,
    pub text: String,
    pub lowering_status: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct CanonicalQuantifier {
    pub kind: String,
    pub var: String,
    pub start: String,
    pub end: String,
    pub condition: String,
    pub lowering_status: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct VerificationViews {
    pub body_requires: String,
    pub caller_requires: String,
    pub body_ensures: String,
    pub caller_ensures: String,
    pub dropped_conjuncts: Vec<DroppedConjuncts>,
}

#[derive(Debug, Serialize, Clone)]
pub struct DroppedConjuncts {
    pub view: String,
    pub conjuncts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CanonicalContractWarning {
    pub code: String,
    pub severity: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clause_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clause_text: Option<String>,
}

pub fn canonical_contract_atom(atom: &Atom, module_env: &ModuleEnv) -> CanonicalContractAtom {
    canonical_contract_atom_with_name(atom, module_env, atom.name.clone())
}

pub fn canonical_contract_atom_with_name(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
) -> CanonicalContractAtom {
    build_canonical_contract_atom(atom, module_env, display_name, false)
}

pub fn canonical_contract_atom_for_json_inspection(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
) -> CanonicalContractAtom {
    build_canonical_contract_atom(atom, module_env, display_name, true)
}

fn build_canonical_contract_atom(
    atom: &Atom,
    module_env: &ModuleEnv,
    display_name: String,
    include_obligation_ids: bool,
) -> CanonicalContractAtom {
    let mut canonical_source = atom.clone();
    canonical_source.name = display_name.clone();
    let atom = &canonical_source;
    let hir = lower_atom_to_hir_with_env(atom, Some(module_env));
    let clauses = hir
        .contract
        .clauses
        .iter()
        .map(|clause| CanonicalClause {
            kind: match clause.kind {
                HirClauseKind::Requires => "requires",
                HirClauseKind::Ensures => "ensures",
                HirClauseKind::Cover => "cover",
            }
            .to_string(),
            mode: match clause.mode {
                HirClauseMode::Plain => "plain",
                HirClauseMode::Assume => "assume",
                HirClauseMode::Check => "check",
            }
            .to_string(),
            label: clause.label.clone(),
            text: clause.text.clone(),
            lowering_status: if clause.expr.is_some() {
                "lowered"
            } else {
                "unlowerable"
            }
            .to_string(),
        })
        .collect::<Vec<_>>();
    let quantifiers = hir
        .contract
        .quantifiers
        .iter()
        .map(|quantifier| CanonicalQuantifier {
            kind: match quantifier.kind {
                HirQuantifierKind::ForAll => "forall",
                HirQuantifierKind::Exists => "exists",
            }
            .to_string(),
            var: quantifier.var.clone(),
            start: quantifier.start.clone(),
            end: quantifier.end.clone(),
            condition: quantifier.condition.clone(),
            lowering_status: if quantifier.condition_expr.is_some() {
                "lowered"
            } else {
                "unlowerable"
            }
            .to_string(),
        })
        .collect::<Vec<_>>();
    let effects = atom
        .effects
        .iter()
        .map(|effect| SurfaceEffect {
            name: effect.name.clone(),
            negated: effect.negated,
            params: effect
                .params
                .iter()
                .map(|param| SurfaceEffectParam {
                    value: param.value.clone(),
                    refinement: param.refinement.clone(),
                    is_constant: param.is_constant,
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    let effect_pre = atom
        .effect_pre
        .clone()
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let effect_post = atom
        .effect_post
        .clone()
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let verification_views = verification_views(atom);
    let type_contracts = type_contracts(atom, module_env);
    let logic_fragment_tags = detect_logic_fragment_tags(atom, module_env);
    let decidable_fragment_status = if is_outside_decidable_fragment(&logic_fragment_tags) {
        "outside_z3_stable_fragment"
    } else {
        "inside_z3_stable_fragment"
    }
    .to_string();
    let unsupported_semantics = unsupported_semantics_value(atom).map(str::to_string);
    let semantic_mode = if unsupported_semantics.is_some() {
        "unsupported".to_string()
    } else if atom_requires_bitvector_semantics_in_module(atom, module_env) {
        "bitvec".to_string()
    } else {
        "int".to_string()
    };
    let signature = CanonicalSignature {
        name: hir.signature.name.clone(),
        type_params: atom.type_params.clone(),
        where_bounds: atom
            .where_bounds
            .iter()
            .map(|bound| CanonicalTypeParamBound {
                param: bound.param.clone(),
                bounds: bound.bounds.clone(),
            })
            .collect(),
        params: hir
            .signature
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                let source_param = atom.params.get(index);
                CanonicalParam {
                    name: param.name.clone(),
                    type_name: param.ty.clone(),
                    consume: param.consume,
                    reference: match param.by_ref {
                        HirRefKind::Value => "value",
                        HirRefKind::Ref => "ref",
                        HirRefKind::RefMut => "ref_mut",
                    }
                    .to_string(),
                    fn_contract_requires: source_param
                        .and_then(|source| source.fn_contract_requires.clone()),
                    fn_contract_ensures: source_param
                        .and_then(|source| source.fn_contract_ensures.clone()),
                }
            })
            .collect(),
        return_type: hir.signature.return_type.clone(),
        inferred_return_type: hir.signature.inferred_return_type.clone(),
        is_async: hir.signature.is_async,
    };
    let canonical = CanonicalContract {
        signature,
        clauses,
        quantifiers,
        hir_requires_text: hir.contract.requires_text.clone(),
        hir_ensures_text: hir.contract.ensures_text.clone(),
        caller_requires_obligation: caller_requires_obligation(atom),
        verification_views,
        decreases: atom.decreases.clone(),
        invariant: atom.invariant.clone(),
        effects: effects.clone(),
        effect_pre: effect_pre.clone(),
        effect_post: effect_post.clone(),
        resources: atom.resources.clone(),
        type_contracts,
        consumed_params: atom.consumed_names(),
        max_unroll: atom.max_unroll,
        str_bound: atom.str_bound,
        trust_level: format!("{:?}", atom.trust_level),
        trust_boundaries: hir
            .meta
            .trust_boundaries
            .iter()
            .map(|boundary| boundary.as_str().to_string())
            .collect(),
        semantic_mode,
        unsupported_semantics_value: unsupported_semantics,
        logic_fragment_tags,
        decidable_fragment_status,
    };
    let canonical_contract_hash = canonical_hash(&canonical);
    let surface = SurfaceContract {
        requires: atom.requires.clone(),
        ensures: atom.ensures.clone(),
        covers: atom
            .covers
            .iter()
            .map(|cover| SurfaceCover {
                label: cover.label.clone(),
                clause: cover.clause.clone(),
            })
            .collect(),
        decreases: atom.decreases.clone(),
        effects,
        effect_pre,
        effect_post,
    };
    let warnings = warnings_for(atom, &canonical);
    let obligation_ids = if include_obligation_ids {
        obligation_id::project(&canonical, &hir.contract)
    } else {
        Vec::new()
    };
    let higher_order_transfers = if include_obligation_ids {
        crate::verification::higher_order::inspect(module_env, &hir.body_stmt)
    } else {
        Vec::new()
    };
    CanonicalContractAtom {
        name: display_name,
        surface,
        canonical,
        canonical_contract_hash,
        canonical_contract_hash_algorithm: CANONICAL_CONTRACT_HASH_ALGORITHM.to_string(),
        canonical_contract_hash_scope: CANONICAL_CONTRACT_HASH_SCOPE.to_string(),
        atom_content_hash: hir.meta.content_hash,
        warnings,
        obligation_ids,
        higher_order_transfers,
    }
}

pub(crate) fn callback_query_id(query: &serde_json::Value) -> String {
    obligation_id::digest_domain("mumei.higher-order-contract/v1", "query", query)
}

pub fn report(file: &str, atoms: Vec<CanonicalContractAtom>) -> CanonicalContractReport {
    let obligation_id_poc =
        obligation_id::collect(atoms.iter().flat_map(|atom| atom.obligation_ids.iter()));
    let warning_count = atoms.iter().map(|atom| atom.warnings.len()).sum();
    let unlowerable_clauses = atoms
        .iter()
        .flat_map(|atom| atom.canonical.clauses.iter())
        .filter(|clause| clause.lowering_status == "unlowerable")
        .count();
    let unlowerable_quantifiers = atoms
        .iter()
        .flat_map(|atom| atom.canonical.quantifiers.iter())
        .filter(|quantifier| quantifier.lowering_status == "unlowerable")
        .count();
    CanonicalContractReport {
        schema: CANONICAL_CONTRACT_REPORT_SCHEMA.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        file: file.to_string(),
        boundary: CANONICAL_CONTRACT_BOUNDARY.to_string(),
        summary: CanonicalContractSummary {
            total_atoms: atoms.len(),
            warning_count,
            unlowerable_clauses,
            unlowerable_quantifiers,
        },
        atoms,
        obligation_id_poc,
    }
}

fn verification_views(atom: &Atom) -> VerificationViews {
    let views = [
        ("body_requires", ContractView::BodyRequires),
        ("caller_requires", ContractView::CallerRequires),
        ("body_ensures", ContractView::BodyEnsures),
        ("caller_ensures", ContractView::CallerEnsures),
    ];
    let mut dropped = Vec::new();
    for (name, view) in views {
        let conjuncts = dropped_conjuncts(atom, view);
        if !conjuncts.is_empty() {
            dropped.push(DroppedConjuncts {
                view: name.to_string(),
                conjuncts,
            });
        }
    }
    VerificationViews {
        body_requires: contract_view(atom, ContractView::BodyRequires),
        caller_requires: contract_view(atom, ContractView::CallerRequires),
        body_ensures: contract_view(atom, ContractView::BodyEnsures),
        caller_ensures: contract_view(atom, ContractView::CallerEnsures),
        dropped_conjuncts: dropped,
    }
}

fn type_contracts(atom: &Atom, module_env: &ModuleEnv) -> Vec<CanonicalTypeContract> {
    let mut uses: BTreeMap<String, (BTreeSet<String>, bool)> = BTreeMap::new();
    for param in &atom.params {
        if let Some(type_name) = &param.type_name {
            uses.entry(type_name.clone())
                .or_default()
                .0
                .insert(param.name.clone());
        }
    }
    if let Some(return_type) = &atom.return_type {
        uses.entry(return_type.clone()).or_default().1 = true;
    }

    uses.into_iter()
        .filter_map(|(type_name, (parameters, applies_to_result))| {
            let (refined_chain, resolution_status) =
                canonical_refined_chain(module_env, &type_name);
            let (struct_field_constraints, struct_field_type_contracts, struct_invariants) =
                module_env
                    .get_struct(&type_name)
                    .map(|sdef| {
                        let field_constraints = sdef
                            .fields
                            .iter()
                            .filter_map(|field| {
                                field.constraint.as_ref().map(|constraint| {
                                    CanonicalStructFieldConstraint {
                                        field: field.name.clone(),
                                        type_name: field.type_name.clone(),
                                        constraint: constraint.clone(),
                                    }
                                })
                            })
                            .collect::<Vec<_>>();
                        let field_type_contracts = sdef
                            .fields
                            .iter()
                            .filter_map(|field| {
                                let (field_refined_chain, field_resolution_status) =
                                    canonical_refined_chain(module_env, &field.type_name);
                                (!field_refined_chain.is_empty()).then(|| {
                                    CanonicalStructFieldTypeContract {
                                        field: field.name.clone(),
                                        type_name: field.type_name.clone(),
                                        resolution_status: field_resolution_status,
                                        refined_chain: field_refined_chain,
                                    }
                                })
                            })
                            .collect::<Vec<_>>();
                        (
                            field_constraints,
                            field_type_contracts,
                            sdef.invariants.clone(),
                        )
                    })
                    .unwrap_or_default();
            if refined_chain.is_empty()
                && struct_field_constraints.is_empty()
                && struct_field_type_contracts.is_empty()
                && struct_invariants.is_empty()
            {
                return None;
            }
            Some(CanonicalTypeContract {
                type_name,
                parameters: parameters.into_iter().collect(),
                applies_to_result,
                resolution_status,
                refined_chain,
                struct_field_constraints,
                struct_field_type_contracts,
                struct_invariants,
            })
        })
        .collect()
}

fn canonical_refined_chain(
    module_env: &ModuleEnv,
    type_name: &str,
) -> (Vec<CanonicalRefinedType>, String) {
    match module_env.refined_chain(type_name) {
        Ok(chain) => (
            chain
                .into_iter()
                .map(|refined| CanonicalRefinedType {
                    name: refined.name.clone(),
                    base_type: refined._base_type.clone(),
                    operand: refined.operand.clone(),
                    predicate: refined.predicate_raw.clone(),
                    unit: refined.unit.clone(),
                })
                .collect::<Vec<_>>(),
            "resolved".to_string(),
        ),
        Err(_) => (
            module_env
                .get_type(type_name)
                .map(|refined| {
                    vec![CanonicalRefinedType {
                        name: refined.name.clone(),
                        base_type: refined._base_type.clone(),
                        operand: refined.operand.clone(),
                        predicate: refined.predicate_raw.clone(),
                        unit: refined.unit.clone(),
                    }]
                })
                .unwrap_or_default(),
            "cyclic_refinement".to_string(),
        ),
    }
}

fn canonical_hash(canonical: &CanonicalContract) -> String {
    let value =
        serde_json::to_value(canonical).expect("canonical contract representation serializes");
    let bytes = serde_json::to_vec(&value).expect("canonical JSON value serializes");
    let digest = Sha256::digest(&bytes);
    hex::encode(digest)
}

fn warnings_for(atom: &Atom, canonical: &CanonicalContract) -> Vec<CanonicalContractWarning> {
    let mut warnings = Vec::new();
    let empty_contract = is_trivially_true(&atom.requires)
        && is_trivially_true(&atom.ensures)
        && atom.covers.is_empty()
        && atom.forall_constraints.is_empty()
        && atom.effects.is_empty()
        && atom.effect_pre.is_empty()
        && atom.effect_post.is_empty()
        && atom.invariant.is_none()
        && atom.resources.is_empty()
        && canonical.type_contracts.is_empty()
        && atom.decreases.is_none();
    if empty_contract {
        warnings.push(warning(
            "empty_effective_contract",
            format!(
                "atom `{}` has no effective pre/post/cover/effect/resource/type/termination obligation beyond `true`",
                atom.name
            ),
            None,
            None,
        ));
    }
    if !empty_contract && atom.forall_constraints.is_empty() && is_trivially_true(&atom.requires) {
        warnings.push(warning(
            "trivially_true_requires",
            format!("atom `{}` requires clause is trivially true", atom.name),
            Some("requires".to_string()),
            Some(atom.requires.clone()),
        ));
    }
    if !empty_contract && is_trivially_true(&atom.ensures) {
        warnings.push(warning(
            "trivially_true_ensures",
            format!("atom `{}` ensures clause is trivially true", atom.name),
            Some("ensures".to_string()),
            Some(atom.ensures.clone()),
        ));
    }

    if let Some(value) = &canonical.unsupported_semantics_value {
        warnings.push(warning(
            "unsupported_semantics_value",
            format!(
                "atom `{}` declares unsupported semantics `{}`; inspection reports the surface intent without accepting that encoding",
                atom.name, value
            ),
            Some("semantics".to_string()),
            Some(value.clone()),
        ));
    }
    for type_contract in &canonical.type_contracts {
        if type_contract.resolution_status == "cyclic_refinement" {
            warnings.push(warning(
                "cyclic_refined_type_contract",
                format!(
                    "type `{}` used by atom `{}` has a cyclic refined-type chain; only the direct declaration is shown",
                    type_contract.type_name, atom.name
                ),
                Some("type_contract".to_string()),
                Some(type_contract.type_name.clone()),
            ));
        }
        for field_contract in &type_contract.struct_field_type_contracts {
            if field_contract.resolution_status == "cyclic_refinement" {
                warnings.push(warning(
                    "cyclic_refined_type_contract",
                    format!(
                        "field `{}` of type `{}` used by atom `{}` has a cyclic refined-type chain; only the direct declaration is shown",
                        field_contract.field, type_contract.type_name, atom.name
                    ),
                    Some("type_contract".to_string()),
                    Some(field_contract.type_name.clone()),
                ));
            }
        }
    }
    if canonical.decidable_fragment_status == "outside_z3_stable_fragment" {
        warnings.push(warning(
            "outside_decidable_fragment",
            format!(
                "atom `{}` uses fragments outside the Z3-stable range: [{}]",
                atom.name,
                canonical.logic_fragment_tags.join(", ")
            ),
            Some("logic_fragment".to_string()),
            Some(canonical.logic_fragment_tags.join(", ")),
        ));
    }

    for clause in &canonical.clauses {
        if clause.lowering_status == "unlowerable" {
            warnings.push(warning(
                "unlowerable_clause",
                format!(
                    "{} clause `{}` did not lower to a checked HIR expression",
                    clause.kind, clause.text
                ),
                Some(clause.kind.clone()),
                Some(clause.text.clone()),
            ));
        }
        let normalized = strip_wrapping_parens(clause.text.trim());
        if normalized == "true" {
            warnings.push(warning(
                "trivially_true_clause",
                format!("{} clause is trivially true", clause.kind),
                Some(clause.kind.clone()),
                Some(clause.text.clone()),
            ));
        } else if normalized == "false" {
            warnings.push(warning(
                "trivially_false_clause",
                format!("{} clause is trivially false", clause.kind),
                Some(clause.kind.clone()),
                Some(clause.text.clone()),
            ));
        }
    }

    for quantifier in &canonical.quantifiers {
        if quantifier.lowering_status == "unlowerable" {
            warnings.push(warning(
                "unlowerable_quantifier",
                format!(
                    "quantifier `{}` condition `{}` did not lower to a checked HIR expression",
                    quantifier.var, quantifier.condition
                ),
                Some("quantifier".to_string()),
                Some(quantifier.condition.clone()),
            ));
        }
        if atom.params.iter().any(|param| param.name == quantifier.var) {
            warnings.push(warning(
                "quantifier_binder_shadows_parameter",
                format!(
                    "quantifier binder `{}` shadows an atom parameter with the same name",
                    quantifier.var
                ),
                Some("quantifier".to_string()),
                Some(quantifier.condition.clone()),
            ));
        }
    }

    warnings
}

fn is_trivially_true(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.is_empty() || strip_wrapping_parens(trimmed) == "true"
}

fn warning(
    code: &str,
    message: String,
    clause_kind: Option<String>,
    clause_text: Option<String>,
) -> CanonicalContractWarning {
    CanonicalContractWarning {
        code: code.to_string(),
        severity: "warning".to_string(),
        message,
        clause_kind,
        clause_text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_module_checked;
    use crate::verification::ModuleEnv;

    fn parse_first_atom(source: &str) -> Atom {
        let items = parse_module_checked(source).expect("parse fixture");
        items
            .into_iter()
            .find_map(|item| match item {
                crate::parser::Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("atom fixture")
    }

    #[test]
    fn canonical_report_splits_clauses_and_hashes_deterministically() {
        let atom = parse_first_atom(
            "atom f(x: i64) -> i64 requires: x >= 0 && x < 10; ensures: result >= x; body: x;",
        );
        let env = ModuleEnv::new();
        let first = canonical_contract_atom(&atom, &env);
        let second = canonical_contract_atom(&atom, &env);
        assert_eq!(
            first.canonical_contract_hash,
            second.canonical_contract_hash
        );
        assert!(first
            .canonical
            .clauses
            .iter()
            .any(|clause| clause.kind == "requires" && clause.text == "x >= 0"));
        assert!(first
            .canonical
            .clauses
            .iter()
            .any(|clause| clause.kind == "requires" && clause.text == "x < 10"));
    }

    #[test]
    fn only_json_inspection_projects_ids_without_changing_atom_serialization() {
        let atom = parse_first_atom(
            "atom f(x: i64) -> i64 requires: x >= 0; ensures: result >= x; body: x;",
        );
        let env = ModuleEnv::new();
        let standard = canonical_contract_atom(&atom, &env);
        let inspection =
            canonical_contract_atom_for_json_inspection(&atom, &env, atom.name.clone());
        assert_eq!(
            serde_json::to_value(&standard).unwrap(),
            serde_json::to_value(&inspection).unwrap()
        );
        let standard = serde_json::to_value(report("contract.mm", vec![standard])).unwrap();
        let inspection = serde_json::to_value(report("contract.mm", vec![inspection])).unwrap();
        assert!(standard.get("obligation_id_poc").is_none());
        assert_eq!(inspection["obligation_id_poc"]["status"], "ok");
    }

    #[test]
    fn assumptions_are_visible_in_caller_and_body_views() {
        let atom = parse_first_atom(
            "atom f(x: i64) -> i64 requires: x >= 0; requires assume: x < 10; ensures: result >= x; body: x;",
        );
        let env = ModuleEnv::new();
        let report = canonical_contract_atom(&atom, &env);
        assert!(report
            .canonical
            .verification_views
            .body_requires
            .contains("x >= 0"));
        assert!(!report
            .canonical
            .verification_views
            .caller_requires
            .contains("x < 10"));
        assert!(report
            .canonical
            .verification_views
            .dropped_conjuncts
            .iter()
            .any(|dropped| dropped.view == "caller_requires"));
    }

    #[test]
    fn canonical_hash_includes_signature_types_and_higher_order_contracts() {
        let i64_atom = parse_first_atom(
            "atom apply(x: i64, f: atom_ref(i64) -> i64) requires: x >= 0; ensures: result >= 0; contract(f): requires: x >= 0, ensures: result >= 0; body: call(f, x);",
        );
        let i32_atom = parse_first_atom(
            "atom apply(x: i32, f: atom_ref(i32) -> i32) requires: x >= 0; ensures: result >= 0; contract(f): requires: x >= 0, ensures: result >= 0; body: call(f, x);",
        );
        let env = ModuleEnv::new();
        let i64_report = canonical_contract_atom(&i64_atom, &env);
        let i32_report = canonical_contract_atom(&i32_atom, &env);
        assert_ne!(
            i64_report.canonical_contract_hash,
            i32_report.canonical_contract_hash
        );
        let param = &i64_report.canonical.signature.params[1];
        assert_eq!(param.fn_contract_requires.as_deref(), Some("x >= 0"));
        assert_eq!(param.fn_contract_ensures.as_deref(), Some("result >= 0"));
    }

    #[test]
    fn signature_preserves_type_params_and_bounds() {
        let atom = parse_first_atom(
            "atom max_val<T: Comparable>(a: T, b: T) requires: true; ensures: true; body: a;",
        );
        let env = ModuleEnv::new();
        let report = canonical_contract_atom(&atom, &env);
        assert_eq!(report.canonical.signature.type_params, vec!["T"]);
        assert_eq!(report.canonical.signature.where_bounds[0].param, "T");
        assert_eq!(
            report.canonical.signature.where_bounds[0].bounds,
            vec!["Comparable"]
        );
    }

    #[test]
    fn warnings_cover_trivial_and_shadowing_cases() {
        let atom = parse_first_atom(
            "atom f(i: i64) -> i64 requires: forall(i, 0, i, i >= 0); ensures: true; body: i;",
        );
        let env = ModuleEnv::new();
        let report = canonical_contract_atom(&atom, &env);
        let codes = report
            .warnings
            .iter()
            .map(|warning| warning.code.as_str())
            .collect::<Vec<_>>();
        assert!(codes.contains(&"trivially_true_ensures"));
        assert!(codes.contains(&"quantifier_binder_shadows_parameter"));
    }
}
