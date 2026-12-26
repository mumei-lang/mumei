use crate::ast::TypeRef;
use crate::cross_spec::{CrossSpecResult, CrossSpecVerifier};
use crate::hir::HirAtom;
use crate::parser::{
    parse_atom_body, parse_expression, Atom, EffectDef, EnumDef, Expr, ImplDef, JoinSemantics,
    MatchArm, Op, Pattern, QuantifierType, RefinedType, ResourceDef, Span, Stmt, StructDef,
    TraitDef, TraitMethod, TrustLevel,
};
use crate::resolver::compute_contract_hash;
use miette::SourceSpan;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;
use z3::ast::{Array, Ast, Bool, Dynamic, Float, Int, Real, String as Z3String, BV};
use z3::{Config, Context, SatResult, Solver};

pub mod contract_view;
pub mod escape_analysis;
pub mod executor;
pub mod fragment;
pub(crate) mod higher_order;
pub mod invariant_inference;
pub mod loop_detector;
pub mod module_env;
pub mod mutation;
pub mod nlae_reporter;
pub mod phase_artifacts;
pub mod phase_contract;
pub mod profiler;
pub mod property_based;
pub mod query_cache;
pub mod raising;
pub(crate) mod resource_limit;
pub mod spec_validation;
pub mod spurious_detection;
pub(crate) mod support;
pub mod translator;
pub mod types;
pub(crate) mod unknown_fallback;
pub mod vacuity;
pub mod vc_outcome;

#[cfg(test)]
mod tests;

pub use contract_view::{
    caller_requires_obligation, contract_view, dropped_conjuncts, ContractView,
};
pub use executor::*;
pub use fragment::*;
pub use loop_detector::*;
pub use module_env::*;
pub use mutation::{apply_mutation, generate_mutations, MutationOperator, MutationResult};
pub use nlae_reporter::*;
pub use phase_contract::{
    check_phase_order, counterexample_fidelity, phase_contract, raised_counterexample_fidelity,
    CounterexampleFidelity, PhaseContract, PhaseFact, PhaseOrderError, COVER_PHASE, ENSURES_PHASE,
    PHASE_CONTRACTS,
};
pub use profiler::{ConstraintProfile, IncrementalProfiler, SolverHeatmap};
pub use property_based::*;
pub use raising::*;
pub use resource_limit::{with_verifier_resource_limit, VerifierResourceReport};
pub use spec_validation::*;
pub use spurious_detection::*;
pub use support::recursion::{recursive_contract_hint_diagnostic, unproven_import_dependencies};
pub use support::{
    build_data_flow_trace, infer_contracts_json, infer_effects_json, verify_impl,
    verify_impl_with_options, AllowedEffect, DataFlowTrace, ExecutionStep, SecurityPolicy,
    VariableMutation, VariableState, ViolationInfo,
};
pub(crate) use support::{declared_nondeterministic_effects, witness_params};
pub use types::*;
pub use vacuity::{
    check_spec_vacuity, check_spec_vacuity_for_hir, VacuityCheckResult, VacuityError,
};
pub use vc_outcome::{classify as classify_vc_outcome, ClauseOutcome, ContextReachability};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractManifest {
    pub version: String,
    pub contract_hashes: HashMap<String, String>,
    pub timestamp: u64,
}

pub fn generate_contract_manifest(module_env: &ModuleEnv) -> ContractManifest {
    let mut contract_hashes = HashMap::new();

    for (atom_name, atom) in &module_env.atoms {
        contract_hashes.insert(atom_name.clone(), compute_contract_hash(atom));
    }

    ContractManifest {
        version: "1.0".to_string(),
        contract_hashes,
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    }
}

pub fn verify_contract_integrity(atom: &Atom, manifest: &ContractManifest) -> MumeiResult<()> {
    let expected_hash = manifest.contract_hashes.get(&atom.name).ok_or_else(|| {
        MumeiError::verification_at(
            format!("Atom '{}' not found in contract manifest", atom.name),
            atom.span.clone(),
        )
    })?;

    let actual_hash = compute_contract_hash(atom);

    if expected_hash != &actual_hash {
        return Err(MumeiError::contract_mutation(
            atom.name.clone(),
            expected_hash.clone(),
            actual_hash,
            atom.span.clone(),
        ));
    }

    Ok(())
}

#[derive(thiserror::Error, Debug, Clone, serde::Serialize, serde::Deserialize)]
#[error("Spec contradiction in atom '{atom_name}': {message}")]
pub struct SpecContradiction {
    pub atom_name: String,
    pub kind: String,
    pub message: String,
    pub natural_language_explanation: String,
    pub suggested_fix: String,
    pub constraints: Vec<String>,
    pub span: Span,
    /// SAT witness of the requires region captured during validation, when the
    /// solver definitively established requires satisfiability before the
    /// contradiction. This is scaffolding evidence for requires-region
    /// non-emptiness only — never correctness, adequacy, detection,
    /// separation, or semantic-equivalence evidence. Absent whenever the
    /// solver result was unsat, unknown, or timed out: witness absence is
    /// never a success signal.
    pub requires_witness: Option<serde_json::Value>,
    pub requires_witness_provenance: Option<serde_json::Value>,
}

impl SpecContradiction {
    pub fn new(
        atom_name: impl Into<String>,
        kind: impl Into<String>,
        message: impl Into<String>,
        constraints: Vec<String>,
        span: Span,
    ) -> Self {
        let atom_name = atom_name.into();
        let kind = kind.into();
        let message = message.into();
        let natural_language_explanation =
            natural_language_explanation(&atom_name, &kind, &message, &constraints);
        let suggested_fix = suggested_fix_for_contradiction(&kind, &constraints);
        Self {
            atom_name,
            kind,
            message,
            natural_language_explanation,
            suggested_fix,
            constraints,
            span,
            requires_witness: None,
            requires_witness_provenance: None,
        }
    }

    pub fn with_requires_witness(
        mut self,
        witness: serde_json::Value,
        provenance: serde_json::Value,
    ) -> Self {
        self.requires_witness = Some(witness);
        self.requires_witness_provenance = Some(provenance);
        self
    }
}

fn natural_language_explanation(
    atom_name: &str,
    kind: &str,
    message: &str,
    constraints: &[String],
) -> String {
    let constraint_text = if constraints.is_empty() {
        "no concrete constraint text was captured".to_string()
    } else {
        constraints.join(" AND ")
    };
    match kind {
        "requires_unsat" => format!(
            "The preconditions for atom '{atom_name}' cannot all be true at the same time: {constraint_text}. {message}."
        ),
        "ensures_unsat" => format!(
            "The postconditions for atom '{atom_name}' contradict the preconditions or each other: {constraint_text}. {message}."
        ),
        kind if kind.starts_with("refinement_") => format!(
            "A refinement type used by atom '{atom_name}' has incompatible bounds: {constraint_text}. {message}."
        ),
        _ => format!(
            "The specification for atom '{atom_name}' is internally inconsistent ({kind}): {constraint_text}. {message}."
        ),
    }
}

fn suggested_fix_for_contradiction(kind: &str, constraints: &[String]) -> String {
    let joined = constraints.join(" AND ");
    match kind {
        "requires_unsat" => format!(
            "Relax or remove one of the preconditions so the input domain is non-empty. Review: {joined}"
        ),
        "ensures_unsat" => format!(
            "Align the postconditions with the preconditions, or split mutually exclusive outcomes into separate guarded atoms. Review: {joined}"
        ),
        kind if kind.starts_with("refinement_") => format!(
            "Adjust the refinement predicate or parameter constraints so at least one value inhabits the type. Review: {joined}"
        ),
        _ => format!(
            "Inspect the listed constraints and make one of them conditional, weaker, or domain-specific. Review: {joined}"
        ),
    }
}
