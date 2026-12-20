use super::{ClaimBook, Freshness};
use crate::parser::{Atom, ClauseTrustMode, Item, TrustLevel};
use crate::proof_cert::{
    self, status, AcceptancePath, AtomCertificate, CertificateHashCheck, LeanDualCheck,
    ProofCertificate, ProofEncoding, ReusePolicy, CERTIFICATE_VERSION, EVIDENCE_GENERATION_SCHEMA,
};
use crate::resolver::{collect_callees_from_atom, VERIFIER_POLICY_VERSION};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const PROFILE: &str = "closed-integer-contracts/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Specification,
    Normalization,
    Obligation,
    Serialization,
    Checker,
    Acceptance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Relationship {
    Shared,
    SharedInput,
    DistinctCheckers,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StageTrust {
    stage: Stage,
    relationship: Relationship,
    guarantee: String,
    added_trust: String,
    recheck: String,
}

fn stage_table() -> Vec<StageTrust> {
    use Relationship::*;
    use Stage::*;
    [
        (Specification, Shared, "Both paths start from the same contract and body.", "Source author and specification adequacy.", "Review the source; agreement does not check intent."),
        (Normalization, Shared, "The current source matches the recorded atom content.", "Core parser, lowering and content identity.", "Re-derive atom content from the current source."),
        (Obligation, SharedInput, "The solver query and translated theorem target the recorded obligation.", "Core encoding, exported IR, theorem translation and bridge lemmas.", "Compare certificate inputs; no independent reconstruction of the source obligation."),
        (Serialization, SharedInput, "The bridge copy retains the original typed certificate payload.", "Certificate writer, both readers, and caller-pinned bridge output.", "Check the original integrity, bridge output digest and normalized payload identity."),
        (Checker, DistinctCheckers, "A Z3 discharge is backed by a Lean kernel-checked proof.", "Solver, Lean kernel, and audited axioms; translation is not independently validated here.", "Run both checkers and audit the Lean theorem's axioms."),
        (Acceptance, Shared, "Every in-scope atom must agree under one opt-in policy.", "The trusted producer job and this consumer gate.", "Recheck source, identity, typed acceptance path and audit; rerun the producer job for fresh execution."),
    ]
    .into_iter()
    .map(|(stage, relationship, guarantee, added_trust, recheck)| StageTrust {
        stage,
        relationship,
        guarantee: guarantee.into(),
        added_trust: added_trust.into(),
        recheck: recheck.into(),
    })
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocker {
    BridgeInputUnavailable,
    BridgeDigestMismatch,
    BridgeInputInvalid,
    MissingOriginal,
    OriginalIntegrity,
    OriginalCertificateVersion,
    OriginalPolicy,
    UnsupportedSource,
    EmptyScope,
    AtomSetMismatch,
    EvidenceIdentityMismatch,
    AcceptanceAuthority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Comparison {
    Agreement,
    Disagreement,
    Incomparable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    BothDischarged,
    OppositeDecisions,
    UnboundEvidence,
    Unknown,
    ResourceLimit,
    Timeout,
    NoSolverDecision,
    StaleSource,
    UnsupportedAtom,
    NotFreshZ3,
    UncheckedQuantifiedPrecondition,
    SpecificationNotValidated,
    UnsatisfiableSpecification,
    NoLeanProof,
    StaleLeanProof,
    LeanAuditNotPassed,
    LeanNotVerified,
    NotLiveLean,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AtomComparison {
    atom: String,
    comparison: Comparison,
    reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DualCheckerReport {
    profile: String,
    accepted: bool,
    agreement: usize,
    comparable: usize,
    incomparable: usize,
    blockers: BTreeSet<Blocker>,
    atoms: Vec<AtomComparison>,
    stages: Vec<StageTrust>,
}

impl DualCheckerReport {
    pub fn accepted(&self) -> bool {
        self.accepted
    }

    pub fn summary(&self) -> String {
        format!(
            "Dual-checker release: {} ({} agreement, {} comparable, {} incomparable)",
            if self.accepted {
                "accepted"
            } else {
                "rejected"
            },
            self.agreement,
            self.comparable,
            self.incomparable
        )
    }

    pub(super) fn append_markdown(&self, markdown: &mut String) {
        fn label(value: impl Serialize) -> String {
            serde_json::to_value(value)
                .expect("report vocabulary is serializable")
                .as_str()
                .expect("report vocabulary is a string")
                .to_owned()
        }
        writeln!(
            markdown,
            "## Dual-checker release ({})\n\n{}\n",
            self.profile,
            self.summary()
        )
        .unwrap();
        for blocker in &self.blockers {
            writeln!(markdown, "- Blocker: `{}`", label(blocker)).unwrap();
        }
        if !self.blockers.is_empty() {
            markdown.push('\n');
        }
        markdown.push_str("| Atom | Comparison | Reason |\n|---|---|---|\n");
        for atom in &self.atoms {
            writeln!(
                markdown,
                "| `{}` | `{}` | `{}` |",
                atom.atom,
                label(atom.comparison),
                label(atom.reason)
            )
            .unwrap();
        }
        markdown.push_str("\n| Stage | Relationship | Guarantee on acceptance | Added trust | Recheck |\n|---|---|---|---|---|\n");
        for stage in &self.stages {
            writeln!(
                markdown,
                "| `{}` | `{}` | {} | {} | {} |",
                label(stage.stage),
                label(stage.relationship),
                stage.guarantee,
                stage.added_trust,
                stage.recheck
            )
            .unwrap();
        }
        markdown.push('\n');
    }
}

fn index(cert: &ProofCertificate) -> Option<BTreeMap<&str, &AtomCertificate>> {
    let atoms: BTreeMap<_, _> = cert
        .atoms
        .iter()
        .map(|atom| (atom.name.as_str(), atom))
        .collect();
    (atoms.len() == cert.atoms.len()).then_some(atoms)
}

fn payload_matches(original: &ProofCertificate, bridge: &ProofCertificate) -> bool {
    // The bridge drops the derived hash, describes its run in the harness
    // contract, and appends translation diagnostics and available lemmas.
    let mut bridge = bridge.clone();
    bridge
        .certificate_hash
        .clone_from(&original.certificate_hash);
    bridge
        .harness_contract
        .clone_from(&original.harness_contract);
    for (atom, original) in bridge.atoms.iter_mut().zip(&original.atoms) {
        atom.lean_dual_check = None;
        let ir = &mut atom.translator_ir;
        let original_ir = &original.translator_ir;
        for (expanded, original) in [
            (&mut ir.lowering_rules, &original_ir.lowering_rules),
            (&mut ir.semantic_gap_notes, &original_ir.semantic_gap_notes),
            (&mut ir.proof_trace_hints, &original_ir.proof_trace_hints),
            (
                &mut ir.requires_bridge_lemmas,
                &original_ir.requires_bridge_lemmas,
            ),
        ] {
            if !expanded.starts_with(original) {
                return false;
            }
            expanded.truncate(original.len());
        }
    }
    match (serde_json::to_value(original), serde_json::to_value(bridge)) {
        (Ok(original), Ok(bridge)) => original == bridge,
        _ => false,
    }
}

fn compare(
    source: &Atom,
    fresh: bool,
    original: &AtomCertificate,
    bridge: &AtomCertificate,
) -> (Comparison, Reason) {
    use Comparison::*;
    use Reason::*;
    match original.z3_check_result.as_str() {
        status::Z3_UNKNOWN => return (Incomparable, Unknown),
        status::Z3_RESOURCE_LIMIT => return (Incomparable, ResourceLimit),
        status::Z3_TIMEOUT => return (Incomparable, Timeout),
        status::Z3_UNSAT | status::Z3_SAT => {}
        _ => return (Incomparable, NoSolverDecision),
    }
    if !fresh {
        return (Incomparable, StaleSource);
    }
    if source.trust_level != TrustLevel::Verified
        || source.is_async
        || !source.effects.is_empty()
        || !source.effect_pre.is_empty()
        || !source.effect_post.is_empty()
        || !source.resources.is_empty()
        || !source.consumed_names().is_empty()
        || source
            .clause_modes
            .iter()
            .any(|clause| clause.mode == ClauseTrustMode::Assume)
        || !source.type_params.is_empty()
        || !source.where_bounds.is_empty()
        || source.return_type.as_deref().unwrap_or("i64") != "i64"
        || source.params.iter().any(|param| {
            param.type_name.as_deref().unwrap_or("i64") != "i64" || param.is_ref || param.is_ref_mut
        })
        || !collect_callees_from_atom(source).is_empty()
        || !original.dependencies.is_empty()
        || original
            .dependency_hashes
            .as_ref()
            .is_some_and(|hashes| !hashes.is_empty())
        || !original.effects.is_empty()
        || !original.assumed_clauses.is_empty()
        || !original.skipped_clause_details.is_empty()
        || original.encoding != ProofEncoding::Int
        || original
            .evidence_generation
            .as_ref()
            .is_none_or(|generation| {
                generation.schema != EVIDENCE_GENERATION_SCHEMA
                    || generation.semantic_model.integer_encoding != ProofEncoding::Int
                    || generation.additional_checks.fixed_width_overflow_check
            })
        || original.proof_hash.is_empty()
    {
        return (Incomparable, UnsupportedAtom);
    }
    match proof_cert::lean_dual_check_status(bridge) {
        LeanDualCheck::Absent => (Incomparable, NoLeanProof),
        LeanDualCheck::Stale => (Incomparable, StaleLeanProof),
        LeanDualCheck::AxiomRejected => (Incomparable, LeanAuditNotPassed),
        // A failed Lean proof attempt is not a counterexample.
        LeanDualCheck::NotVerified
            if bridge
                .lean_dual_check
                .as_ref()
                .and_then(|proof| proof.tactic_search.as_ref())
                .is_some_and(|search| search.timed_out) =>
        {
            (Incomparable, Timeout)
        }
        LeanDualCheck::NotVerified => (Incomparable, LeanNotVerified),
        LeanDualCheck::Passed
            if !bridge
                .lean_dual_check
                .as_ref()
                .is_some_and(|proof| proof.known_witness_used == Some(false)) =>
        {
            (Incomparable, NotLiveLean)
        }
        LeanDualCheck::Passed if original.z3_check_result == status::Z3_SAT => {
            (Disagreement, OppositeDecisions)
        }
        LeanDualCheck::Passed
            if original.acceptance_path != Some(AcceptancePath::FreshZ3)
                || original.status != status::VERIFIED =>
        {
            (Incomparable, NotFreshZ3)
        }
        // The specification checker reads the residual `requires` text,
        // not the quantifiers the parser extracted from it.
        LeanDualCheck::Passed
            if !source.forall_constraints.is_empty() || !original.forall_constraints.is_empty() =>
        {
            (Incomparable, UncheckedQuantifiedPrecondition)
        }
        LeanDualCheck::Passed => match original.spec_validation_result.as_ref() {
            // A successful query alone does not establish that the primary
            // checker validated the precondition.
            Some(spec) if !spec.is_satisfiable => (Incomparable, UnsatisfiableSpecification),
            Some(spec) if spec.checked_requires && spec.status == "satisfiable" => {
                (Agreement, BothDischarged)
            }
            _ => (Incomparable, SpecificationNotValidated),
        },
    }
}

pub fn evaluate(
    book: &ClaimBook,
    source: &[Item],
    original: Option<&ProofCertificate>,
    bridge: Result<&ProofCertificate, Blocker>,
) -> DualCheckerReport {
    let mut blockers = BTreeSet::new();
    let source_atoms: BTreeMap<_, _> = source
        .iter()
        .filter_map(|item| match item {
            Item::Atom(atom) => Some((atom.name.as_str(), atom)),
            _ => None,
        })
        .collect();
    if source.iter().any(|item| !matches!(item, Item::Atom(_))) {
        blockers.insert(Blocker::UnsupportedSource);
    }
    if book.claims.is_empty() {
        blockers.insert(Blocker::EmptyScope);
    }
    if source_atoms.len() != source.len() || source_atoms.len() != book.claims.len() {
        blockers.insert(Blocker::AtomSetMismatch);
    }
    if let Some(original) = original {
        if !matches!(
            proof_cert::check_certificate_hash(original),
            CertificateHashCheck::Match
        ) {
            blockers.insert(Blocker::OriginalIntegrity);
        }
        if original.verifier_policy_version != VERIFIER_POLICY_VERSION {
            blockers.insert(Blocker::OriginalPolicy);
        }
        if original.version != CERTIFICATE_VERSION {
            blockers.insert(Blocker::OriginalCertificateVersion);
        }
        if proof_cert::validate_certificate_authority(original, &ReusePolicy::no_reuse()).is_err() {
            blockers.insert(Blocker::AcceptanceAuthority);
        }
    } else {
        blockers.insert(Blocker::MissingOriginal);
    }
    let bridge = bridge
        .inspect_err(|reason| {
            blockers.insert(*reason);
        })
        .ok();
    let indices = original.zip(bridge).and_then(|(original, bridge)| {
        let indices = index(original)
            .zip(index(bridge))
            .filter(|(a, b)| a.keys().eq(source_atoms.keys()) && b.keys().eq(source_atoms.keys()));
        if indices.is_none() {
            blockers.insert(Blocker::AtomSetMismatch);
        } else if !payload_matches(original, bridge) {
            blockers.insert(Blocker::EvidenceIdentityMismatch);
        }
        indices
    });
    let atoms: Vec<_> = book
        .claims
        .iter()
        .map(|claim| {
            let (comparison, reason) = if blockers.is_empty() {
                indices
                    .as_ref()
                    .and_then(|(a, b)| {
                        Some(compare(
                            source_atoms.get(claim.atom.as_str())?,
                            claim.freshness == Freshness::Fresh,
                            a.get(claim.atom.as_str())?,
                            b.get(claim.atom.as_str())?,
                        ))
                    })
                    .unwrap_or((Comparison::Incomparable, Reason::UnboundEvidence))
            } else {
                (Comparison::Incomparable, Reason::UnboundEvidence)
            };
            AtomComparison {
                atom: claim.atom.clone(),
                comparison,
                reason,
            }
        })
        .collect();
    let agreement = atoms
        .iter()
        .filter(|atom| atom.comparison == Comparison::Agreement)
        .count();
    let incomparable = atoms
        .iter()
        .filter(|atom| atom.comparison == Comparison::Incomparable)
        .count();
    DualCheckerReport {
        profile: PROFILE.into(),
        accepted: blockers.is_empty() && agreement > 0 && agreement == atoms.len(),
        agreement,
        comparable: atoms.len() - incomparable,
        incomparable,
        blockers,
        atoms,
        stages: stage_table(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser, verification};
    use serde_json::json;

    fn atom() -> Atom {
        let mut items = parser::parse_module(
            "atom sample(x: i64) -> i64\n  requires: true;\n  ensures: result == x;\n  body: x;",
        );
        let Item::Atom(atom) = items.remove(0) else {
            panic!("expected atom")
        };
        atom
    }

    fn entry(result: &str, verification_status: &str) -> AtomCertificate {
        let mut entry: AtomCertificate = serde_json::from_value(json!({
            "name": "sample", "content_hash": "test content", "proof_hash": "test proof",
            "status": verification_status, "z3_check_result": result,
        }))
        .unwrap();
        entry.evidence_generation = Some(proof_cert::EvidenceGenerationMetadata::new(
            ProofEncoding::Int,
            false,
            false,
            true,
        ));
        entry
    }

    fn discharged() -> AtomCertificate {
        let mut entry = entry(status::Z3_UNSAT, status::VERIFIED);
        entry.acceptance_path = Some(AcceptancePath::FreshZ3);
        entry.spec_validation_result = Some(
            serde_json::from_value(json!({
                "status": "satisfiable",
                "is_satisfiable": true,
                "checked_requires": true,
                "spec_metadata": {},
                "traceability_hash": "",
                "traceability_coverage": 0,
                "checked_ensures": 1,
                "checked_refinements": 0,
                "ensures_implication_checks": 0,
                "diagnostics": [],
            }))
            .unwrap(),
        );
        entry
    }

    fn with_lean_proof(original: &AtomCertificate) -> AtomCertificate {
        let mut bridge = original.clone();
        bridge.lean_dual_check = Some(proof_cert::LeanResultMetadata {
            status: status::LEAN_STATUS_VERIFIED.into(),
            theorem_name: "sample_correct".into(),
            translator_version: verification::LEAN_TRANSLATOR_VERSION.into(),
            bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.into(),
            axiom_audit: Some("passed".into()),
            kernel_axioms: Some(vec![]),
            known_witness_used: Some(false),
            ..Default::default()
        });
        bridge
    }

    #[test]
    fn solver_nondecisions_do_not_count_even_with_a_passing_lean_record() {
        let source = atom();
        for (result, status, reason) in [
            (status::Z3_UNKNOWN, status::UNKNOWN, Reason::Unknown),
            (
                status::Z3_RESOURCE_LIMIT,
                status::UNKNOWN,
                Reason::ResourceLimit,
            ),
            (status::Z3_TIMEOUT, status::UNKNOWN, Reason::Timeout),
            (
                status::Z3_SKIPPED,
                status::SKIPPED,
                Reason::NoSolverDecision,
            ),
            (
                status::Z3_SPURIOUS_CANDIDATE,
                status::FAILED,
                Reason::NoSolverDecision,
            ),
        ] {
            let original = entry(result, status);
            assert_eq!(
                compare(&source, true, &original, &with_lean_proof(&original)),
                (Comparison::Incomparable, reason),
            );
        }
    }

    #[test]
    fn opposite_decisions_are_comparable_but_not_agreement() {
        let original = entry(status::Z3_SAT, status::FAILED);
        assert_eq!(
            compare(&atom(), true, &original, &with_lean_proof(&original)),
            (Comparison::Disagreement, Reason::OppositeDecisions),
        );
    }

    #[test]
    fn hoisted_quantified_preconditions_are_incomparable_even_when_both_checkers_discharge() {
        let original = discharged();
        let bridge = with_lean_proof(&original);
        for quantifier in ["forall", "exists"] {
            let items = parser::parse_module_checked(&format!(
                "atom sample(x: i64) -> i64
                 requires: {quantifier}(i, 0, 2, i >= 0);
                 ensures: result == x;
                 body: x;"
            ))
            .unwrap();
            let Item::Atom(source) = &items[0] else {
                panic!("expected atom")
            };
            assert_eq!(source.requires, "true");
            assert_eq!(source.forall_constraints.len(), 1);
            assert_eq!(
                compare(source, true, &original, &bridge),
                (
                    Comparison::Incomparable,
                    Reason::UncheckedQuantifiedPrecondition
                ),
            );
        }
    }

    #[test]
    fn unchecked_or_unsatisfiable_preconditions_are_incomparable() {
        let source = atom();
        let mut original = discharged();
        let spec = original.spec_validation_result.as_mut().unwrap();
        spec.checked_requires = false;
        assert_eq!(
            compare(&source, true, &original, &with_lean_proof(&original)),
            (Comparison::Incomparable, Reason::SpecificationNotValidated),
        );
        original
            .spec_validation_result
            .as_mut()
            .unwrap()
            .is_satisfiable = false;
        assert_eq!(
            compare(&source, true, &original, &with_lean_proof(&original)),
            (Comparison::Incomparable, Reason::UnsatisfiableSpecification),
        );
        let spec = original.spec_validation_result.as_mut().unwrap();
        spec.checked_requires = true;
        spec.is_satisfiable = true;
        spec.status = "unknown_fragment".into();
        assert_eq!(
            compare(&source, true, &original, &with_lean_proof(&original)),
            (Comparison::Incomparable, Reason::SpecificationNotValidated),
        );
        original.spec_validation_result = None;
        assert_eq!(
            compare(&source, true, &original, &with_lean_proof(&original)),
            (Comparison::Incomparable, Reason::SpecificationNotValidated),
        );
    }

    #[test]
    fn unsupported_generation_modes_are_incomparable() {
        let source = atom();
        let mut original = discharged();
        original
            .evidence_generation
            .as_mut()
            .unwrap()
            .additional_checks
            .fixed_width_overflow_check = true;
        assert_eq!(
            compare(&source, true, &original, &with_lean_proof(&original)),
            (Comparison::Incomparable, Reason::UnsupportedAtom),
        );
        let generation = original.evidence_generation.as_mut().unwrap();
        generation.additional_checks.fixed_width_overflow_check = false;
        generation.schema = "unrecognized".into();
        assert_eq!(
            compare(&source, true, &original, &with_lean_proof(&original)),
            (Comparison::Incomparable, Reason::UnsupportedAtom),
        );
    }

    #[test]
    fn lean_attempt_failure_audit_drift_and_witnesses_are_incomparable() {
        let source = atom();
        let original = discharged();
        let fresh_bridge = with_lean_proof(&original);
        assert_eq!(
            compare(&source, true, &original, &fresh_bridge),
            (Comparison::Agreement, Reason::BothDischarged)
        );
        for (reason, change) in [
            (Reason::LeanNotVerified, "failed"),
            (Reason::Timeout, "timeout"),
            (Reason::StaleLeanProof, "stale"),
            (Reason::LeanAuditNotPassed, "audit"),
            (Reason::NotLiveLean, "witness"),
        ] {
            let mut bridge = fresh_bridge.clone();
            let metadata = bridge.lean_dual_check.as_mut().unwrap();
            match change {
                "failed" => metadata.status = "failed".into(),
                "timeout" => {
                    metadata.status = "failed".into();
                    metadata.tactic_search = Some(proof_cert::TacticSearchMetadata {
                        timed_out: true,
                        ..Default::default()
                    });
                }
                "stale" => metadata.translator_version = "old".into(),
                "audit" => metadata.kernel_axioms = Some(vec!["sorryAx".into()]),
                "witness" => metadata.known_witness_used = Some(true),
                _ => unreachable!(),
            }
            assert_eq!(
                compare(&source, true, &original, &bridge),
                (Comparison::Incomparable, reason)
            );
        }
    }
}
