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
use serde_json::Value;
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
pub struct CanonicalContractBaselineComparison {
    pub baseline_file: String,
    pub drift: Vec<CanonicalContractDrift>,
    pub drift_count: usize,
}

#[derive(Debug, Serialize)]
pub struct CanonicalContractDrift {
    pub atom: String,
    pub kind: String,
    pub baseline: Value,
    pub current: Value,
}

#[derive(Debug, Serialize)]
pub struct CanonicalContractAtom {
    pub name: String,
    pub surface: SurfaceContract,
    pub surface_contract_hash: String,
    pub surface_contract_hash_algorithm: String,
    pub canonical: CanonicalContract,
    pub canonical_contract_hash: String,
    pub canonical_contract_hash_algorithm: String,
    pub canonical_contract_hash_scope: String,
    pub atom_content_hash: String,
    pub core_semantics: crate::core_semantics::CoreSemanticsAdmission,
    pub warnings: Vec<CanonicalContractWarning>,
    #[serde(skip)]
    obligation_ids: Vec<obligation_id::Obligation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    higher_order_transfers: Vec<crate::verification::higher_order::Transfer>,
}

impl CanonicalContractAtom {
    pub fn higher_order_transfers(&self) -> Value {
        serde_json::to_value(&self.higher_order_transfers)
            .expect("higher-order transfers serialize")
    }
}

#[derive(Debug, Serialize)]
pub struct SurfaceContract {
    pub requires: String,
    pub ensures: String,
    pub clause_labels: Vec<SurfaceClauseLabel>,
    pub clause_modes: Vec<SurfaceClauseMode>,
    pub forall_constraints: Vec<SurfaceForallConstraint>,
    pub covers: Vec<SurfaceCover>,
    pub decreases: Option<String>,
    pub effects: Vec<SurfaceEffect>,
    pub effect_pre: BTreeMap<String, String>,
    pub effect_post: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct SurfaceClauseLabel {
    pub kind: String,
    pub clause: String,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct SurfaceClauseMode {
    pub kind: String,
    pub clause: String,
    pub mode: String,
}

#[derive(Debug, Serialize)]
pub struct SurfaceForallConstraint {
    pub kind: String,
    pub var: String,
    pub start: String,
    pub end: String,
    pub condition: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fn_contract_resources: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fn_contract_termination: Option<String>,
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
                    fn_contract_resources: source_param
                        .and_then(|source| source.fn_contract_resources.clone()),
                    fn_contract_termination: source_param
                        .and_then(|source| source.fn_contract_termination.clone()),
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
        clause_labels: atom
            .clause_labels
            .iter()
            .map(|label| SurfaceClauseLabel {
                kind: surface_clause_kind(&label.kind),
                clause: label.clause.clone(),
                label: label.label.clone(),
            })
            .collect(),
        clause_modes: atom
            .clause_modes
            .iter()
            .map(|mode| SurfaceClauseMode {
                kind: surface_clause_kind(&mode.kind),
                clause: mode.clause.clone(),
                mode: surface_clause_trust_mode(&mode.mode),
            })
            .collect(),
        forall_constraints: atom
            .forall_constraints
            .iter()
            .map(|quantifier| SurfaceForallConstraint {
                kind: surface_quantifier_kind(&quantifier.q_type),
                var: quantifier.var.clone(),
                start: quantifier.start.clone(),
                end: quantifier.end.clone(),
                condition: quantifier.condition.clone(),
            })
            .collect(),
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
    let surface_contract_hash = canonical_json_hash(&surface);
    let core_semantics = crate::core_semantics::classify_atom(atom, module_env);
    let warnings = warnings_for(atom, &canonical);
    let obligation_ids = if include_obligation_ids {
        obligation_id::project(&canonical, &hir.contract)
    } else {
        Vec::new()
    };
    let higher_order_transfers = if include_obligation_ids {
        crate::verification::higher_order::inspect(module_env, atom, &hir.body_stmt)
    } else {
        Vec::new()
    };
    CanonicalContractAtom {
        name: display_name,
        surface,
        surface_contract_hash,
        surface_contract_hash_algorithm: CANONICAL_CONTRACT_HASH_ALGORITHM.to_string(),
        canonical,
        canonical_contract_hash,
        canonical_contract_hash_algorithm: CANONICAL_CONTRACT_HASH_ALGORITHM.to_string(),
        canonical_contract_hash_scope: CANONICAL_CONTRACT_HASH_SCOPE.to_string(),
        atom_content_hash: hir.meta.content_hash,
        core_semantics,
        warnings,
        obligation_ids,
        higher_order_transfers,
    }
}

fn surface_clause_kind(kind: &crate::parser::ClauseKind) -> String {
    match kind {
        crate::parser::ClauseKind::Requires => "requires",
        crate::parser::ClauseKind::Ensures => "ensures",
    }
    .to_string()
}

fn surface_clause_trust_mode(mode: &crate::parser::ClauseTrustMode) -> String {
    match mode {
        crate::parser::ClauseTrustMode::Assume => "assume",
        crate::parser::ClauseTrustMode::Check => "check",
    }
    .to_string()
}

fn surface_quantifier_kind(kind: &crate::parser::QuantifierType) -> String {
    match kind {
        crate::parser::QuantifierType::ForAll => "forall",
        crate::parser::QuantifierType::Exists => "exists",
    }
    .to_string()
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

pub fn compare_contract_baseline(
    baseline_file: &str,
    baseline: &Value,
    current: &CanonicalContractReport,
) -> Result<CanonicalContractBaselineComparison, String> {
    if baseline.get("schema").and_then(Value::as_str) != Some(CANONICAL_CONTRACT_REPORT_SCHEMA) {
        return Err(format!(
            "baseline schema must be `{CANONICAL_CONTRACT_REPORT_SCHEMA}`"
        ));
    }
    for field in ["version", "file", "boundary"] {
        if !baseline.get(field).is_some_and(Value::is_string) {
            return Err(format!("baseline report must have a string `{field}`"));
        }
    }
    let summary = baseline
        .get("summary")
        .and_then(Value::as_object)
        .ok_or_else(|| "baseline report must contain a summary object".to_string())?;
    for field in [
        "total_atoms",
        "warning_count",
        "unlowerable_clauses",
        "unlowerable_quantifiers",
    ] {
        if !summary.get(field).is_some_and(Value::is_u64) {
            return Err(format!("baseline report summary must have `{field}`"));
        }
    }
    let baseline_rows = baseline
        .get("atoms")
        .and_then(Value::as_array)
        .ok_or_else(|| "baseline report must contain an atoms array".to_string())?;
    let mut baseline_atoms = BTreeMap::new();
    for (index, row) in baseline_rows.iter().enumerate() {
        validate_baseline_atom(row, index)?;
        let name = row["name"].as_str().expect("validated baseline atom name");
        if baseline_atoms.insert(name.to_string(), row).is_some() {
            return Err(format!("baseline report has duplicate atom name `{name}`"));
        }
    }

    let mut current_atoms = BTreeMap::new();
    for atom in &current.atoms {
        if current_atoms.insert(atom.name.as_str(), atom).is_some() {
            return Err(format!(
                "current report has duplicate atom name `{}`",
                atom.name
            ));
        }
    }

    let mut drift = Vec::new();
    for (name, baseline_atom) in &baseline_atoms {
        let missing = missing_baseline_bindings(baseline_atom);
        let baseline_surface_hash = baseline_atom
            .get("surface_contract_hash")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let baseline_canonical_hash = baseline_atom["canonical_contract_hash"]
            .as_str()
            .expect("validated baseline canonical hash");

        if let Some(current_atom) = current_atoms.get(name.as_str()) {
            if !missing.is_empty() {
                drift.push(CanonicalContractDrift {
                    atom: name.clone(),
                    kind: "baseline_missing_binding".to_string(),
                    baseline: serde_json::json!({"missing_fields": missing}),
                    current: current_binding_value(current_atom),
                });
            }

            let (baseline_surface_hash, current_surface_hash) =
                if let Some(baseline_surface_hash) = baseline_surface_hash {
                    (
                        baseline_surface_hash,
                        current_atom.surface_contract_hash.clone(),
                    )
                } else {
                    let baseline_surface = &baseline_atom["surface"];
                    let baseline_surface_object = baseline_surface
                        .as_object()
                        .expect("validated baseline surface object");
                    let mut current_surface = serde_json::to_value(&current_atom.surface)
                        .expect("current surface serializes");
                    current_surface
                        .as_object_mut()
                        .expect("serialized current surface is an object")
                        .retain(|key, _| baseline_surface_object.contains_key(key));
                    (
                        canonical_json_hash(baseline_surface),
                        canonical_json_hash(&current_surface),
                    )
                };

            if baseline_surface_hash != current_surface_hash {
                drift.push(CanonicalContractDrift {
                    atom: name.clone(),
                    kind: "surface_changed".to_string(),
                    baseline: Value::String(baseline_surface_hash),
                    current: Value::String(current_surface_hash),
                });
            } else if baseline_canonical_hash != current_atom.canonical_contract_hash {
                drift.push(CanonicalContractDrift {
                    atom: name.clone(),
                    kind: "elaboration_drift".to_string(),
                    baseline: Value::String(baseline_canonical_hash.to_string()),
                    current: Value::String(current_atom.canonical_contract_hash.clone()),
                });
            }

            if let Some(baseline_semantics) = baseline_atom.get("core_semantics") {
                let current_semantics = serde_json::to_value(&current_atom.core_semantics)
                    .expect("core semantics admission serializes");
                if baseline_semantics["version"] != current_semantics["version"] {
                    drift.push(CanonicalContractDrift {
                        atom: name.clone(),
                        kind: "core_semantics_version_changed".to_string(),
                        baseline: baseline_semantics["version"].clone(),
                        current: current_semantics["version"].clone(),
                    });
                }
                let mut baseline_admission = serde_json::json!({
                    "in_subset": baseline_semantics["in_subset"].clone(),
                    "exclusions": baseline_semantics["exclusions"].clone(),
                });
                let mut current_admission = serde_json::json!({
                    "in_subset": current_semantics["in_subset"].clone(),
                    "exclusions": current_semantics["exclusions"].clone(),
                });
                if let Some(definedness_obligations) =
                    baseline_semantics.get("definedness_obligations")
                {
                    baseline_admission["definedness_obligations"] = definedness_obligations.clone();
                    current_admission["definedness_obligations"] =
                        current_semantics["definedness_obligations"].clone();
                }
                if baseline_admission != current_admission {
                    drift.push(CanonicalContractDrift {
                        atom: name.clone(),
                        kind: "core_semantics_admission_changed".to_string(),
                        baseline: baseline_admission,
                        current: current_admission,
                    });
                }
            }
            let baseline_transfers = baseline_atom
                .get("higher_order_transfers")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([]));
            let current_transfers = current_atom.higher_order_transfers();
            if baseline_transfers != current_transfers {
                drift.push(CanonicalContractDrift {
                    atom: name.clone(),
                    kind: "higher_order_transfer_changed".to_string(),
                    baseline: baseline_transfers,
                    current: current_transfers,
                });
            }
        } else {
            drift.push(CanonicalContractDrift {
                atom: name.clone(),
                kind: "atom_removed".to_string(),
                baseline: baseline_binding_value(baseline_atom),
                current: Value::Null,
            });
            if !missing.is_empty() {
                drift.push(CanonicalContractDrift {
                    atom: name.clone(),
                    kind: "baseline_missing_binding".to_string(),
                    baseline: serde_json::json!({"missing_fields": missing}),
                    current: Value::Null,
                });
            }
        }
    }

    for (name, current_atom) in &current_atoms {
        if !baseline_atoms.contains_key(*name) {
            drift.push(CanonicalContractDrift {
                atom: (*name).to_string(),
                kind: "atom_added".to_string(),
                baseline: Value::Null,
                current: current_binding_value(current_atom),
            });
        }
    }

    drift.sort_by(|left, right| {
        left.atom
            .cmp(&right.atom)
            .then_with(|| left.kind.cmp(&right.kind))
    });
    let drift_count = drift.len();
    Ok(CanonicalContractBaselineComparison {
        baseline_file: baseline_file.to_string(),
        drift,
        drift_count,
    })
}

fn validate_baseline_atom(atom: &Value, index: usize) -> Result<(), String> {
    let label = format!("baseline atom at index {index}");
    let object = atom
        .as_object()
        .ok_or_else(|| format!("{label} must be an object"))?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} must have a string name"))?;
    let canonical_hash = object
        .get("canonical_contract_hash")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("baseline atom `{name}` must have a canonical_contract_hash"))?;
    if !is_sha256(canonical_hash) {
        return Err(format!(
            "baseline atom `{name}` has a malformed canonical_contract_hash"
        ));
    }
    if !object.get("canonical").is_some_and(Value::is_object)
        || !object.get("surface").is_some_and(Value::is_object)
    {
        return Err(format!(
            "baseline atom `{name}` is missing its canonical or surface object"
        ));
    }
    if let Some(transfers) = object.get("higher_order_transfers") {
        let valid = transfers
            .as_array()
            .is_some_and(|transfers| transfers.iter().all(is_valid_higher_order_transfer));
        if !valid {
            return Err(format!(
                "baseline atom `{name}` has a malformed higher_order_transfers array"
            ));
        }
    }
    if object
        .get("canonical_contract_hash_algorithm")
        .and_then(Value::as_str)
        != Some(CANONICAL_CONTRACT_HASH_ALGORITHM)
    {
        return Err(format!(
            "baseline atom `{name}` has an unsupported canonical contract hash algorithm"
        ));
    }
    let surface = object
        .get("surface")
        .and_then(Value::as_object)
        .expect("validated baseline surface object");
    if !surface.get("requires").is_some_and(Value::is_string)
        || !surface.get("ensures").is_some_and(Value::is_string)
        || !surface.get("covers").is_some_and(Value::is_array)
        || !surface
            .get("decreases")
            .is_some_and(|value| value.is_string() || value.is_null())
        || !surface.get("effects").is_some_and(Value::is_array)
        || !surface.get("effect_pre").is_some_and(Value::is_object)
        || !surface.get("effect_post").is_some_and(Value::is_object)
    {
        return Err(format!(
            "baseline atom `{name}` has a malformed surface object"
        ));
    }
    for (field, string_fields) in [
        ("clause_labels", &["kind", "clause", "label"][..]),
        ("clause_modes", &["kind", "clause", "mode"][..]),
        (
            "forall_constraints",
            &["kind", "var", "start", "end", "condition"][..],
        ),
    ] {
        if let Some(rows) = surface.get(field) {
            let valid = rows.as_array().is_some_and(|rows| {
                rows.iter().all(|row| {
                    row.as_object().is_some_and(|object| {
                        string_fields
                            .iter()
                            .all(|field| object.get(*field).is_some_and(Value::is_string))
                    })
                })
            });
            if !valid {
                return Err(format!(
                    "baseline atom `{name}` has a malformed surface `{field}` array"
                ));
            }
        }
    }
    if let Some(surface_hash) = object.get("surface_contract_hash") {
        let hash = surface_hash.as_str().ok_or_else(|| {
            format!("baseline atom `{name}` has a malformed surface_contract_hash")
        })?;
        if !is_sha256(hash) {
            return Err(format!(
                "baseline atom `{name}` has a malformed surface_contract_hash"
            ));
        }
    }
    if object.contains_key("surface_contract_hash")
        && !object.contains_key("surface_contract_hash_algorithm")
    {
        return Err(format!(
            "baseline atom `{name}` is missing its surface contract hash algorithm"
        ));
    }
    if let Some(algorithm) = object.get("surface_contract_hash_algorithm") {
        if algorithm.as_str() != Some(CANONICAL_CONTRACT_HASH_ALGORITHM) {
            return Err(format!(
                "baseline atom `{name}` has an unsupported surface contract hash algorithm"
            ));
        }
    }
    if let Some(semantics) = object.get("core_semantics") {
        let semantics = semantics
            .as_object()
            .ok_or_else(|| format!("baseline atom `{name}` has malformed core_semantics"))?;
        if !semantics.get("version").is_some_and(Value::is_string)
            || !semantics.get("in_subset").is_some_and(Value::is_boolean)
            || !semantics.get("exclusions").is_some_and(|value| {
                value
                    .as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string))
            })
            || semantics
                .get("definedness_obligations")
                .is_some_and(|value| !valid_definedness_obligations(value))
        {
            return Err(format!(
                "baseline atom `{name}` has malformed core_semantics"
            ));
        }
    }
    Ok(())
}

fn valid_definedness_obligations(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.iter().all(|item| {
            matches!(
                item.as_str(),
                Some(
                    "divisor_nonzero"
                        | "i64_arithmetic_no_overflow"
                        | "signed_division_no_overflow"
                )
            )
        })
    })
}

fn is_valid_higher_order_transfer(value: &Value) -> bool {
    let schema = value["schema"].as_str();
    let v2 = match schema {
        Some("mumei.higher-order-contract/v1") => false,
        Some("mumei.higher-order-contract/v2") => true,
        _ => return false,
    };
    has_exact_keys(
        value,
        &[
            "schema",
            "parameter",
            "expected",
            "actual",
            "status",
            "reason",
        ],
    ) && value["schema"].is_string()
        && value["parameter"].is_u64()
        && is_valid_higher_order_contract(&value["expected"], v2)
        && (value["actual"].is_null() || is_valid_higher_order_contract(&value["actual"], v2))
        && value["status"].is_string()
        && (value["reason"].is_null() || value["reason"].is_string())
}

fn is_valid_higher_order_contract(value: &Value, v2: bool) -> bool {
    let keys = [
        "owner",
        "parameter",
        "inputs",
        "output",
        "requires",
        "ensures",
        "effects",
        "ownership",
        "termination",
        "termination_status",
        "cancellation",
    ];
    let extended_keys = ["resolved_effects", "resources"];
    let valid_extension = v2
        && value.as_object().is_some_and(|object| {
            object.len() == keys.len() + extended_keys.len()
                && keys.iter().all(|key| object.contains_key(*key))
                && extended_keys.iter().all(|key| {
                    object
                        .get(*key)
                        .and_then(Value::as_array)
                        .is_some_and(|items| items.iter().all(Value::is_string))
                })
        });
    (has_exact_keys(value, &keys) || valid_extension)
        && value["owner"].is_string()
        && (value["parameter"].is_null() || value["parameter"].is_u64())
        && value["inputs"]
            .as_array()
            .is_some_and(|inputs| inputs.iter().all(Value::is_string))
        && value["output"].is_string()
        && is_valid_higher_order_clause(&value["requires"], v2)
        && is_valid_higher_order_clause(&value["ensures"], v2)
        && (value["effects"].is_null()
            || value["effects"]
                .as_array()
                .is_some_and(|effects| effects.iter().all(Value::is_string)))
        && value["ownership"]
            .as_array()
            .is_some_and(|ownership| ownership.iter().all(Value::is_string))
        && (value["termination"].is_null() || value["termination"].is_string())
        && value["termination_status"].is_string()
        && value["cancellation"].is_string()
}

fn is_valid_higher_order_clause(value: &Value, v2: bool) -> bool {
    let keys = if v2 {
        &["origin", "source", "query", "query_status", "query_id"][..]
    } else {
        &["origin", "source", "query", "query_id"][..]
    };
    let query = value.get("query").is_some_and(|query| !query.is_null());
    let query_id = value
        .get("query_id")
        .is_some_and(|query_id| !query_id.is_null());
    has_exact_keys(value, keys)
        && value["origin"].is_string()
        && (value["source"].is_null() || value["source"].is_string())
        && (value["query_id"].is_null() || value["query_id"].is_string())
        && (!v2
            || match value["query_status"].as_str() {
                Some("lowered") => query && query_id,
                Some("not_int_semantics" | "parse_error" | "unsupported_expression") => {
                    !query && !query_id
                }
                _ => false,
            })
}

fn has_exact_keys(value: &Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    })
}

fn missing_baseline_bindings(atom: &Value) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if atom.get("surface_contract_hash").is_none() {
        missing.push("surface_contract_hash");
    }
    if atom.get("core_semantics").is_none() {
        missing.push("core_semantics");
    }
    missing
}

fn baseline_binding_value(atom: &Value) -> Value {
    let mut binding = serde_json::Map::new();
    for field in [
        "surface_contract_hash",
        "canonical_contract_hash",
        "core_semantics",
    ] {
        if let Some(value) = atom.get(field) {
            binding.insert(field.to_string(), value.clone());
        }
    }
    Value::Object(binding)
}

fn current_binding_value(atom: &CanonicalContractAtom) -> Value {
    serde_json::json!({
        "surface_contract_hash": atom.surface_contract_hash,
        "canonical_contract_hash": atom.canonical_contract_hash,
        "core_semantics": atom.core_semantics,
    })
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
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
    canonical_json_hash(canonical)
}

fn canonical_json_hash<T: Serialize>(value: &T) -> String {
    let value = serde_json::to_value(value).expect("canonical JSON hash input serializes");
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
    fn additive_bindings_are_deterministic_and_preserve_the_v1_hash() {
        let atom = parse_first_atom(include_str!("../../tests/fixtures/obligation_id_poc.mm"));
        let env = ModuleEnv::new();
        let first = canonical_contract_atom(&atom, &env);
        let second = canonical_contract_atom(&atom, &env);

        assert_eq!(
            first.canonical_contract_hash,
            "6ad2b1bdb2ce8242a140cef2e2d9a9be61e6511260758a3e47542f72bb7b24de"
        );
        assert_eq!(first.surface_contract_hash, second.surface_contract_hash);
        assert_eq!(
            first.surface_contract_hash_algorithm,
            CANONICAL_CONTRACT_HASH_ALGORITHM
        );
        let surface = serde_json::to_value(&first.surface).unwrap();
        let bytes = serde_json::to_vec(&surface).unwrap();
        assert_eq!(
            first.surface_contract_hash,
            hex::encode(Sha256::digest(bytes))
        );
        assert_eq!(
            first.core_semantics.version,
            crate::core_semantics::CORE_SOURCE_SEMANTICS_VERSION
        );
        assert!(first.core_semantics.in_subset);

        let division =
            parse_first_atom("atom f(x: i64) -> i64 requires: true; ensures: true; body: x / 2;");
        let division = canonical_contract_atom(&division, &env);
        assert!(division.core_semantics.in_subset);
        assert_eq!(
            division.core_semantics.definedness_obligations,
            vec![
                "divisor_nonzero".to_owned(),
                "signed_division_no_overflow".to_owned()
            ]
        );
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

    fn baseline_transfer(schema: &str, v2: bool) -> Value {
        let clause = if v2 {
            serde_json::json!({
                "origin": "annotation",
                "source": "true",
                "query": ["bool", true],
                "query_status": "lowered",
                "query_id": "stable-id"
            })
        } else {
            serde_json::json!({
                "origin": "annotation",
                "source": "true",
                "query": ["bool", true],
                "query_id": "stable-id"
            })
        };
        let contract = serde_json::json!({
            "owner": "apply",
            "parameter": 0,
            "inputs": ["i64"],
            "output": "i64",
            "requires": clause.clone(),
            "ensures": clause,
            "effects": null,
            "ownership": ["value"],
            "termination": null,
            "termination_status": "not_declared",
            "cancellation": "not_declared"
        });
        serde_json::json!({
            "schema": schema,
            "parameter": 0,
            "expected": contract,
            "actual": null,
            "status": "unresolved",
            "reason": null
        })
    }

    #[test]
    fn higher_order_baseline_accepts_legacy_v1_transfer() {
        let transfer = baseline_transfer("mumei.higher-order-contract/v1", false);
        assert!(is_valid_higher_order_transfer(&transfer));
    }

    #[test]
    fn higher_order_baseline_accepts_valid_v2_transfer() {
        let transfer = baseline_transfer("mumei.higher-order-contract/v2", true);
        assert!(is_valid_higher_order_transfer(&transfer));
    }

    #[test]
    fn higher_order_baseline_validates_extended_v2_components() {
        let mut transfer = baseline_transfer("mumei.higher-order-contract/v2", true);
        transfer["expected"]["resolved_effects"] = serde_json::json!(["Audit"]);
        assert!(!is_valid_higher_order_transfer(&transfer));
        transfer["expected"]["resources"] = serde_json::json!([]);
        assert!(is_valid_higher_order_transfer(&transfer));
        transfer["expected"]["resources"] = serde_json::json!([false]);
        assert!(!is_valid_higher_order_transfer(&transfer));
    }

    #[test]
    fn higher_order_baseline_rejects_invalid_v2_query_status() {
        let mut missing_status = baseline_transfer("mumei.higher-order-contract/v2", true);
        missing_status["expected"]["requires"]
            .as_object_mut()
            .unwrap()
            .remove("query_status");
        assert!(!is_valid_higher_order_transfer(&missing_status));

        let mut lowered_without_query = baseline_transfer("mumei.higher-order-contract/v2", true);
        lowered_without_query["expected"]["requires"]["query"] = Value::Null;
        assert!(!is_valid_higher_order_transfer(&lowered_without_query));

        let mut unknown_schema = baseline_transfer("mumei.higher-order-contract/v2", true);
        unknown_schema["schema"] = "mumei.higher-order-contract/v3".into();
        assert!(!is_valid_higher_order_transfer(&unknown_schema));
    }
}
