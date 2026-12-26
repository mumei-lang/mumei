//! Profile descriptors and transfer judgments derived from one function's
//! independent-semantics report instead of declared by the caller.
//!
//! The narrow and wide profiles are sets of instruction families observed in
//! that function. A judgment covers only those instructions: boundary checks
//! compare the states the lifter reaches in this function, not every state.

use super::{
    covered_mnemonic, evaluate_profile_conformance, ExactSemanticsProfile,
    IndependentSemanticsReport, ProfileConformanceResult, ProfileDescriptor, ProfileEvidenceLevel,
    ProfileNondetWidth,
};
use std::collections::{BTreeMap, BTreeSet};

const OBSERVATION: &str = "independent_reference_modeled_state_and_step_location";

/// Transition relation a checked step was compared against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepRelation {
    /// The modeled successor state is determined, and the lifter's equals it.
    /// Straight-line and branch steps model registers, flags and input memory;
    /// stack and frame forms also compare slots and frame memory.
    Exact,
    /// Only part of the successor state is compared (return leaves and ABI
    /// preservation, or everything but flags the reference leaves unmodeled).
    Partial,
    /// Part of the successor state is unconstrained (call results in
    /// caller-saved registers, released outgoing argument words).
    Open,
}

impl StepRelation {
    fn nondet_width(self) -> ProfileNondetWidth {
        match self {
            Self::Exact | Self::Partial => ProfileNondetWidth::Deterministic,
            Self::Open => ProfileNondetWidth::Unbounded,
        }
    }

    /// A per-function solver check is never `Proven`, and an open step rests
    /// on the callee's contract.
    fn premise_evidence(self) -> ProfileEvidenceLevel {
        match self {
            Self::Exact | Self::Partial => ProfileEvidenceLevel::Checked,
            Self::Open => ProfileEvidenceLevel::Assumed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProfileInstructionFamily {
    FiniteAlu,
    MemoryAccess,
    Branch,
    CallBoundary,
    Other,
}

impl ProfileInstructionFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FiniteAlu => "finite_alu",
            Self::MemoryAccess => "memory_access",
            Self::Branch => "branch",
            Self::CallBoundary => "call_boundary",
            Self::Other => "other",
        }
    }

    fn of(mnemonic: &str, operands: &str) -> Self {
        let address_only = mnemonic.starts_with("lea") || mnemonic.starts_with("nop");
        if mnemonic.starts_with("call") || mnemonic.starts_with("ret") {
            Self::CallBoundary
        } else if mnemonic.starts_with('j') {
            Self::Branch
        } else if mnemonic.starts_with("push")
            || mnemonic.starts_with("pop")
            || mnemonic == "leave"
            || (operands.contains('(') && !address_only)
        {
            Self::MemoryAccess
        } else if address_only || covered_mnemonic(mnemonic) {
            Self::FiniteAlu
        } else {
            Self::Other
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedProfileJudgment {
    pub conformance: ProfileConformanceResult,
    /// Instructions of this function that belong to the narrow families.
    pub narrow_instructions: usize,
    /// Every instruction of this function is in a narrow family, which is the
    /// premise for carrying narrow traces back from the wide profile.
    pub program_in_narrow_scope: bool,
}

/// Each instruction offset with its family and, only when every record for the
/// offset agreed, the relation it was checked against.
fn observed_steps(
    report: &IndependentSemanticsReport,
) -> BTreeMap<u64, (ProfileInstructionFamily, Option<StepRelation>)> {
    let family = |offset, mnemonic: &str, operands: &str| {
        if report.relocated_jumps.contains(&offset) {
            ProfileInstructionFamily::CallBoundary
        } else {
            ProfileInstructionFamily::of(mnemonic, operands)
        }
    };
    let mut steps = BTreeMap::new();
    for instruction in &report.checked {
        steps.insert(
            instruction.offset,
            (
                family(
                    instruction.offset,
                    &instruction.mnemonic,
                    &instruction.operands,
                ),
                report.relations.get(&instruction.offset).copied(),
            ),
        );
    }
    let failed = report
        .unchecked
        .iter()
        .map(|i| (i.offset, &i.mnemonic, &i.operands))
        .chain(
            report
                .mismatches
                .iter()
                .map(|i| (i.offset, &i.mnemonic, &i.operands)),
        );
    for (offset, mnemonic, operands) in failed {
        steps.insert(offset, (family(offset, mnemonic, operands), None));
    }
    steps
}

/// Instruction families that occur in the function, checked or not.
pub fn observed_profile_families(
    report: &IndependentSemanticsReport,
) -> BTreeSet<ProfileInstructionFamily> {
    observed_steps(report)
        .values()
        .map(|(family, _)| *family)
        .collect()
}

/// Widest successor bound and weakest evidence over the steps in `families`.
/// No step, or a step without an agreed relation, promises nothing.
fn derive_descriptor(
    steps: &BTreeMap<u64, (ProfileInstructionFamily, Option<StepRelation>)>,
    families: &BTreeSet<ProfileInstructionFamily>,
    target_profile: &'static str,
) -> ProfileDescriptor {
    let promise = steps
        .values()
        .filter(|(family, _)| families.contains(family))
        .map(|(_, relation)| {
            relation.map_or(
                (
                    ProfileNondetWidth::Unbounded,
                    ProfileEvidenceLevel::Unverified,
                ),
                |relation| (relation.nondet_width(), relation.premise_evidence()),
            )
        })
        .reduce(|(width, evidence), (next_width, next_evidence)| {
            (
                if width.le(next_width) {
                    next_width
                } else {
                    width
                },
                evidence.min(next_evidence),
            )
        });
    let (nondet_width, premise_evidence) = promise.unwrap_or((
        ProfileNondetWidth::Unbounded,
        ProfileEvidenceLevel::Unverified,
    ));
    ProfileDescriptor {
        profile: ExactSemanticsProfile {
            target_profile,
            observation_granularity: OBSERVATION,
        },
        nondet_width,
        premise_evidence,
    }
}

/// Judge inclusion and narrow closure of the `narrow` families against the
/// `wide` ones from what the double-check established for this function.
/// Nothing is established for a narrow scope with no instruction.
pub fn judge_observed_profile_extension(
    report: &IndependentSemanticsReport,
    narrow: &BTreeSet<ProfileInstructionFamily>,
    wide: &BTreeSet<ProfileInstructionFamily>,
) -> ObservedProfileJudgment {
    let steps = observed_steps(report);
    let narrow_relations = steps
        .values()
        .filter(|(family, _)| narrow.contains(family))
        .map(|(_, relation)| *relation)
        .collect::<Vec<_>>();
    let step_preserving =
        !narrow_relations.is_empty() && narrow_relations.iter().all(Option::is_some);
    let narrow_closed = step_preserving
        && narrow_relations
            .iter()
            .all(|relation| *relation == Some(StepRelation::Exact));
    ObservedProfileJudgment {
        conformance: evaluate_profile_conformance(
            derive_descriptor(&steps, narrow, "x86_64_observed_narrow_v1"),
            derive_descriptor(&steps, wide, "x86_64_observed_wide_v1"),
            narrow.is_subset(wide),
            step_preserving,
            narrow_closed,
        ),
        narrow_instructions: narrow_relations.len(),
        program_in_narrow_scope: !steps.is_empty() && narrow_relations.len() == steps.len(),
    }
}
