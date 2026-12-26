use super::authority::AcceptancePath;
use super::evidence::{deserialize_optional_evidence_generation, EvidenceGenerationMetadata};
use crate::reconstruction_loss::ReconstructionLoss;
use crate::verification::{
    self, EscalationReason, LogicFragment, SymbolProvenance, TranslatorIRMetadata,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
// Certificate maps are ordered: `certificate_hash` is only re-derivable when
// serialization is deterministic, and `HashMap` iteration order is not.
use std::collections::{BTreeMap, HashMap};

/// Top-level proof certificate for a Mumei source file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProofCertificate {
    /// Certificate format version
    pub version: String,
    /// ISO 8601 timestamp of certificate generation
    pub timestamp: String,
    /// Mumei compiler version
    #[serde(default)]
    pub mumei_version: String,
    /// Z3 solver version (if available)
    pub z3_version: String,
    /// Source file path
    pub file: String,
    /// Per-atom verification certificates
    pub atoms: Vec<AtomCertificate>,
    /// Reconstruction loss metadata for SAT counterexamples.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconstruction_loss: Option<Vec<ReconstructionLoss>>,
    /// P9-F: Aggregate self-correction convergence metrics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_correction_summary: Option<SelfCorrectionSummary>,
    /// Package name from mumei.toml [package].name (P5-A)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_name: Option<String>,
    /// Package version from mumei.toml [package].version (P5-A)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_version: Option<String>,
    /// SHA-256 of the serialized certificate (excluding this field) for chain verification (P5-A)
    #[serde(default)]
    pub certificate_hash: String,
    /// Summary flag: true if all atoms are verified (P5-A)
    #[serde(default)]
    pub all_verified: bool,
    /// Harness contract path or identifier for cross-repo verification harnesses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_contract: Option<String>,
    /// Metadata tracking natural-language intent fidelity for harness consumers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent_fidelity: Option<IntentFidelity>,
    /// Artifact paths that a harness should collect or validate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_paths: Option<Vec<String>>,
    /// Fingerprint of the retry/budget policy used by the harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_policy_fingerprint: Option<String>,
    /// Verifier policy version that produced this certificate
    /// (`resolver::VERIFIER_POLICY_VERSION` at generation time). The policy
    /// version is mixed into every proof hash, so a bumped version already
    /// invalidates cache reuse — but without recording it here, a consumer
    /// cannot tell which policy generation a certificate belongs to, and
    /// "which published certificates predate the current verifier semantics"
    /// is not mechanically answerable. `0` means the certificate predates
    /// this field (legacy; treated as unknown, never as a match).
    #[serde(default)]
    pub verifier_policy_version: u32,
    /// Observed build metadata of the Core producing this source certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_build_identity: Option<CoreBuildIdentity>,
    /// Observed SHA-256 digest of the source certificate's standard-library tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub std_tree_digest: Option<String>,
    /// Producer-declared runtime effective configuration and provenance metadata.
    /// This is operational provenance, not consumer acceptance evidence.
    #[serde(
        default,
        deserialize_with = "deserialize_present_runtime_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub runtime_effective_configuration: Option<serde_json::Value>,
}

fn deserialize_present_runtime_value<'de, D>(
    deserializer: D,
) -> Result<Option<serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(Some(value))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreBuildIdentity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<String>,
    pub build_profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_triple: Option<String>,
}

impl CoreBuildIdentity {
    pub fn current() -> Self {
        Self {
            git_commit: Some(env!("MUMEI_CORE_GIT_COMMIT"))
                .filter(|commit| !commit.is_empty())
                .map(str::to_owned),
            build_profile: env!("MUMEI_CORE_BUILD_PROFILE").to_owned(),
            target_triple: option_env!("MUMEI_CORE_BUILD_TARGET").map(str::to_owned),
        }
    }
}

/// A single `forall`/`exists` quantifier constraint as serialized into an
/// atom certificate (mirror of `parser::Quantifier` with the type rendered
/// as a string for a stable wire format).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuantifierConstraint {
    /// `"forall"` or `"exists"`.
    pub q_type: String,
    /// Bound variable name.
    pub var: String,
    /// Range lower bound expression (inclusive).
    pub start: String,
    /// Range upper bound expression (exclusive).
    pub end: String,
    /// Body condition expression.
    pub condition: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VerificationReuse {
    ProjectCache,
    Import,
}

/// Per-atom verification certificate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtomCertificate {
    /// Atom name
    pub name: String,
    /// Z3 solver check result: "unsat" (proven), "sat" (counter-example found),
    /// "unknown", "skipped", "lean_verified", "timeout", "resource_limit",
    /// or "spurious_candidate"
    pub z3_check_result: String,
    /// The undecided query was an executed cover, not the postcondition.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cover_solver_unknown: bool,
    /// SHA-256 hash of the atom's source text (requires + ensures + body)
    pub content_hash: String,
    /// Per-atom verification status, as listed in `status::VERIFICATION_STATUSES`.
    pub status: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reused_from_store: bool,
    /// Why this run did not repeat an otherwise available proof.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_reuse: Option<VerificationReuse>,
    /// Typed acceptance path describing how this atom was accepted in this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance_path: Option<AcceptancePath>,
    /// Clause diagnostics from the verifier's `skipped_clause_details` report.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_clause_details: Vec<String>,
    /// Pre-proof specification validation and traceability result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_validation_result: Option<verification::SpecValidationResult>,
    /// Conservative machine-readable classification of progress, vacuity,
    /// reachability, and out-of-model resource/panic claims.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assurance_classification: Option<crate::assurance::AssuranceClassification>,
    /// Dependency-aware proof hash including transitive callee signatures (P5-A)
    #[serde(default)]
    pub proof_hash: String,
    /// Direct callee atom names from dependency graph (P5-A)
    #[serde(default)]
    pub dependencies: Vec<String>,
    /// Per-atom hashes for the dependency contracts used during verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency_hashes: Option<BTreeMap<String, String>>,
    /// Declared effect names (P5-A)
    #[serde(default)]
    pub effects: Vec<String>,
    /// Precondition contract text (P5-A)
    #[serde(default)]
    pub requires: String,
    /// Postcondition contract text (P5-A)
    #[serde(default)]
    pub ensures: String,
    /// Contract clauses trusted through clause-level `assume` modes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumed_clauses: Vec<String>,
    /// Quantifier (`forall`/`exists`) constraints extracted from `requires`
    /// at parse time — `requires` renders each quantified conjunct as `true`,
    /// so the structured form is the only place the hypotheses survive.
    /// Lean-side consumers restore them (e.g. elementwise non-negativity a
    /// loop step verification condition needs).
    #[serde(default)]
    pub forall_constraints: Vec<QuantifierConstraint>,
    /// Source body expression used by Lean body-semantics lowering.
    #[serde(default)]
    pub body_expr: String,
    /// Human-readable body summary for bridge diagnostics.
    #[serde(default)]
    pub body_summary: String,
    /// Deterministic Z3 outcome class used by Lean escalation routing.
    #[serde(default)]
    pub z3_result_class: String,
    /// SMT encoding this obligation was verified under; see [`ProofEncoding`].
    #[serde(default)]
    pub encoding: ProofEncoding,
    /// Structured evidence-generation metadata for semantic-model and
    /// checking-mode dimensions. Absent on legacy certificates means
    /// unknown-generation evidence, never default-mode evidence.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_optional_evidence_generation"
    )]
    pub evidence_generation: Option<EvidenceGenerationMetadata>,
    /// Reason this atom should be escalated to Lean, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation_reason: Option<EscalationReason>,
    /// Primary logical fragment for bridge routing and metrics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logic_fragment_tag: Option<LogicFragment>,
    /// Logical fragments detected in this proof obligation.
    #[serde(default)]
    pub logic_fragment_tags: Vec<String>,
    /// Translator version required for Lean escalation cache validity.
    #[serde(default)]
    pub translator_version: String,
    /// Mumei witness name to generated Lean binder name mapping.
    #[serde(default)]
    pub binder_mapping: BTreeMap<String, String>,
    /// Hash of the bridge lemma set used by this translation contract.
    #[serde(default)]
    pub bridge_lemma_hash: String,
    /// Structured reason when this atom requires manual Lean lemma work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_lemma_reason: Option<String>,
    /// Typed intermediate representation metadata for Lean lowering.
    #[serde(default)]
    pub translator_ir: TranslatorIRMetadata,
    /// Lean-side result metadata populated by mumei-lean.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean_metadata: Option<LeanResultMetadata>,
    /// Structured Lean-side result metadata populated by mumei-lean.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean_result_metadata: Option<LeanResultMetadata>,
    /// Generic per-backend escalation evidence, keyed by backend id.
    /// Dual-written alongside `lean_result_metadata`; see the matching
    /// field on `EscalationCandidate`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub escalation_evidence: BTreeMap<String, serde_json::Value>,
    /// Independent Lean check of the obligation recorded by Z3.
    /// Recorded beside `z3_check_result`; never changes proof status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean_dual_check: Option<LeanResultMetadata>,
    /// P8-A: Counterexample validation status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counterexample_validation: Option<CounterexampleValidationMetadata>,
    /// P9: Reconstruction loss inferred from a Z3 SAT counterexample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconstruction_loss: Option<ReconstructionLoss>,
    /// P9-F: Self-correction loop metadata for this atom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_correction_metadata: Option<SelfCorrectionMetadata>,
    /// P8-A: Symbol provenance for uninterpreted symbols.
    #[serde(default)]
    pub symbol_provenance: Vec<SymbolProvenance>,
    /// P8-A: Unused hypothesis report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unused_hypotheses: Option<UnusedHypothesisMetadata>,
    #[serde(default)]
    pub solver_process_metadata: Option<SolverProcessMetadata>,
    /// P8-G: Fingerprint of the retry budget policy used by the healing/escalation loop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_policy_fingerprint: Option<String>,
    /// P8-G: Summary of retry attempts leading to this certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_summary: Option<AttemptSummary>,
    /// P8-G: Cost/success metrics for budget feedback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_success_metrics: Option<CostSuccessMetrics>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SelfCorrectionMetadata {
    #[serde(default)]
    pub repair_attempts: u32,
    #[serde(default)]
    pub converged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_error: Option<String>,
    #[serde(default)]
    pub consecutive_successes: u32,
    #[serde(default)]
    pub token_cost: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SelfCorrectionSummary {
    #[serde(default)]
    pub total_atoms: u32,
    #[serde(default)]
    pub converged_atoms: u32,
    #[serde(default)]
    pub convergence_rate: f64,
    #[serde(default)]
    pub average_repair_attempts: f64,
    #[serde(default)]
    pub total_token_cost: u64,
}

impl SelfCorrectionSummary {
    pub fn from_atom_metadata(atoms: &[AtomCertificate]) -> Option<Self> {
        let metadata: Vec<&SelfCorrectionMetadata> = atoms
            .iter()
            .filter_map(|atom| atom.self_correction_metadata.as_ref())
            .collect();
        if metadata.is_empty() {
            return None;
        }
        let total_atoms = metadata.len() as u32;
        let converged_atoms = metadata.iter().filter(|item| item.converged).count() as u32;
        let total_repair_attempts: u32 = metadata.iter().map(|item| item.repair_attempts).sum();
        let total_token_cost: u64 = metadata.iter().map(|item| item.token_cost).sum();
        Some(Self {
            total_atoms,
            converged_atoms,
            convergence_rate: converged_atoms as f64 / total_atoms as f64,
            average_repair_attempts: total_repair_attempts as f64 / total_atoms as f64,
            total_token_cost,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IntentFidelity {
    #[serde(default)]
    pub natural_language_prompt_hash: Option<String>,
    #[serde(default)]
    pub spec_traceability_score: f64,
    #[serde(default)]
    pub semantic_drift_detected: bool,
    #[serde(default)]
    pub manual_review_required: bool,
}

#[derive(Debug, Clone, Default)]
pub struct HarnessCertificateMetadata {
    pub harness_contract: Option<String>,
    pub intent_fidelity: Option<IntentFidelity>,
    pub artifact_paths: Option<Vec<String>>,
    pub budget_policy_fingerprint: Option<String>,
}

pub type IntentFidelityMetadata = IntentFidelity;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SolverProcessMetadata {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cache_key: String,
    #[serde(default)]
    pub generation_id: String,
    #[serde(default)]
    pub solver_config_fingerprint: String,
    #[serde(default)]
    pub timeout_ms: u64,
    #[serde(default)]
    pub cancel_reason: Option<String>,
    #[serde(default)]
    pub process_start_time: String,
    #[serde(default)]
    pub process_end_time: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetPolicy {
    pub max_attempts: u32,
    pub max_tokens: u64,
    pub max_solver_time_ms: u64,
    pub max_semantic_delta: f64,
    pub action_class_limits: BTreeMap<String, ActionClassLimit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionClassLimit {
    pub max_attempts: u32,
    pub max_tokens: u64,
    pub max_lean_escalations: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptSummary {
    pub total_attempts: u32,
    pub attempts_by_action_class: BTreeMap<String, u32>,
    pub final_action_class: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostSuccessMetrics {
    pub attempts_to_success: u32,
    pub tokens_to_success: u64,
    pub solver_seconds_to_success: f64,
    pub spec_drift_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CounterexampleValidationMetadata {
    #[serde(default)]
    pub validation_status: String,
    #[serde(default)]
    pub validated_at: String,
    #[serde(default)]
    pub failed_constraints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UnusedHypothesisMetadata {
    #[serde(default)]
    pub unused_requires: Vec<String>,
    #[serde(default)]
    pub unused_invariants: Vec<String>,
    #[serde(default)]
    pub unused_effect_constraints: Vec<String>,
    #[serde(default)]
    pub minimal_constraint_set: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LeanResultMetadata {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub theorem_name: String,
    #[serde(default)]
    pub translator_version: String,
    #[serde(default)]
    pub bridge_lemma_hash: String,
    #[serde(default)]
    pub proof_path: String,
    #[serde(default)]
    pub diagnostics: Vec<String>,
    /// `false` when the theorem was discharged by a live generated proof
    /// rather than a pre-written witness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_witness_used: Option<bool>,
    /// Wall-clock Lean cost, including any automatic tactic search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean_solver_time_s: Option<f64>,
    /// Provenance of the automatic tactic search
    /// (mumei-lean `docs/LEAN_TRANSLATOR_SPEC.md` §12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tactic_search: Option<TacticSearchMetadata>,
    /// Kernel axioms reported by the Lean bridge audit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_axioms: Option<Vec<String>>,
    /// Result of the Lean kernel-axiom audit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axiom_audit: Option<String>,
    /// Exact declaration text for the theorem statement checked by the Lean kernel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_statement: Option<String>,
    // Optional so legacy producers and consumers keep the existing certificate representation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<SecondCheckerOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obligation_binding: Option<ObligationBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refutation: Option<SecondCheckerRefutation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondCheckerOutcome {
    Discharged,
    Refuted,
    Nondecision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SecondCheckerRefutation {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assignments: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub violated_clause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refutation_theorem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub witness_digest: Option<String>,
}

impl SecondCheckerRefutation {
    pub fn is_concrete(&self) -> bool {
        if !self.assignments.is_empty() {
            return self
                .assignments
                .iter()
                .all(|(name, value)| !name.trim().is_empty() && !value.trim().is_empty());
        }
        self.refutation_theorem
            .as_deref()
            .is_some_and(|theorem| !theorem.trim().is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ObligationBinding {
    pub atom: String,
    pub content_hash: String,
    pub proof_hash: String,
    #[serde(default)]
    pub encoding: ProofEncoding,
    pub obligation_digest: String,
}

impl ObligationBinding {
    /// Identity only, not proof of execution. The digest is lowercase SHA-256
    /// of the versioned prefix and compact UTF-8 JSON array of identity strings.
    pub fn for_atom(atom: &AtomCertificate) -> Self {
        let identity = serde_json::to_vec(&(
            atom.name.as_str(),
            atom.content_hash.as_str(),
            atom.proof_hash.as_str(),
            atom.encoding.as_str(),
        ))
        .expect("obligation identity strings are serializable");
        let mut digest = Sha256::new();
        digest.update(b"mumei:second-checker:obligation:v1\0");
        digest.update(identity);
        Self {
            atom: atom.name.clone(),
            content_hash: atom.content_hash.clone(),
            proof_hash: atom.proof_hash.clone(),
            encoding: atom.encoding,
            obligation_digest: hex::encode(digest.finalize()),
        }
    }

    pub fn matches(&self, atom: &AtomCertificate) -> bool {
        !atom.content_hash.is_empty()
            && !atom.proof_hash.is_empty()
            && self.atom == atom.name
            && self.content_hash == atom.content_hash
            && self.proof_hash == atom.proof_hash
            && self.encoding == atom.encoding
            && self.obligation_digest == Self::for_atom(atom).obligation_digest
    }
}

/// Automatic tactic search provenance emitted by the mumei-lean bridge.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TacticSearchMetadata {
    #[serde(default)]
    pub stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted_tactic: Option<String>,
    #[serde(default)]
    pub candidates_tried: Vec<String>,
    #[serde(default)]
    pub search_time_s: f64,
    #[serde(default)]
    pub exhausted: bool,
    #[serde(default)]
    pub timed_out: bool,
    /// The `manual_lemma_reason` the adopted tactic replaced, kept as
    /// provenance after promotion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes_manual_lemma_reason: Option<String>,
}

/// SMT encoding of a proof obligation. The default unbounded-integer
/// encoding (`int`) cannot express bitwise contracts; atoms using bitwise
/// operators or opting in with `semantics: bitvec;` are verified in the
/// fixed-width `BV(64)` encoding (`bv64`). The encoding is part of the
/// obligation's semantics: the Lean bridge must lower `bv64` obligations to
/// `BitVec 64` theorems, and evidence produced under one encoding never
/// applies to the other. Absent in serialized form means `int`, so the field
/// is additive and backwards compatible.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProofEncoding {
    #[default]
    Int,
    Bv64,
}

impl ProofEncoding {
    pub fn as_str(self) -> &'static str {
        match self {
            ProofEncoding::Int => "int",
            ProofEncoding::Bv64 => "bv64",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EscalationCandidate {
    pub name: String,
    pub z3_check_result: String,
    pub z3_result_class: String,
    pub status: String,
    pub content_hash: String,
    pub proof_hash: String,
    pub dependencies: Vec<String>,
    pub effects: Vec<String>,
    pub requires: String,
    pub ensures: String,
    /// Atom body, needed by the mumei-lean bridge to relate `result` to the
    /// computation: without it a generated theorem states an unprovable goal
    /// over an unconstrained `result`.
    #[serde(default)]
    pub body_expr: String,
    #[serde(default)]
    pub body_summary: String,
    #[serde(default)]
    pub encoding: ProofEncoding,
    /// Evidence-generation metadata for this escalation candidate.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_optional_evidence_generation"
    )]
    pub evidence_generation: Option<EvidenceGenerationMetadata>,
    pub escalation_reason: EscalationReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logic_fragment_tag: Option<LogicFragment>,
    pub logic_fragment_tags: Vec<String>,
    #[serde(default)]
    pub translator_version: String,
    #[serde(default)]
    pub binder_mapping: BTreeMap<String, String>,
    #[serde(default)]
    pub bridge_lemma_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_lemma_reason: Option<String>,
    #[serde(default)]
    pub translator_ir: TranslatorIRMetadata,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean_metadata: Option<LeanResultMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean_result_metadata: Option<LeanResultMetadata>,
    /// What kind of proof obligation this candidate represents. Today every
    /// escalation candidate is a postcondition obligation; the discriminator
    /// exists so future obligation kinds (frame conditions, invariant
    /// preservation, ...) can share the bundle format without a breaking
    /// schema change.
    #[serde(default = "default_obligation_kind")]
    pub obligation_kind: String,
    /// Generic per-backend escalation evidence, keyed by backend id
    /// (`mumei_core::escalation::EscalationBackend::id`). Dual-written
    /// alongside the legacy backend-named metadata fields so existing
    /// certificates stay valid; new backends record their evidence here
    /// without schema changes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub escalation_evidence: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EscalationBundleSummary {
    pub total_atoms: usize,
    pub candidate_count: usize,
    pub by_reason: BTreeMap<String, usize>,
    pub by_logic_fragment: BTreeMap<String, usize>,
    #[serde(default)]
    pub by_z3_result_class: BTreeMap<String, usize>,
    #[serde(default)]
    pub by_encoding: BTreeMap<String, usize>,
}

/// Schema version written for new escalation bundles. Version 1 is every
/// bundle emitted before the field existed; version 2 adds
/// `bundle_schema_version` itself plus the per-candidate `obligation_kind`
/// discriminator. Kept separate from the legacy free-form `version` string
/// so existing consumers reading `"1.0"` are undisturbed.
pub const ESCALATION_BUNDLE_SCHEMA_VERSION: u32 = 2;

fn default_bundle_schema_version() -> u32 {
    // Bundles written before the field existed are schema version 1.
    1
}

fn default_obligation_kind() -> String {
    "postcondition".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EscalationBundle {
    pub version: String,
    #[serde(default = "default_bundle_schema_version")]
    pub bundle_schema_version: u32,
    pub timestamp: String,
    pub file: String,
    #[serde(default)]
    pub mumei_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_version: Option<String>,
    pub summary: EscalationBundleSummary,
    pub candidates: Vec<EscalationCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HumanReviewEntry {
    #[serde(rename = "name")]
    pub atom_name: String,
    #[serde(rename = "reason")]
    pub review_reason: String,
    pub priority: HumanReviewPriority,
    pub spec_text: String,
    pub suggested_action: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HumanReviewPriority {
    Critical,
    High,
    Medium,
}

impl HumanReviewPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            HumanReviewPriority::Critical => "critical",
            HumanReviewPriority::High => "high",
            HumanReviewPriority::Medium => "medium",
        }
    }

    pub(crate) fn rank(self) -> u8 {
        match self {
            HumanReviewPriority::Critical => 0,
            HumanReviewPriority::High => 1,
            HumanReviewPriority::Medium => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HumanReviewQueue {
    pub version: String,
    pub timestamp: String,
    pub file: String,
    pub atoms: Vec<HumanReviewEntry>,
}

///
/// Bundles are produced by `scripts/bundle_std_certs.py` and consumed
/// here as a fallback when a per-module certificate is missing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProofBundle {
    /// Bundle schema version (currently `"1.0"`).
    pub bundle_version: String,
    /// ISO 8601 timestamp of bundle generation.
    pub generated_at: String,
    /// mumei version string the bundle was produced for.
    #[serde(default)]
    pub mumei_version: String,
    /// Module key → embedded ProofCertificate.
    ///
    /// Keys use the canonical `std/<dir>/<stem>` form, e.g.
    /// `"std/core"`, `"std/container/safe_list"`. The trailing `.mm`
    /// is stripped.
    pub modules: HashMap<String, ProofCertificate>,
    /// Aggregate statistics across all modules.
    #[serde(default)]
    pub summary: BundleSummary,
}

/// Aggregate statistics embedded in a [`ProofBundle`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BundleSummary {
    pub total_modules: usize,
    pub all_verified: usize,
    pub partial_verified: usize,
    pub total_atoms: usize,
    pub proven_atoms: usize,
}
