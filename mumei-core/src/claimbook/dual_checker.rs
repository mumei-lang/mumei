use super::{ClaimBook, Freshness};
use crate::parser::{Atom, ClauseTrustMode, Item, TrustLevel};
use crate::proof_cert::{
    self, status, AcceptancePath, AtomCertificate, CertificateHashCheck, LeanDualCheck,
    ProofCertificate, ProofEncoding, ReusePolicy, SecondCheckerOutcome, CERTIFICATE_VERSION,
    EVIDENCE_GENERATION_SCHEMA,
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
    BothRefuted,
    OppositeDecisions,
    UnboundEvidence,
    ObligationBindingMismatch,
    UncheckableRefutation,
    SecondCheckerNondecision,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    second_checker_outcome: Option<SecondCheckerOutcome>,
    #[serde(default)]
    obligation_bound: bool,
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
        markdown.push_str("| Atom | Comparison | Reason | Second checker outcome | Obligation bound |\n|---|---|---|---|---|\n");
        for atom in &self.atoms {
            writeln!(
                markdown,
                "| `{}` | `{}` | `{}` | {} | {} |",
                atom.atom,
                label(atom.comparison),
                label(atom.reason),
                atom.second_checker_outcome
                    .map(|outcome| format!("`{}`", label(outcome)))
                    .unwrap_or_else(|| "—".to_owned()),
                if atom.obligation_bound { "yes" } else { "no" },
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
    let metadata = bridge.lean_dual_check.as_ref();
    let binding = metadata.and_then(|proof| proof.obligation_binding.as_ref());
    if binding.is_some_and(|binding| !binding.matches(original)) {
        return (Incomparable, ObligationBindingMismatch);
    }
    if binding.is_none()
        && metadata.is_some_and(|proof| proof.outcome == Some(SecondCheckerOutcome::Discharged))
    {
        return (Incomparable, UnboundEvidence);
    }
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
    // The specification checker reads the residual `requires` text,
    // not the quantifiers the parser extracted from it.
    let unchecked_quantified_precondition =
        !source.forall_constraints.is_empty() || !original.forall_constraints.is_empty();
    if let Some(proof) = metadata {
        match proof.outcome {
            Some(SecondCheckerOutcome::Nondecision) => {
                return (
                    Incomparable,
                    if proof
                        .tactic_search
                        .as_ref()
                        .is_some_and(|search| search.timed_out)
                    {
                        Timeout
                    } else {
                        SecondCheckerNondecision
                    },
                );
            }
            Some(SecondCheckerOutcome::Refuted) => {
                if binding.is_none() {
                    return (Incomparable, UnboundEvidence);
                }
                let Some(refutation) = proof.refutation.as_ref().filter(|r| r.is_concrete()) else {
                    return (Incomparable, UncheckableRefutation);
                };
                if !proof_cert::lean_result_translator_is_current(proof) {
                    return (Incomparable, StaleLeanProof);
                }
                if refutation.assignments.is_empty() {
                    // The audit must describe the refuting theorem, not a different proof.
                    if refutation.refutation_theorem.as_deref() != Some(proof.theorem_name.as_str())
                        || !proof_cert::lean_dual_check_audit_passed(proof)
                    {
                        return (Incomparable, LeanAuditNotPassed);
                    }
                    if proof.known_witness_used != Some(false) {
                        return (Incomparable, NotLiveLean);
                    }
                }
                if unchecked_quantified_precondition {
                    return (Incomparable, UncheckedQuantifiedPrecondition);
                }
                // The pinned producer supplies refutation evidence; this gate
                // checks its identity and shape, not the counterexample itself.
                return if original.z3_check_result == status::Z3_SAT {
                    (Agreement, BothRefuted)
                } else {
                    (Disagreement, OppositeDecisions)
                };
            }
            Some(SecondCheckerOutcome::Discharged) | None => {}
        }
    }
    match proof_cert::lean_dual_check_status(bridge) {
        LeanDualCheck::Absent => (Incomparable, NoLeanProof),
        LeanDualCheck::Stale => (Incomparable, StaleLeanProof),
        LeanDualCheck::AxiomRejected => (Incomparable, LeanAuditNotPassed),
        // A failed Lean proof attempt is not a counterexample.
        LeanDualCheck::NotVerified
            if metadata
                .and_then(|proof| proof.tactic_search.as_ref())
                .is_some_and(|search| search.timed_out) =>
        {
            (Incomparable, Timeout)
        }
        LeanDualCheck::NotVerified => (Incomparable, LeanNotVerified),
        LeanDualCheck::Passed
            if !metadata.is_some_and(|proof| proof.known_witness_used == Some(false)) =>
        {
            (Incomparable, NotLiveLean)
        }
        LeanDualCheck::Passed if unchecked_quantified_precondition => {
            (Incomparable, UncheckedQuantifiedPrecondition)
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
    let atoms: Vec<_> =
        book.claims
            .iter()
            .map(|claim| {
                let mut result = AtomComparison {
                    atom: claim.atom.clone(),
                    comparison: Comparison::Incomparable,
                    reason: Reason::UnboundEvidence,
                    second_checker_outcome: None,
                    obligation_bound: false,
                };
                if blockers.is_empty() {
                    let name = claim.atom.as_str();
                    if let Some((source, original, bridge)) = indices.as_ref().and_then(|(a, b)| {
                        Some((source_atoms.get(name)?, a.get(name)?, b.get(name)?))
                    }) {
                        (result.comparison, result.reason) = compare(
                            source,
                            claim.freshness == Freshness::Fresh,
                            original,
                            bridge,
                        );
                        if let Some(metadata) = &bridge.lean_dual_check {
                            result.second_checker_outcome = metadata.outcome;
                            result.obligation_bound = metadata
                                .obligation_binding
                                .as_ref()
                                .is_some_and(|binding| binding.matches(original));
                        }
                    }
                }
                result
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
        // Agreement on a failed obligation provides no release assurance.
        accepted: blockers.is_empty()
            && !atoms.is_empty()
            && atoms.iter().all(|atom| {
                atom.comparison == Comparison::Agreement && atom.reason == Reason::BothDischarged
            }),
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
    use crate::proof_cert::{ObligationBinding, SecondCheckerRefutation};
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

    fn with_explicit_outcome(
        original: &AtomCertificate,
        outcome: SecondCheckerOutcome,
    ) -> AtomCertificate {
        let mut bridge = with_lean_proof(original);
        let metadata = bridge.lean_dual_check.as_mut().unwrap();
        metadata.outcome = Some(outcome);
        metadata.obligation_binding = Some(ObligationBinding::for_atom(original));
        if outcome == SecondCheckerOutcome::Refuted {
            metadata.status = "refuted".into();
            metadata.theorem_name.clear();
            metadata.refutation = Some(SecondCheckerRefutation {
                assignments: BTreeMap::from([("x".into(), "0".into())]),
                ..Default::default()
            });
        }
        bridge
    }

    #[test]
    fn obligation_binding_has_a_stable_digest_and_requires_populated_hashes() {
        let original = discharged();
        let binding = ObligationBinding::for_atom(&original);
        assert_eq!(
            binding.obligation_digest,
            "ac0b0477b591fc0198ab1d1281733de38a49b556111b7e232f30a2c877b218c4"
        );
        assert!(binding.matches(&original));
        for field in ["content_hash", "proof_hash"] {
            let mut incomplete = original.clone();
            match field {
                "content_hash" => incomplete.content_hash.clear(),
                "proof_hash" => incomplete.proof_hash.clear(),
                _ => unreachable!(),
            }
            assert!(!ObligationBinding::for_atom(&incomplete).matches(&incomplete));
        }
        let mut wire = serde_json::to_value(&binding).unwrap();
        wire.as_object_mut().unwrap().remove("encoding");
        assert_eq!(
            serde_json::from_value::<ObligationBinding>(wire).unwrap(),
            binding
        );
    }

    #[test]
    fn explicit_decisions_compare_both_directions() {
        use Comparison::*;
        use Reason::*;
        use SecondCheckerOutcome::*;

        let source = atom();
        let primary_discharge = discharged();
        let primary_refutation = entry(status::Z3_SAT, status::FAILED);
        for (original, outcome, comparison, reason) in [
            (&primary_discharge, Discharged, Agreement, BothDischarged),
            (&primary_discharge, Refuted, Disagreement, OppositeDecisions),
            (
                &primary_refutation,
                Discharged,
                Disagreement,
                OppositeDecisions,
            ),
            (&primary_refutation, Refuted, Agreement, BothRefuted),
        ] {
            let bridge = with_explicit_outcome(original, outcome);
            assert_eq!(
                compare(&source, true, original, &bridge),
                (comparison, reason)
            );
        }
    }

    #[test]
    fn explicit_discharge_requires_binding_but_legacy_discharge_does_not() {
        let source = atom();
        let results = std::collections::HashMap::from([(
            source.name.clone(),
            (status::Z3_UNSAT.to_owned(), status::VERIFIED.to_owned()),
        )]);
        let mut original = proof_cert::generate_certificate(
            "sample.mm",
            &[&source],
            &results,
            &verification::ModuleEnv::new(),
            None,
            None,
            None,
        );
        let fixture = discharged();
        original.atoms[0].spec_validation_result = fixture.spec_validation_result;
        original.atoms[0].evidence_generation = fixture.evidence_generation;
        original.atoms[0].acceptance_path = fixture.acceptance_path;
        proof_cert::refresh_certificate_integrity(&mut original);
        let book = super::super::create_claimbook(
            "sample.mm",
            "sample.proof.json",
            Some(&original),
            &[&source],
            false,
            None,
        );
        let source = [Item::Atom(source)];
        let mut bridge = original.clone();
        bridge.atoms[0] = with_lean_proof(&original.atoms[0]);
        for (outcome, expected_status, comparison, reason, accepted) in [
            (
                None,
                LeanDualCheck::Passed,
                Comparison::Agreement,
                Reason::BothDischarged,
                true,
            ),
            (
                Some(SecondCheckerOutcome::Discharged),
                LeanDualCheck::Stale,
                Comparison::Incomparable,
                Reason::UnboundEvidence,
                false,
            ),
        ] {
            bridge.atoms[0].lean_dual_check.as_mut().unwrap().outcome = outcome;
            assert_eq!(
                proof_cert::lean_dual_check_status(&bridge.atoms[0]),
                expected_status
            );
            let report = evaluate(&book, &source, Some(&original), Ok(&bridge));
            assert!(report.blockers.is_empty(), "{:?}", report.blockers);
            assert_eq!(
                (report.atoms[0].comparison, report.atoms[0].reason),
                (comparison, reason)
            );
            assert_eq!(report.accepted(), accepted);
        }
    }

    #[test]
    fn explicit_refutation_requires_binding_concrete_evidence_and_current_translation() {
        let source = atom();
        let original = discharged();
        for (reason, change) in [
            (Reason::UnboundEvidence, "no binding"),
            (Reason::UncheckableRefutation, "no refutation"),
            (Reason::UncheckableRefutation, "blank assignment name"),
            (Reason::UncheckableRefutation, "blank assignment value"),
            (
                Reason::UncheckableRefutation,
                "blank theorem and digest only",
            ),
            (Reason::StaleLeanProof, "stale translator"),
            (Reason::StaleLeanProof, "stale lemmas"),
        ] {
            let mut bridge = with_explicit_outcome(&original, SecondCheckerOutcome::Refuted);
            let metadata = bridge.lean_dual_check.as_mut().unwrap();
            match change {
                "no binding" => metadata.obligation_binding = None,
                "no refutation" => metadata.refutation = None,
                "blank assignment name" => {
                    metadata.refutation.as_mut().unwrap().assignments =
                        BTreeMap::from([(" ".into(), "0".into())]);
                }
                "blank assignment value" => {
                    let refutation = metadata.refutation.as_mut().unwrap();
                    refutation.assignments.insert("y".into(), " ".into());
                    refutation.refutation_theorem = Some("sample_counterexample".into());
                }
                "blank theorem and digest only" => {
                    metadata.refutation = Some(SecondCheckerRefutation {
                        refutation_theorem: Some("  ".into()),
                        violated_clause: Some("ensures".into()),
                        witness_digest: Some("digest".into()),
                        ..Default::default()
                    });
                }
                "stale translator" => metadata.translator_version = "old".into(),
                "stale lemmas" => metadata.bridge_lemma_hash = "old".into(),
                _ => unreachable!(),
            }
            assert_eq!(
                compare(&source, true, &original, &bridge),
                (Comparison::Incomparable, reason),
                "{change}"
            );
        }
    }

    #[test]
    fn theorem_only_refutation_requires_current_audited_live_evidence() {
        let source = atom();
        let original = discharged();
        let mut bridge = with_explicit_outcome(&original, SecondCheckerOutcome::Refuted);
        let metadata = bridge.lean_dual_check.as_mut().unwrap();
        metadata.theorem_name = "sample_counterexample".into();
        metadata.refutation = Some(SecondCheckerRefutation {
            refutation_theorem: Some("sample_counterexample".into()),
            ..Default::default()
        });
        assert_eq!(
            compare(&source, true, &original, &bridge),
            (Comparison::Disagreement, Reason::OppositeDecisions)
        );
        for (reason, change) in [
            (Reason::LeanAuditNotPassed, "different theorem"),
            (Reason::LeanAuditNotPassed, "missing theorem"),
            (Reason::LeanAuditNotPassed, "failed audit"),
            (Reason::LeanAuditNotPassed, "no axioms record"),
            (Reason::LeanAuditNotPassed, "disallowed axiom"),
            (Reason::NotLiveLean, "known witness"),
            (Reason::NotLiveLean, "unknown witness"),
        ] {
            let mut bridge = bridge.clone();
            let metadata = bridge.lean_dual_check.as_mut().unwrap();
            match change {
                "different theorem" => metadata.theorem_name = "sample_correct".into(),
                "missing theorem" => metadata.theorem_name.clear(),
                "failed audit" => metadata.axiom_audit = Some("rejected".into()),
                "no axioms record" => metadata.kernel_axioms = None,
                "disallowed axiom" => metadata.kernel_axioms = Some(vec!["sorryAx".into()]),
                "known witness" => metadata.known_witness_used = Some(true),
                "unknown witness" => metadata.known_witness_used = None,
                _ => unreachable!(),
            }
            assert_eq!(
                compare(&source, true, &original, &bridge),
                (Comparison::Incomparable, reason),
                "{change}"
            );
        }
    }

    #[test]
    fn explicit_nondecision_is_incomparable_even_with_verified_status() {
        for original in [discharged(), entry(status::Z3_SAT, status::FAILED)] {
            let mut bridge = with_explicit_outcome(&original, SecondCheckerOutcome::Nondecision);
            assert_eq!(
                proof_cert::lean_dual_check_status(&bridge),
                LeanDualCheck::NotVerified
            );
            assert_eq!(
                compare(&atom(), true, &original, &bridge),
                (Comparison::Incomparable, Reason::SecondCheckerNondecision),
            );
            bridge.lean_dual_check.as_mut().unwrap().tactic_search =
                Some(proof_cert::TacticSearchMetadata {
                    timed_out: true,
                    ..Default::default()
                });
            assert_eq!(
                compare(&atom(), true, &original, &bridge),
                (Comparison::Incomparable, Reason::Timeout),
            );
        }
    }

    #[test]
    fn mismatches_in_each_identity_field_are_incomparable_for_every_outcome() {
        let source = atom();
        let original = discharged();
        for outcome in [
            SecondCheckerOutcome::Discharged,
            SecondCheckerOutcome::Refuted,
            SecondCheckerOutcome::Nondecision,
        ] {
            for field in ["atom", "content_hash", "proof_hash", "encoding", "digest"] {
                let mut bridge = with_explicit_outcome(&original, outcome);
                let mut other = original.clone();
                match field {
                    "atom" => other.name = "other".into(),
                    "content_hash" => other.content_hash = "other".into(),
                    "proof_hash" => other.proof_hash = "other".into(),
                    "encoding" => other.encoding = ProofEncoding::Bv64,
                    "digest" => {}
                    _ => unreachable!(),
                }
                let mut binding = ObligationBinding::for_atom(&other);
                if field == "digest" {
                    binding.obligation_digest = "0".repeat(64);
                }
                bridge.lean_dual_check.as_mut().unwrap().obligation_binding = Some(binding);
                assert_ne!(
                    proof_cert::lean_dual_check_status(&bridge),
                    LeanDualCheck::Passed
                );
                assert_eq!(
                    compare(&source, true, &original, &bridge),
                    (Comparison::Incomparable, Reason::ObligationBindingMismatch),
                    "{outcome:?}, {field}"
                );
            }
        }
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
    fn hoisted_quantified_preconditions_are_incomparable_with_bound_refutations() {
        let primary_discharge = discharged();
        let primary_refutation = entry(status::Z3_SAT, status::FAILED);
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
            for (original, outcome) in [
                (&primary_discharge, SecondCheckerOutcome::Refuted),
                (&primary_refutation, SecondCheckerOutcome::Refuted),
                (&primary_refutation, SecondCheckerOutcome::Discharged),
            ] {
                let bridge = with_explicit_outcome(original, outcome);
                assert_eq!(
                    compare(source, true, original, &bridge),
                    (
                        Comparison::Incomparable,
                        Reason::UncheckedQuantifiedPrecondition
                    ),
                );
            }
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
