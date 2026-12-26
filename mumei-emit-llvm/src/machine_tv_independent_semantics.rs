//! Opt-in independent-semantics double-check for Machine-TV.
//!
//! Each covered instruction of a real function is lifted in a minimal window
//! (an optional straight-line flag-producer prefix, the instruction, and
//! synthetic `retq` terminators) from symbolic entry registers. The state the lifter
//! produced is then compared, with Z3, against the reference semantics in
//! this module. The reference is written from the x86-64 definitions and
//! never calls lifter helpers; it reads lifter state only to compare it.
//! Instructions outside the covered families are reported as unchecked so a
//! required (fail-closed) caller can reject them instead of passing silently.
//!
//! Stage 3 adds frame (`push`/`pop`/`rsp` arithmetic/`N(%rsp)` slots),
//! call-boundary and return-boundary checks, which need the real stack
//! layout: see the `boundary` submodule. The boundary checker also admits
//! only the pre-registered F0 exact-cover qword stores of a memory-class
//! result object; every other store through a non-`%rsp` base stays rejected
//! as `store_lift_prohibited`.

use super::{
    disassemble, is_tail_call, lift_inner, CallTarget, FlagState, FunctionOutcome, Instruction,
    LiftObserver, MachineState, ARGUMENT_REGISTERS, ESCALATED_RESOURCE_LIMIT, ESCALATED_TIMEOUT_MS,
};
use mumei_core::semantic_contract::{
    encode_pure_i64_module, CallSite, CallValueShape, PureI64Body, RefinedAdmission,
};
use std::collections::{BTreeMap, BTreeSet};
use z3::{
    ast::{Array, Ast, Bool, Dynamic, BV},
    Config, Context, SatResult, Solver,
};
use z3_sys::DeclKind;

/// Synthetic source-level contract of the C entry wrapper used only by the
/// independent checker. It is separately constructed here rather than read
/// from the production wrapper check: the wrapper has one call to the user
/// `main` and returns that scalar result through the wrapper's own ABI path.
pub fn independent_entry_wrapper_model<'ctx>(context: &'ctx Context) -> PureI64Body<'ctx> {
    let result = BV::fresh_const(context, "independent_entry_wrapper_user_main_result", 64);
    let mut model = PureI64Body::synthetic_scalar("main", result.clone());
    model.result_leaf_doubles = vec![false];
    model.call_sites.push(CallSite {
        callee: "main".to_owned(),
        args: Vec::new(),
        callback_arguments: Vec::new(),
        arg_leaf_doubles: Vec::new(),
        argument_shapes: Vec::new(),
        has_composite_arguments_or_result: false,
        result,
        result_is_double: false,
        result_store: None,
        result_shape: CallValueShape::Scalar { leaf_count: 1 },
        result_leaf_doubles: vec![false],
        guard: Bool::from_bool(context, true),
    });
    model
}

/// Downgrade reason recorded when the lifter disagrees with the reference.
pub const INDEPENDENT_SEMANTICS_MISMATCH: &str = "independent_semantics_mismatch";
/// Downgrade reason recorded in required mode when an instruction could not
/// be double-checked.
pub const INDEPENDENT_SEMANTICS_UNCHECKED: &str = "independent_semantics_unchecked";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IndependentSemanticsMode {
    /// No double-check runs; Machine-TV verdicts are exactly the default ones.
    #[default]
    Disabled,
    /// The double-check runs and rejects mismatches; unchecked instructions
    /// are reported but do not change the verdict.
    Advisory,
    /// Mismatches and unchecked instructions both reject (fail closed).
    Required,
}

impl IndependentSemanticsMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Advisory => "opt_in_advisory",
            Self::Required => "required_fail_closed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IndependentSemanticsFamily {
    IntegerAlu,
    Flags,
    WidthConversion,
    Shift,
    ReadOnlySib,
    SibAddress,
    Frame,
    CallBoundary,
    Return,
    ControlFlow,
    SretByteContent,
}

impl IndependentSemanticsFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IntegerAlu => "integer_alu",
            Self::Flags => "flags",
            Self::WidthConversion => "width_conversion",
            Self::Shift => "shift",
            Self::ReadOnlySib => "read_only_sib",
            Self::SibAddress => "sib_address",
            Self::Frame => "frame",
            Self::CallBoundary => "call_boundary",
            Self::Return => "return",
            Self::ControlFlow => "control_flow",
            Self::SretByteContent => "sret_byte_content",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndependentSemanticsCheckedInstruction {
    pub offset: u64,
    pub mnemonic: String,
    pub operands: String,
    pub family: IndependentSemanticsFamily,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndependentSemanticsUncheckedInstruction {
    pub offset: u64,
    pub mnemonic: String,
    pub operands: String,
    pub reason: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndependentSemanticsMismatch {
    pub offset: u64,
    pub mnemonic: String,
    pub operands: String,
    pub family: IndependentSemanticsFamily,
    /// Observables whose lifted value differs from the reference in the
    /// counterexample Z3 found (for example `register %rax` or `flags`).
    pub observables: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndependentSemanticsReport {
    pub checked: Vec<IndependentSemanticsCheckedInstruction>,
    pub unchecked: Vec<IndependentSemanticsUncheckedInstruction>,
    pub mismatches: Vec<IndependentSemanticsMismatch>,
    /// Transition relation each checked offset was compared against. An
    /// offset without an entry supports no profile claim.
    pub relations: BTreeMap<u64, StepRelation>,
    /// Offsets of jumps relocated to another function, which leave this one.
    pub relocated_jumps: BTreeSet<u64>,
    /// Offsets outside the register/immediate ALU slice whose whole modeled
    /// successor state was compared and agreed.
    pub extended_exact: BTreeMap<u64, ExactStepForm>,
}

/// Family of an exact step beyond the register/immediate ALU slice. Forms
/// that can fault (input-memory loads, division), have an unconstrained
/// successor (calls, released argument words) or are compared only partially
/// (returns, multiplication, shifts) have no variant on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExactStepForm {
    DataMove,
    FlagConsumer,
    Branch,
    Frame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactSemanticsProfile {
    pub target_profile: &'static str,
    pub observation_granularity: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProfileEvidenceLevel {
    Unverified,
    Assumed,
    Checked,
    Proven,
}

impl ProfileEvidenceLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::Assumed => "assumed",
            Self::Checked => "checked",
            Self::Proven => "proven",
        }
    }

    pub fn le(self, other: Self) -> bool {
        self <= other
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileNondetWidth {
    Deterministic,
    Bounded(usize),
    /// No finite bound is promised.
    Unbounded,
}

impl ProfileNondetWidth {
    /// Compare promised successor bounds: determinism allows at most one successor.
    pub fn le(self, other: Self) -> bool {
        match (self, other) {
            (_, Self::Unbounded) => true,
            (Self::Unbounded, _) => false,
            (Self::Deterministic, Self::Deterministic) => true,
            (Self::Deterministic, Self::Bounded(b)) => 1 <= b,
            (Self::Bounded(a), Self::Deterministic) => a <= 1,
            (Self::Bounded(a), Self::Bounded(b)) => a <= b,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileDescriptor {
    pub profile: ExactSemanticsProfile,
    pub nondet_width: ProfileNondetWidth,
    pub premise_evidence: ProfileEvidenceLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileMonotonicitySideConditions {
    pub scope_subset: bool,
    pub step_preserving: bool,
    pub observation_agrees: bool,
    pub nondet_width_monotonic: bool,
    pub premise_evidence_not_inflated: bool,
    pub narrow_closed: bool,
}

impl ProfileMonotonicitySideConditions {
    pub fn inclusion_holds(&self) -> bool {
        self.scope_subset
            && self.step_preserving
            && self.observation_agrees
            && self.nondet_width_monotonic
            && self.premise_evidence_not_inflated
    }

    pub fn subset_sufficiency_holds(&self) -> bool {
        self.narrow_closed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileTransferClaim {
    NotEstablished,
    /// Preserves old runs only; does not establish equivalence.
    InclusionOnly,
    /// Rules out extra runs on old instructions, but need not preserve old runs.
    ClosureOnly,
    /// Equivalence only for programs entirely within the narrow scope.
    SubsetSufficientEquivalenceOnNarrow,
}

impl ProfileTransferClaim {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotEstablished => "not_established",
            Self::InclusionOnly => "inclusion_only",
            Self::ClosureOnly => "closure_only",
            Self::SubsetSufficientEquivalenceOnNarrow => "subset_sufficient_equivalence_on_narrow",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileConformanceResult {
    pub narrow: ProfileDescriptor,
    pub wide: ProfileDescriptor,
    pub side_conditions: ProfileMonotonicitySideConditions,
    pub claim: ProfileTransferClaim,
    pub missing_side_conditions: Vec<&'static str>,
}

/// Classify transfer under the supplied scope, step preservation, and closure
/// facts. An exact-step observation alone does not establish these facts.
pub fn evaluate_profile_conformance(
    narrow: ProfileDescriptor,
    wide: ProfileDescriptor,
    scope_subset: bool,
    step_preserving: bool,
    narrow_closed: bool,
) -> ProfileConformanceResult {
    let side_conditions = ProfileMonotonicitySideConditions {
        scope_subset,
        step_preserving,
        observation_agrees: narrow.profile.observation_granularity
            == wide.profile.observation_granularity,
        nondet_width_monotonic: narrow.nondet_width.le(wide.nondet_width),
        premise_evidence_not_inflated: wide.premise_evidence.le(narrow.premise_evidence),
        narrow_closed,
    };
    let missing_side_conditions = [
        ("scope_subset", side_conditions.scope_subset),
        ("step_preserving", side_conditions.step_preserving),
        ("observation_agrees", side_conditions.observation_agrees),
        (
            "nondet_width_monotonic",
            side_conditions.nondet_width_monotonic,
        ),
        (
            "premise_evidence_not_inflated",
            side_conditions.premise_evidence_not_inflated,
        ),
        ("narrow_closed", side_conditions.narrow_closed),
    ]
    .into_iter()
    .filter_map(|(name, holds)| (!holds).then_some(name))
    .collect();
    let claim = match (
        side_conditions.inclusion_holds(),
        side_conditions.subset_sufficiency_holds(),
    ) {
        (true, true) => ProfileTransferClaim::SubsetSufficientEquivalenceOnNarrow,
        (true, false) => ProfileTransferClaim::InclusionOnly,
        (false, true) => ProfileTransferClaim::ClosureOnly,
        (false, false) => ProfileTransferClaim::NotEstablished,
    };
    ProfileConformanceResult {
        narrow,
        wide,
        side_conditions,
        claim,
        missing_side_conditions,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExactStepClassification {
    Exact,
    Unsupported,
}

impl ExactStepClassification {
    fn from_checked(instruction: &IndependentSemanticsCheckedInstruction) -> Self {
        use IndependentSemanticsFamily::{Flags, IntegerAlu};

        let Some(base) = instruction.mnemonic.strip_suffix(['b', 'l', 'q']) else {
            return Self::Unsupported;
        };
        // The first slice is register/immediate arithmetic and local flag
        // writes. The broader families also contain division and flag readers
        // such as branches, which need separate models.
        let binary = match (instruction.family, base) {
            (IntegerAlu, "add" | "sub" | "and" | "or" | "xor") | (Flags, "cmp" | "test") => true,
            (IntegerAlu, "inc" | "dec" | "neg" | "not") => false,
            _ => return Self::Unsupported,
        };
        let is_register =
            |operand: &str| matches!(parse_operand(operand), Ok(Operand::Register { .. }));
        let supported = match (binary, split(&instruction.operands).as_slice()) {
            (true, [source, destination]) => {
                matches!(
                    parse_operand(source),
                    Ok(Operand::Register { .. } | Operand::Immediate(_))
                ) && is_register(destination)
            }
            (false, [destination]) => is_register(destination),
            _ => false,
        };
        if supported {
            Self::Exact
        } else {
            Self::Unsupported
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactStepEvidence {
    pub status: &'static str,
    pub steps: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactStepObservationView {
    pub profile: ExactSemanticsProfile,
    pub replay: ExactStepEvidence,
    pub reachability: ExactStepEvidence,
    pub hardware_observation: &'static str,
    pub exact_steps: usize,
    pub unsupported_steps: usize,
    pub is_exact: bool,
}

impl IndependentSemanticsReport {
    /// Every step offset of the report with its fail-closed classification.
    fn exact_step_classifications(&self) -> BTreeMap<u64, ExactStepClassification> {
        let mut steps = BTreeMap::new();
        for instruction in &self.checked {
            let classification = ExactStepClassification::from_checked(instruction);
            steps
                .entry(instruction.offset)
                .and_modify(|previous| {
                    if classification == ExactStepClassification::Unsupported {
                        *previous = classification;
                    }
                })
                .or_insert(classification);
        }
        for offset in self.extended_exact.keys() {
            if self.relations.get(offset) == Some(&StepRelation::Exact) {
                steps
                    .entry(*offset)
                    .and_modify(|step| *step = ExactStepClassification::Exact);
            }
        }
        for offset in self
            .unchecked
            .iter()
            .map(|instruction| instruction.offset)
            .chain(self.mismatches.iter().map(|instruction| instruction.offset))
        {
            steps.insert(offset, ExactStepClassification::Unsupported);
        }
        steps
    }

    fn exact_step_offsets(&self) -> BTreeSet<u64> {
        self.exact_step_classifications()
            .into_iter()
            .filter(|(_, step)| *step == ExactStepClassification::Exact)
            .map(|(offset, _)| offset)
            .collect()
    }

    /// Project local symbolic agreement, not replay or reachability evidence.
    pub fn exact_step_observation(&self) -> ExactStepObservationView {
        let steps = self.exact_step_classifications();
        let exact_steps = steps
            .values()
            .filter(|&&step| step == ExactStepClassification::Exact)
            .count();
        let unsupported_steps = steps.len() - exact_steps;
        let not_performed = ExactStepEvidence {
            status: "not_performed",
            steps: 0,
        };
        ExactStepObservationView {
            profile: ExactSemanticsProfile {
                target_profile: "x86_64_finite_simple_v2",
                observation_granularity:
                    "symbolic_registers_modeled_flags_frame_slots_and_step_location",
            },
            // Window equality does not run a replay or prove reachability
            // from function entry, and neither would observe a physical CPU.
            replay: not_performed,
            reachability: not_performed,
            hardware_observation: "not_observed",
            exact_steps,
            unsupported_steps,
            is_exact: exact_steps > 0 && unsupported_steps == 0,
        }
    }

    pub fn status(&self) -> &'static str {
        if !self.mismatches.is_empty() {
            "mismatch_rejected"
        } else if self.checked.is_empty() {
            "not_performed"
        } else if self.unchecked.is_empty() {
            "checked_all"
        } else {
            "checked_partial"
        }
    }

    /// The fail-closed reason this report imposes under `mode`, if any.
    pub fn rejection(&self, mode: IndependentSemanticsMode) -> Option<&'static str> {
        match mode {
            IndependentSemanticsMode::Disabled => None,
            _ if !self.mismatches.is_empty() => Some(INDEPENDENT_SEMANTICS_MISMATCH),
            IndependentSemanticsMode::Required
                if !self.unchecked.is_empty() || self.checked.is_empty() =>
            {
                Some(INDEPENDENT_SEMANTICS_UNCHECKED)
            }
            _ => None,
        }
    }
}

/// Run the double-check for one function when `mode` is enabled and fold its
/// result into the Machine-TV `outcome`. Only an `Equivalent` outcome can be
/// downgraded (to `OutsideProfile`); every other outcome is returned as is,
/// and `Disabled` returns the outcome untouched without running anything.
/// `model` is `None` only when no source-level ABI shape is available at all.
/// `boundary` enables the frame/call/division/return-boundary checks; without
/// it those instructions are unchecked.
pub fn apply_independent_semantics(
    mode: IndependentSemanticsMode,
    outcome: FunctionOutcome,
    bytes: &[u8],
    address: u64,
    model: Option<&PureI64Body<'_>>,
    boundary: Option<&IndependentBoundaryInput<'_>>,
) -> (FunctionOutcome, Option<IndependentSemanticsReport>) {
    if mode == IndependentSemanticsMode::Disabled {
        return (outcome, None);
    }
    let report = double_check_independent_semantics(bytes, address, model, boundary);
    let outcome = match (outcome, report.rejection(mode)) {
        (FunctionOutcome::Equivalent, Some(reason)) => FunctionOutcome::OutsideProfile(reason),
        (outcome, _) => outcome,
    };
    (outcome, Some(report))
}

/// Double-check every instruction of the function at `bytes` against the
/// independent reference semantics. `model` only selects the ABI layout
/// (array-parameter registers and the scalar return convention).
pub fn double_check_independent_semantics(
    bytes: &[u8],
    address: u64,
    model: Option<&PureI64Body<'_>>,
    boundary: Option<&IndependentBoundaryInput<'_>>,
) -> IndependentSemanticsReport {
    let layout = model.map_or(
        Layout {
            array: ArrayLayout::None,
            return_shape: ReturnShape::Unsupported,
        },
        Layout::of,
    );
    match disassemble(bytes, address) {
        Ok(instructions) => double_check_decoded(
            &instructions,
            bytes.len() as u64,
            layout,
            boundary,
            Tampers::default(),
        ),
        Err(_) => IndependentSemanticsReport {
            unchecked: vec![IndependentSemanticsUncheckedInstruction {
                offset: 0,
                mnemonic: String::new(),
                operands: String::new(),
                reason: "decode_failed",
            }],
            ..IndependentSemanticsReport::default()
        },
    }
}

/// Source model and relocation targets of the function under check. The
/// boundary checks lift the whole function once in their own Z3 context, so
/// `model` re-encodes the source model there (the production context keeps
/// its resource budget untouched).
pub struct IndependentBoundaryInput<'a> {
    pub call_targets: &'a BTreeMap<u64, CallTarget>,
    pub model: &'a dyn for<'c> Fn(&'c Context) -> Option<PureI64Body<'c>>,
}

/// Pins a closure to the higher-ranked signature `IndependentBoundaryInput`
/// expects, so its return value may borrow the context it is given.
pub fn independent_boundary_model<F>(model: F) -> F
where
    F: for<'c> Fn(&'c Context) -> Option<PureI64Body<'c>>,
{
    model
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayLayout {
    None,
    /// One read-only array parameter after `preceding` INTEGER leaves:
    /// length in `ARGUMENT_REGISTERS[preceding]`, data pointer in the next
    /// argument register, matching the reference window model.
    Indexed {
        preceding: usize,
    },
    /// Any other array layout; loads through this register are unchecked.
    Other(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReturnShape {
    ScalarI64,
    ScalarF64,
    ScalarI128,
    /// Register-resident aggregate; bit `i` of `double_mask` marks an f64 leaf.
    RegisterAggregate {
        leaf_count: usize,
        double_mask: u16,
    },
    /// Memory-class aggregate returned through the hidden `sret` pointer.
    Sret {
        leaf_count: usize,
        qword_only: bool,
    },
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    array: ArrayLayout,
    return_shape: ReturnShape,
}

impl ArrayLayout {
    /// `(length register, pointer register)` of an indexed array parameter.
    fn registers(self) -> Option<(usize, usize)> {
        match self {
            ArrayLayout::Indexed { preceding } => Some((
                ARGUMENT_REGISTERS[preceding],
                ARGUMENT_REGISTERS[preceding + 1],
            )),
            _ => None,
        }
    }
}

/// Aggregate result ABI budgets used by the object profile: three INTEGER
/// result registers, two SSE result registers, and a bounded memory-class
/// result. These are ABI data restated in the reference, not lifter control
/// flow.
const INDEPENDENT_INTEGER_RESULT_REGISTER_COUNT: usize = 3;
const INDEPENDENT_FLOAT_RESULT_REGISTER_COUNT: usize = 2;
const INDEPENDENT_SRET_MIN_LEAF_COUNT: usize = 4;
const INDEPENDENT_SRET_MAX_LEAF_COUNT: usize = 16;

fn independent_sret_result_leaf_count(model: &PureI64Body<'_>) -> Option<usize> {
    let leaf_count = model.result_shape?;
    let integer_leaf_count = model
        .result_leaf_doubles
        .iter()
        .filter(|is_double| !**is_double)
        .count();
    ((INDEPENDENT_SRET_MIN_LEAF_COUNT..=INDEPENDENT_SRET_MAX_LEAF_COUNT).contains(&leaf_count)
        && model.result_leaf_doubles.len() == leaf_count
        && integer_leaf_count > INDEPENDENT_INTEGER_RESULT_REGISTER_COUNT
        && model.value.get_size() == (64 * leaf_count) as u32)
        .then_some(leaf_count)
}

/// SSE argument-register budget in the SysV object profile. The INTEGER
/// budget is `ARGUMENT_REGISTERS.len()` after the optional hidden `sret`
/// shift.
const INDEPENDENT_FLOAT_ARGUMENT_REGISTER_COUNT: usize = 8;

/// `(model input leaf, is_double)` for each leaf passed above the return
/// address, independently recomputed from the source signature in
/// declaration order. Array parameters consume their two INTEGER register
/// slots without consuming a model input leaf, matching the object profile.
fn independent_stack_argument_leaves(
    model: &PureI64Body<'_>,
) -> Result<Vec<(usize, bool)>, &'static str> {
    let mut integer_next = usize::from(independent_sret_result_leaf_count(model).is_some());
    let mut float_next = 0usize;
    let mut input_index = 0usize;
    let mut spilled = Vec::new();
    for (param_index, leaves) in model.param_leaf_doubles.iter().enumerate() {
        if model
            .array_params
            .get(param_index)
            .is_some_and(Option::is_some)
        {
            if integer_next + 1 >= ARGUMENT_REGISTERS.len() {
                return Err("unsupported_signature");
            }
            integer_next += 2;
            continue;
        }
        for is_double in leaves {
            if *is_double {
                if float_next >= INDEPENDENT_FLOAT_ARGUMENT_REGISTER_COUNT {
                    spilled.push((input_index, true));
                }
                float_next += 1;
            } else {
                if integer_next >= ARGUMENT_REGISTERS.len() {
                    spilled.push((input_index, false));
                }
                integer_next += 1;
            }
            input_index += 1;
        }
    }
    if input_index != model.inputs.len() {
        return Err("unsupported_signature");
    }
    Ok(spilled)
}

impl Layout {
    fn of(model: &PureI64Body<'_>) -> Self {
        let sret = independent_sret_result_leaf_count(model).is_some();
        let arrays = model
            .array_params
            .iter()
            .enumerate()
            .filter(|(_, array)| array.is_some())
            .map(|(position, _)| position)
            .collect::<Vec<_>>();
        let array = match arrays.as_slice() {
            [] => ArrayLayout::None,
            [position] => {
                let preceding = model
                    .param_leaf_doubles
                    .iter()
                    .take(*position)
                    .flatten()
                    .filter(|is_double| !**is_double)
                    .count()
                    + usize::from(sret);
                match ARGUMENT_REGISTERS.get(preceding + 1) {
                    Some(_) if !sret => ArrayLayout::Indexed { preceding },
                    Some(register) => ArrayLayout::Other(*register),
                    None => ArrayLayout::Other(usize::MAX),
                }
            }
            _ => ArrayLayout::Other(usize::MAX),
        };
        let return_shape = if let Some(leaf_count) = independent_sret_result_leaf_count(model) {
            ReturnShape::Sret {
                leaf_count,
                qword_only: model
                    .result_leaf_doubles
                    .iter()
                    .all(|is_double| !*is_double),
            }
        } else if let Some(leaf_count) = model.result_shape {
            let register_classes_supported = model.result_leaf_doubles.len() == leaf_count
                && model
                    .result_leaf_doubles
                    .iter()
                    .filter(|is_double| !**is_double)
                    .count()
                    <= INDEPENDENT_INTEGER_RESULT_REGISTER_COUNT
                && model
                    .result_leaf_doubles
                    .iter()
                    .filter(|is_double| **is_double)
                    .count()
                    <= INDEPENDENT_FLOAT_RESULT_REGISTER_COUNT;
            let double_mask = model
                .result_leaf_doubles
                .iter()
                .take(16)
                .enumerate()
                .fold(0u16, |mask, (index, is_double)| {
                    mask | u16::from(*is_double) << index
                });
            if (1..=16).contains(&leaf_count)
                && register_classes_supported
                && model.value.get_size() == (64 * leaf_count) as u32
            {
                ReturnShape::RegisterAggregate {
                    leaf_count,
                    double_mask,
                }
            } else {
                ReturnShape::Unsupported
            }
        } else if model.value.get_size() == 64 {
            if model.result_leaf_doubles.first().copied().unwrap_or(false) {
                ReturnShape::ScalarF64
            } else {
                ReturnShape::ScalarI64
            }
        } else if model.value.get_size() == 128
            && model.has_wide_scalar_features
            && model.result_leaf_doubles.len() == 2
            && model
                .result_leaf_doubles
                .iter()
                .all(|is_double| !*is_double)
        {
            ReturnShape::ScalarI128
        } else {
            ReturnShape::Unsupported
        };
        Self {
            array,
            return_shape,
        }
    }
}

type Tamper<'a> = &'a dyn for<'ctx> Fn(&Instruction, &mut MachineState<'ctx>);

/// Test-only corruption of lifter states: `window` edits the states a window
/// lift produced after the instruction; `boundary` edits the after-state of
/// a boundary pair given the before-state.
#[derive(Clone, Copy, Default)]
struct Tampers<'a> {
    window: Option<Tamper<'a>>,
    boundary: Option<boundary::BoundaryTamper<'a>>,
    boundary_before: Option<Tamper<'a>>,
}

fn double_check_decoded(
    instructions: &[Instruction],
    function_size: u64,
    layout: Layout,
    boundary_input: Option<&IndependentBoundaryInput<'_>>,
    tampers: Tampers<'_>,
) -> IndependentSemanticsReport {
    let targets = jump_targets(instructions, function_size);
    let boundary_forms = instructions
        .iter()
        .enumerate()
        .filter_map(|(index, instruction)| match classify(instruction, layout) {
            Ok(form) if form.op.is_boundary() || matches!(form.op, Op::Ret) => {
                Some((index, form.op))
            }
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let mut boundary_verdicts = if boundary_forms.is_empty() {
        BTreeMap::new()
    } else {
        boundary::check_boundaries(
            instructions,
            function_size,
            layout,
            &boundary_forms,
            boundary_input,
            tampers.boundary,
            tampers.boundary_before,
        )
    };
    let tamper = tampers.window;
    let mut report = IndependentSemanticsReport::default();
    if let Some(input) = boundary_input {
        report.relocated_jumps = instructions
            .iter()
            .filter(|instruction| is_relocated_jump(instruction, input.call_targets))
            .map(|instruction| instruction.offset)
            .collect();
    }
    let f0_memory_class_lane = matches!(
        layout.return_shape,
        ReturnShape::Sret {
            qword_only: true,
            ..
        }
    );
    let f0_has_return_boundary = boundary_forms.values().any(|op| matches!(op, Op::Ret));
    for (index, instruction) in instructions.iter().enumerate() {
        let unchecked = |reason| IndependentSemanticsUncheckedInstruction {
            offset: instruction.offset,
            mnemonic: instruction.mnemonic.clone(),
            operands: instruction.operands.clone(),
            reason,
        };
        // F0 has no local exit other than `retq`: a missing return cannot
        // establish exact coverage, and a relocation-marked tail jump is a
        // call rather than an intra-function jump.
        let f0_missing_return = f0_memory_class_lane && !f0_has_return_boundary && index == 0;
        let f0_tail_call = f0_memory_class_lane
            && boundary_input.is_some_and(|input| is_tail_call(instruction, input.call_targets));
        if f0_missing_return || f0_tail_call {
            if f0_missing_return {
                report
                    .unchecked
                    .push(unchecked("sret_missing_return_outside_f0"));
            }
            if f0_tail_call {
                report.unchecked.push(unchecked("sret_call_outside_f0"));
            }
            continue;
        }
        let next = instructions
            .get(index + 1)
            .map_or(function_size, |next| next.offset);
        let form = match classify(instruction, layout) {
            Ok(form) => form,
            Err(reason) => {
                report.unchecked.push(unchecked(reason));
                continue;
            }
        };
        let boundary_verdict = boundary_verdicts.remove(&index);
        if form.op.is_boundary() {
            let verdict = boundary_verdict.unwrap_or(Verdict::Unchecked("boundary_not_checked"));
            report.record_step(instruction, &form, verdict);
            continue;
        }
        let producer = form
            .op
            .consumes_flags()
            .then(|| flag_producer(instructions, index, targets.as_ref(), layout))
            .flatten()
            .filter(|producer| {
                // Reconstructing the consumer input state is only meaningful on
                // the straight-line prefix. A control-flow instruction inside
                // that prefix can produce several reaching states, so the chain
                // is left outside the reference rather than approximated.
                instructions[*producer..index].iter().all(|prefix| {
                    !matches!(
                        classify(prefix, layout),
                        Ok(Form {
                            op: Op::Jcc { .. } | Op::Jmp { .. } | Op::Ret | Op::Call,
                            ..
                        })
                    )
                })
            });
        if form.op.consumes_flags() && producer.is_none() {
            report
                .unchecked
                .push(unchecked("flag_producer_outside_reference"));
            continue;
        }
        let prefix = producer.map(|producer| &instructions[producer..index]);
        let verdict = check_instruction(
            instruction,
            &form,
            prefix,
            next,
            function_size,
            layout,
            tamper,
        );
        // A return must also pass the return-boundary check (callee-saved
        // registers and the stack pointer restored on every lifted path).
        let verdict = match (verdict, form.op) {
            (Verdict::Agree, Op::Ret) => {
                boundary_verdict.unwrap_or(Verdict::Unchecked("boundary_not_checked"))
            }
            (Verdict::Unchecked(_), Op::Ret)
                if matches!(boundary_verdict, Some(Verdict::Disagree(_))) =>
            {
                boundary_verdict.unwrap()
            }
            (verdict, _) => verdict,
        };
        report.record_step(instruction, &form, verdict);
        // A relocated jump is checked as a local jump, which is not the
        // transition the object performs.
        if report.relocated_jumps.contains(&instruction.offset) {
            report.relations.remove(&instruction.offset);
            report.extended_exact.remove(&instruction.offset);
        }
    }
    report
}

impl IndependentSemanticsReport {
    fn record_step(&mut self, instruction: &Instruction, form: &Form, verdict: Verdict) {
        let partial = matches!(verdict, Verdict::Agree) && form.op.compares_partial_successor();
        if matches!(verdict, Verdict::Agree) {
            if let Some(kind) = form.op.extended_exact_form() {
                self.extended_exact.insert(instruction.offset, kind);
            }
        }
        self.record(instruction, form.family, verdict);
        if partial {
            self.relations
                .insert(instruction.offset, StepRelation::Partial);
        }
    }

    fn record(
        &mut self,
        instruction: &Instruction,
        family: IndependentSemanticsFamily,
        verdict: Verdict,
    ) {
        let offset = instruction.offset;
        let mnemonic = instruction.mnemonic.clone();
        let operands = instruction.operands.clone();
        match verdict {
            Verdict::Agree | Verdict::AgreeOpen => {
                self.relations.insert(
                    offset,
                    if matches!(verdict, Verdict::AgreeOpen) {
                        StepRelation::Open
                    } else {
                        StepRelation::Exact
                    },
                );
                self.checked.push(IndependentSemanticsCheckedInstruction {
                    offset,
                    mnemonic,
                    operands,
                    family,
                })
            }
            Verdict::Disagree(observables) => self.mismatches.push(IndependentSemanticsMismatch {
                offset,
                mnemonic,
                operands,
                family,
                observables,
            }),
            Verdict::Unchecked(reason) => {
                self.unchecked
                    .push(IndependentSemanticsUncheckedInstruction {
                        offset,
                        mnemonic,
                        operands,
                        reason,
                    })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Control-flow context: which earlier instruction defines the live flags.
// ---------------------------------------------------------------------------

/// Offsets that some jump in the function can reach; `None` when a jump
/// target cannot be decoded, which makes every flag context unknown.
fn jump_targets(instructions: &[Instruction], function_size: u64) -> Option<BTreeSet<u64>> {
    let mut targets = BTreeSet::new();
    for (index, instruction) in instructions.iter().enumerate() {
        if !instruction.mnemonic.starts_with('j') {
            continue;
        }
        let displacement = parse_signed(instruction.operands.split_whitespace().next()?)?;
        let next = instructions
            .get(index + 1)
            .map_or(function_size, |next| next.offset);
        let target = i128::from(next) + i128::from(displacement);
        if (0..=i128::from(function_size)).contains(&target) {
            targets.insert(target as u64);
        }
    }
    Some(targets)
}

enum FlagEffect {
    Writes,
    Preserves,
    Barrier,
}

fn flag_effect(instruction: &Instruction) -> FlagEffect {
    let mnemonic = instruction.mnemonic.as_str();
    if mnemonic.starts_with("jmp") {
        return FlagEffect::Barrier;
    }
    if mnemonic.starts_with('j')
        || mnemonic.starts_with("set")
        || mnemonic.starts_with("cmov")
        || mnemonic.starts_with("mov")
        || mnemonic.starts_with("lea")
        || mnemonic.starts_with("nop")
        || mnemonic.starts_with("not")
        || matches!(mnemonic, "cltd" | "cqto" | "cltq")
    {
        return FlagEffect::Preserves;
    }
    let base = mnemonic
        .strip_suffix(['b', 'w', 'l', 'q'])
        .unwrap_or(mnemonic);
    if matches!(
        base,
        "add"
            | "sub"
            | "adc"
            | "sbb"
            | "and"
            | "or"
            | "xor"
            | "cmp"
            | "test"
            | "inc"
            | "dec"
            | "neg"
            | "imul"
            | "mul"
            | "div"
            | "idiv"
            | "shl"
            | "shr"
            | "sar"
            | "sal"
            | "shld"
            | "shrd"
            | "rol"
            | "ror"
            | "bt"
            | "bsf"
            | "bsr"
            | "popcnt"
            | "lzcnt"
            | "tzcnt"
    ) {
        FlagEffect::Writes
    } else {
        FlagEffect::Barrier
    }
}

/// The earliest instruction in the straight-line flag chain live at `index`.
/// Carry-consuming writers and masked-zero shifts depend on the preceding
/// flags, so the scan continues through them to the nearest writer the
/// reference can evaluate without an incoming flag state. Jump targets and
/// flag barriers still close the chain.
fn flag_producer(
    instructions: &[Instruction],
    index: usize,
    targets: Option<&BTreeSet<u64>>,
    layout: Layout,
) -> Option<usize> {
    let targets = targets?;
    let mut cursor = index;
    loop {
        if targets.contains(&instructions[cursor].offset) || cursor == 0 {
            return None;
        }
        cursor -= 1;
        match flag_effect(&instructions[cursor]) {
            FlagEffect::Writes => {
                let form = classify(&instructions[cursor], layout).ok()?;
                if reference_flag_producer(&form.op) {
                    return Some(cursor);
                }
                if !flag_chain_dependent_writer(&form.op) {
                    return None;
                }
            }
            FlagEffect::Preserves => (),
            FlagEffect::Barrier => return None,
        }
    }
}

/// Whether this flag-writing form also depends on the preceding flags.
/// `adc`/`sbb` consume CF, while a shift whose architectural masked count is
/// zero leaves all flags unchanged. Given an earlier independent anchor, the
/// straight-line prefix reconstruction evaluates both exactly.
fn flag_chain_dependent_writer(op: &Op) -> bool {
    match op {
        Op::Binary {
            op: BinaryOp::Adc | BinaryOp::Sbb,
            ..
        } => true,
        Op::Shift {
            count: Count::Immediate(count),
            width,
            ..
        } => {
            let mask_bits = if *width == 64 { 6 } else { 5 };
            count & ((1u64 << mask_bits) - 1) == 0
        }
        Op::DoubleShift {
            count: Count::Immediate(count),
            ..
        } => count & 63 == 0,
        _ => false,
    }
}

/// Whether the reference can use this form as the independent anchor of a
/// flag chain without following flags from any earlier instruction. Forms
/// that write only CF/OF, write unknown flags, or consume an incoming carry
/// cannot be anchors, although carry-consuming forms may appear inside a
/// reconstructed chain after an independent anchor.
fn reference_flag_producer(op: &Op) -> bool {
    match op {
        Op::Binary { op, .. } => matches!(
            op,
            BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::And
                | BinaryOp::Or
                | BinaryOp::Xor
                | BinaryOp::Cmp
                | BinaryOp::Test
        ),
        Op::Unary { op, .. } => matches!(op, UnaryOp::Inc | UnaryOp::Dec | UnaryOp::Neg),
        Op::Shift {
            count: Count::Immediate(count),
            width,
            ..
        } => {
            let mask_bits = if *width == 64 { 6 } else { 5 };
            count & ((1u64 << mask_bits) - 1) != 0
        }
        Op::DoubleShift {
            count: Count::Immediate(count),
            ..
        } => count & 63 != 0,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Operand and form decoding (independent of the lifter's parser).
// ---------------------------------------------------------------------------

const GPR64: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13",
    "r14", "r15",
];
const GPR32: [&str; 16] = [
    "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d",
    "r13d", "r14d", "r15d",
];
const GPR8: [&str; 16] = [
    "al", "cl", "dl", "bl", "spl", "bpl", "sil", "dil", "r8b", "r9b", "r10b", "r11b", "r12b",
    "r13b", "r14b", "r15b",
];
const RSP: usize = 4;
const RBP: usize = 5;
const RSI: usize = 6;
const RDI: usize = 7;

fn gpr(name: &str) -> Option<(usize, u32)> {
    let name = name.strip_prefix('%')?;
    [(GPR64, 64), (GPR32, 32), (GPR8, 8)]
        .into_iter()
        .find_map(|(names, width)| {
            names
                .iter()
                .position(|candidate| *candidate == name)
                .map(|index| (index, width))
        })
}

fn parse_signed(text: &str) -> Option<i64> {
    let (negative, magnitude) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let value = match magnitude
        .strip_prefix("0x")
        .or_else(|| magnitude.strip_prefix("0X"))
    {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => magnitude.parse::<u64>().ok()?,
    } as i64;
    Some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

#[derive(Clone, Copy, Debug)]
struct Memory {
    displacement: i64,
    base: usize,
    index: Option<usize>,
    scale: u64,
}

/// `leaq` address: any 64-bit base (including `%rsp`/`%rbp`, since nothing
/// is dereferenced), an optional index and scale 1/2/4/8.
#[derive(Clone, Copy, Debug)]
struct Address {
    displacement: i64,
    base: Option<usize>,
    index: Option<usize>,
    scale: u64,
}

fn parse_address(text: &str) -> Result<Address, &'static str> {
    let (displacement, rest) = text.split_once('(').ok_or("unsupported_operand")?;
    let inner = rest.strip_suffix(')').ok_or("unsupported_operand")?;
    let displacement = if displacement.is_empty() {
        0
    } else {
        parse_signed(displacement).ok_or("unsupported_operand")?
    };
    let register = |name: &str| match gpr(name) {
        Some((index, 64)) => Ok(index),
        _ => Err("unsupported_operand"),
    };
    let parts = inner.split(',').map(str::trim).collect::<Vec<_>>();
    let base = match parts[0] {
        "" if parts.len() > 1 => None,
        name => Some(register(name)?),
    };
    let (index, scale) = match parts.as_slice() {
        [_] => (None, 1),
        [_, index] => (Some(register(index)?), 1),
        [_, index, scale] => (
            Some(register(index)?),
            scale.parse::<u64>().map_err(|_| "unsupported_operand")?,
        ),
        _ => return Err("unsupported_operand"),
    };
    if !matches!(scale, 1 | 2 | 4 | 8) || index == Some(RSP) {
        return Err("unsupported_operand");
    }
    Ok(Address {
        displacement,
        base,
        index,
        scale,
    })
}

/// `N(%rsp)` without an index: the displacement. `Err` for an indexed
/// `%rsp` operand; `Ok(None)` when the operand is not `%rsp`-based.
fn parse_frame_slot(text: &str) -> Result<Option<i64>, &'static str> {
    let Some((displacement, rest)) = text.split_once('(') else {
        return Ok(None);
    };
    let Some(inner) = rest.strip_suffix(')') else {
        return Ok(None);
    };
    let base = inner.split(',').next().unwrap_or("").trim();
    if base != "%rsp" {
        return Ok(None);
    }
    if inner.trim() != "%rsp" {
        return Err("indexed_frame_outside_reference");
    }
    if displacement.is_empty() {
        Ok(Some(0))
    } else {
        parse_signed(displacement)
            .map(Some)
            .ok_or("unsupported_operand")
    }
}

/// A 64-bit store/push source: a register other than `%rsp`, or an
/// immediate the encoding sign-extends from 32 bits.
fn frame_value_source(text: &str) -> Result<Operand, &'static str> {
    match parse_operand(text)? {
        Operand::Register { index, width: 64 } => Ok(Operand::Register { index, width: 64 }),
        Operand::Immediate(value) if i32::try_from(value as i64).is_ok() => {
            Ok(Operand::Immediate(value))
        }
        Operand::Register { .. } => Err("operand_width_outside_reference"),
        Operand::Memory(_) => Err("stack_argument_outside_reference"),
        Operand::Immediate(_) => Err("unsupported_operand"),
    }
}

/// Stage 3 frame, call and address forms, classified before the Stage 2
/// families. `None` leaves the instruction to the Stage 2 classifier.
fn classify_stage3(instruction: &Instruction) -> Option<Result<Form, &'static str>> {
    use IndependentSemanticsFamily as Family;
    let mnemonic = instruction.mnemonic.as_str();
    let texts = split(&instruction.operands);
    let form = |family, op| Some(Ok(Form { family, op }));
    let register64 = |text: &str| match gpr(text) {
        Some((RSP, _)) => Err("stack_pointer_outside_reference"),
        Some((index, 64)) => Ok(index),
        Some(_) => Err("operand_width_outside_reference"),
        None => Err("unsupported_operand"),
    };
    match (mnemonic, texts.as_slice()) {
        ("callq", [target]) => {
            if target.starts_with('*') {
                return Some(Err("indirect_call_outside_reference"));
            }
            return form(Family::CallBoundary, Op::Call);
        }
        ("pushq", [source]) => {
            return Some(frame_value_source(source).map(|source| Form {
                family: Family::Frame,
                op: Op::Push { source },
            }));
        }
        ("popq", [destination]) => {
            return Some(register64(destination).map(|destination| Form {
                family: Family::Frame,
                op: Op::Pop { destination },
            }));
        }
        ("addq" | "subq", [source, "%rsp"]) => {
            let Some(amount) = source.strip_prefix('$').and_then(parse_signed) else {
                return Some(Err("stack_pointer_outside_reference"));
            };
            let subtract = mnemonic == "subq";
            if amount.checked_neg().is_none() {
                return Some(Err("unsupported_operand"));
            }
            return form(Family::Frame, Op::StackAdjust { amount, subtract });
        }
        ("leaq", [source, destination]) => {
            let parsed = parse_address(source).and_then(|address| {
                Ok(Form {
                    family: Family::SibAddress,
                    op: Op::Address {
                        address,
                        destination: register64(destination)?,
                    },
                })
            });
            return Some(parsed);
        }
        ("leal" | "leaw", _) => return Some(Err("operand_width_outside_reference")),
        _ => (),
    }
    let memory_position = texts.iter().position(|text| text.contains('('))?;
    let destination_is_memory = memory_position + 1 == texts.len() && texts.len() > 1;
    let slot = match parse_frame_slot(texts[memory_position]) {
        Ok(Some(slot)) => slot,
        Ok(None) => {
            // Narrow or extending loads read a different byte count than
            // the 64-bit memory reference models.
            let narrow_load = matches!(
                mnemonic,
                "movb"
                    | "movw"
                    | "movl"
                    | "movzbl"
                    | "movzbq"
                    | "movzwl"
                    | "movzwq"
                    | "movsbl"
                    | "movsbq"
                    | "movswl"
                    | "movswq"
                    | "movslq"
            );
            return (narrow_load && !destination_is_memory)
                .then_some(Err("mixed_width_load_outside_reference"));
        }
        Err(reason) => return Some(Err(reason)),
    };
    if !mnemonic.starts_with("mov") {
        return Some(Err("frame_memory_operand_outside_reference"));
    }
    if mnemonic != "movq" {
        return Some(Err(if destination_is_memory {
            "frame_store_width_outside_reference"
        } else {
            "frame_load_width_outside_reference"
        }));
    }
    let [source, destination] = texts.as_slice() else {
        return Some(Err("unsupported_operand"));
    };
    if destination_is_memory {
        Some(frame_value_source(source).map(|source| Form {
            family: Family::Frame,
            op: Op::FrameStore {
                displacement: slot,
                source,
            },
        }))
    } else {
        Some(register64(destination).map(|destination| Form {
            family: Family::Frame,
            op: Op::FrameLoad {
                displacement: slot,
                destination,
            },
        }))
    }
}

#[derive(Clone, Copy, Debug)]
enum Operand {
    Register { index: usize, width: u32 },
    Immediate(u64),
    Memory(Memory),
}

fn parse_operand(text: &str) -> Result<Operand, &'static str> {
    if let Some(immediate) = text.strip_prefix('$') {
        return parse_signed(immediate)
            .map(|value| Operand::Immediate(value as u64))
            .ok_or("unsupported_operand");
    }
    if text.starts_with('%') {
        let (index, width) = gpr(text).ok_or("unsupported_register")?;
        if index == RSP {
            return Err("stack_pointer_outside_reference");
        }
        return Ok(Operand::Register { index, width });
    }
    let (displacement, rest) = text.split_once('(').ok_or("unsupported_operand")?;
    let inner = rest.strip_suffix(')').ok_or("unsupported_operand")?;
    let displacement = if displacement.is_empty() {
        0
    } else {
        parse_signed(displacement).ok_or("unsupported_operand")?
    };
    let parts = inner.split(',').map(str::trim).collect::<Vec<_>>();
    let register = |name: &str| match gpr(name) {
        Some((RSP | RBP, 64)) => Err("frame_memory_outside_reference"),
        Some((index, 64)) => Ok(index),
        _ => Err("unsupported_operand"),
    };
    let base = register(parts[0])?;
    let (index, scale) = match parts.as_slice() {
        [_] => (None, 1),
        [_, index] => (Some(register(index)?), 1),
        [_, index, scale] => (
            Some(register(index)?),
            scale.parse::<u64>().map_err(|_| "unsupported_operand")?,
        ),
        _ => return Err("unsupported_operand"),
    };
    if !matches!(scale, 1 | 2 | 4 | 8) {
        return Err("unsupported_operand");
    }
    Ok(Operand::Memory(Memory {
        displacement,
        base,
        index,
        scale,
    }))
}

fn split(operands: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (position, character) in operands.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(operands[start..position].trim());
                start = position + 1;
            }
            _ => (),
        }
    }
    let last = operands[start..].trim();
    if !last.is_empty() {
        parts.push(last);
    }
    parts
}

fn width_suffix(mnemonic: &str) -> Option<(&str, u32)> {
    let (base, suffix) = mnemonic.split_at(mnemonic.len().checked_sub(1)?);
    let width = match suffix {
        "b" => 8,
        "l" => 32,
        "q" => 64,
        _ => return None,
    };
    Some((base, width))
}

fn canonical_condition(suffix: &str) -> Option<&'static str> {
    Some(match suffix {
        "e" | "z" => "e",
        "ne" | "nz" => "ne",
        "l" | "nge" => "l",
        "ge" | "nl" => "ge",
        "le" | "ng" => "le",
        "g" | "nle" => "g",
        "b" | "c" | "nae" => "b",
        "ae" | "nb" | "nc" => "ae",
        "be" | "na" => "be",
        "a" | "nbe" => "a",
        "s" => "s",
        "ns" => "ns",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinaryOp {
    Add,
    Sub,
    Adc,
    Sbb,
    And,
    Or,
    Xor,
    Cmp,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnaryOp {
    Inc,
    Dec,
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShiftOp {
    Shl,
    Shr,
    Sar,
}

#[derive(Clone, Copy, Debug)]
enum Count {
    Immediate(u64),
    Cl,
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Binary {
        op: BinaryOp,
        width: u32,
        source: Operand,
        destination: usize,
    },
    Unary {
        op: UnaryOp,
        width: u32,
        destination: usize,
    },
    Multiply {
        width: u32,
        left: usize,
        right: Operand,
        destination: usize,
    },
    WideMultiply {
        signed: bool,
        source: usize,
    },
    Move {
        width: u32,
        source: Operand,
        destination: usize,
    },
    Extend {
        signed: bool,
        from: u32,
        to: u32,
        source: usize,
        destination: usize,
    },
    AccumulatorSign {
        width: u32,
    },
    Shift {
        op: ShiftOp,
        width: u32,
        count: Count,
        destination: usize,
    },
    DoubleShift {
        left: bool,
        count: Count,
        source: usize,
        destination: usize,
    },
    Load {
        memory: Memory,
        destination: usize,
    },
    /// `leaq`: address arithmetic only, no memory access.
    Address {
        address: Address,
        destination: usize,
    },
    Push {
        source: Operand,
    },
    Pop {
        destination: usize,
    },
    /// `addq`/`subq $amount, %rsp`, with `amount` the sign-extended imm32.
    StackAdjust {
        amount: i64,
        subtract: bool,
    },
    FrameStore {
        displacement: i64,
        source: Operand,
    },
    FrameLoad {
        displacement: i64,
        destination: usize,
    },
    /// Candidate memory-class result store in the pre-registered F0 lane.
    /// Boundary checking still has to prove the base is the independent
    /// hidden pointer and exact-once path coverage; this classification is
    /// only the exact aligned qword shape gate.
    SretStore {
        memory: Memory,
        source: usize,
    },
    Call,
    SetCc {
        condition: &'static str,
        destination: usize,
    },
    Cmov {
        condition: &'static str,
        width: u32,
        source: usize,
        destination: usize,
    },
    Jcc {
        condition: &'static str,
        displacement: i64,
    },
    Jmp {
        displacement: i64,
    },
    Division {
        signed: bool,
        width: u32,
        source: Operand,
    },
    Ret,
}

impl Op {
    fn extended_exact_form(&self) -> Option<ExactStepForm> {
        let trapless = |operand| !matches!(operand, Operand::Memory(_));
        match *self {
            Self::Move { source, .. } if trapless(source) => Some(ExactStepForm::DataMove),
            Self::Extend { .. } | Self::AccumulatorSign { .. } | Self::Address { .. } => {
                Some(ExactStepForm::DataMove)
            }
            Self::Binary {
                op: BinaryOp::Adc | BinaryOp::Sbb,
                source,
                ..
            } if trapless(source) => Some(ExactStepForm::FlagConsumer),
            Self::SetCc { .. } | Self::Cmov { .. } => Some(ExactStepForm::FlagConsumer),
            Self::Jcc { .. } | Self::Jmp { .. } => Some(ExactStepForm::Branch),
            Self::Push { .. }
            | Self::Pop { .. }
            | Self::StackAdjust { .. }
            | Self::FrameStore { .. }
            | Self::FrameLoad { .. } => Some(ExactStepForm::Frame),
            _ => None,
        }
    }

    /// Return steps compare leaves and ABI preservation; the others leave
    /// flags (some or all of them) the reference does not model.
    fn compares_partial_successor(&self) -> bool {
        matches!(
            self,
            Self::Ret
                | Self::Multiply { .. }
                | Self::WideMultiply { .. }
                | Self::Division { .. }
                | Self::Shift { .. }
                | Self::DoubleShift { .. }
                | Self::Unary {
                    op: UnaryOp::Inc | UnaryOp::Dec,
                    ..
                }
        )
    }

    /// Forms checked against the real stack layout of the whole function.
    fn is_boundary(&self) -> bool {
        matches!(
            self,
            Op::Push { .. }
                | Op::Pop { .. }
                | Op::StackAdjust { .. }
                | Op::FrameStore { .. }
                | Op::FrameLoad { .. }
                | Op::SretStore { .. }
                | Op::Call
                | Op::Division { .. }
        )
    }

    fn consumes_flags(&self) -> bool {
        matches!(
            self,
            Op::SetCc { .. }
                | Op::Cmov { .. }
                | Op::Jcc { .. }
                | Op::Binary {
                    op: BinaryOp::Adc | BinaryOp::Sbb,
                    ..
                }
        )
    }
}

struct Form {
    family: IndependentSemanticsFamily,
    op: Op,
}

fn register_of(operand: Operand, widths: &[u32]) -> Result<(usize, u32), &'static str> {
    match operand {
        Operand::Register { index, width } if widths.contains(&width) => Ok((index, width)),
        Operand::Register { .. } => Err("operand_width_outside_reference"),
        Operand::Memory(_) => Err("memory_operand_outside_reference"),
        Operand::Immediate(_) => Err("unsupported_operand"),
    }
}

fn covered_mnemonic(mnemonic: &str) -> bool {
    if matches!(
        mnemonic,
        "retq"
            | "cltd"
            | "cqto"
            | "movabsq"
            | "movzbl"
            | "movzbq"
            | "movsbl"
            | "movsbq"
            | "jmp"
            | "jmpq"
            | "idivq"
            | "divq"
            | "divl"
    ) || mnemonic.starts_with("set")
        || mnemonic.starts_with("cmov")
        || (mnemonic.starts_with('j') && !mnemonic.starts_with("jmp"))
    {
        return true;
    }
    width_suffix(mnemonic).is_some_and(|(base, _)| {
        matches!(
            base,
            "add"
                | "sub"
                | "adc"
                | "sbb"
                | "and"
                | "or"
                | "xor"
                | "cmp"
                | "test"
                | "inc"
                | "dec"
                | "neg"
                | "not"
                | "imul"
                | "mul"
                | "shl"
                | "sal"
                | "shr"
                | "sar"
                | "shld"
                | "shrd"
                | "mov"
        )
    })
}

fn classify(instruction: &Instruction, layout: Layout) -> Result<Form, &'static str> {
    use IndependentSemanticsFamily as Family;
    if let Some(form) = classify_stage3(instruction) {
        return form;
    }
    let mnemonic = instruction.mnemonic.as_str();
    if !covered_mnemonic(mnemonic) {
        return Err("outside_covered_families");
    }
    let texts = split(&instruction.operands);
    let form = |family, op| Ok(Form { family, op });
    match mnemonic {
        "retq" if texts.is_empty() => {
            return if layout.return_shape != ReturnShape::Unsupported {
                form(Family::Return, Op::Ret)
            } else {
                Err("return_shape_outside_reference")
            };
        }
        "cltd" | "cqto" if texts.is_empty() => {
            let width = if mnemonic == "cltd" { 32 } else { 64 };
            return form(Family::WidthConversion, Op::AccumulatorSign { width });
        }
        _ => (),
    }
    if mnemonic.starts_with("jmp") {
        let [target] = texts.as_slice() else {
            return Err("unsupported_operand");
        };
        if target.starts_with('*') {
            return Err("indirect_jump_outside_reference");
        }
        let displacement = parse_signed(target).ok_or("unsupported_operand")?;
        return form(Family::ControlFlow, Op::Jmp { displacement });
    }
    if matches!(mnemonic, "idivq" | "divq" | "divl") {
        let [source] = texts.as_slice() else {
            return Err("unsupported_operand");
        };
        let width = if mnemonic == "divl" { 32 } else { 64 };
        let source = match parse_operand(source)? {
            Operand::Register {
                index,
                width: actual_width,
            } if actual_width == width => Operand::Register {
                index,
                width: actual_width,
            },
            Operand::Register { .. } => return Err("operand_width_outside_reference"),
            Operand::Memory(memory) if width == 64 => {
                if memory.displacement < 0 || memory.displacement % 8 != 0 {
                    return Err("memory_operand_outside_reference");
                }
                Operand::Memory(memory)
            }
            Operand::Memory(_) => return Err("operand_width_outside_reference"),
            Operand::Immediate(_) => return Err("unsupported_operand"),
        };
        return form(
            Family::IntegerAlu,
            Op::Division {
                signed: mnemonic == "idivq",
                width,
                source,
            },
        );
    }
    if let Some(suffix) = mnemonic.strip_prefix('j') {
        let condition = canonical_condition(suffix).ok_or("condition_outside_reference")?;
        let [target] = texts.as_slice() else {
            return Err("unsupported_operand");
        };
        let displacement = parse_signed(target).ok_or("unsupported_operand")?;
        return form(
            Family::Flags,
            Op::Jcc {
                condition,
                displacement,
            },
        );
    }
    let operands = texts
        .iter()
        .map(|text| parse_operand(text))
        .collect::<Result<Vec<_>, _>>();
    if let Some(suffix) = mnemonic.strip_prefix("set") {
        let condition = canonical_condition(suffix).ok_or("condition_outside_reference")?;
        let [destination] = operands?[..] else {
            return Err("unsupported_operand");
        };
        let (destination, _) = register_of(destination, &[8])?;
        return form(
            Family::Flags,
            Op::SetCc {
                condition,
                destination,
            },
        );
    }
    if let Some(rest) = mnemonic.strip_prefix("cmov") {
        let (suffix, width) = width_suffix(rest).ok_or("operand_width_outside_reference")?;
        let condition = canonical_condition(suffix).ok_or("condition_outside_reference")?;
        let [source, destination] = operands?[..] else {
            return Err("unsupported_operand");
        };
        if width == 8 {
            return Err("operand_width_outside_reference");
        }
        let (source, _) = register_of(source, &[width])?;
        let (destination, _) = register_of(destination, &[width])?;
        return form(
            Family::Flags,
            Op::Cmov {
                condition,
                width,
                source,
                destination,
            },
        );
    }
    let extend = match mnemonic {
        "movzbl" => Some((false, 8, 32)),
        "movzbq" => Some((false, 8, 64)),
        "movsbl" => Some((true, 8, 32)),
        "movsbq" => Some((true, 8, 64)),
        _ => None,
    };
    if let Some((signed, from, to)) = extend {
        let [source, destination] = operands?[..] else {
            return Err("unsupported_operand");
        };
        let (source, _) = register_of(source, &[from])?;
        let (destination, _) = register_of(destination, &[to])?;
        return form(
            Family::WidthConversion,
            Op::Extend {
                signed,
                from,
                to,
                source,
                destination,
            },
        );
    }
    let mnemonic = if mnemonic == "movabsq" {
        "movq"
    } else {
        mnemonic
    };
    let Some((base, width)) = width_suffix(mnemonic) else {
        return Err("outside_covered_families");
    };
    let operands = operands?;
    let binary = match base {
        "add" => Some(BinaryOp::Add),
        "sub" => Some(BinaryOp::Sub),
        "adc" => Some(BinaryOp::Adc),
        "sbb" => Some(BinaryOp::Sbb),
        "and" => Some(BinaryOp::And),
        "or" => Some(BinaryOp::Or),
        "xor" => Some(BinaryOp::Xor),
        "cmp" => Some(BinaryOp::Cmp),
        "test" => Some(BinaryOp::Test),
        _ => None,
    };
    if let Some(op) = binary {
        let [source, destination] = operands[..] else {
            return Err("unsupported_operand");
        };
        if let Operand::Register { width: actual, .. } = source {
            if actual != width {
                return Err("operand_width_outside_reference");
            }
        } else if let Operand::Memory(_) = source {
            return Err("memory_operand_outside_reference");
        }
        if matches!(destination, Operand::Memory(_))
            && !matches!(op, BinaryOp::Cmp | BinaryOp::Test)
        {
            return Err("store_lift_prohibited");
        }
        let (destination, _) = register_of(destination, &[width])?;
        let family = if matches!(op, BinaryOp::Cmp | BinaryOp::Test) {
            Family::Flags
        } else {
            Family::IntegerAlu
        };
        return form(
            family,
            Op::Binary {
                op,
                width,
                source,
                destination,
            },
        );
    }
    let unary = match base {
        "inc" => Some(UnaryOp::Inc),
        "dec" => Some(UnaryOp::Dec),
        "neg" => Some(UnaryOp::Neg),
        "not" => Some(UnaryOp::Not),
        _ => None,
    };
    if let Some(op) = unary {
        let [destination] = operands[..] else {
            return Err("unsupported_operand");
        };
        let (destination, _) = register_of(destination, &[width])?;
        return form(
            Family::IntegerAlu,
            Op::Unary {
                op,
                width,
                destination,
            },
        );
    }
    if base == "imul" || base == "mul" {
        if width == 8 {
            return Err("operand_width_outside_reference");
        }
        return match (base, &operands[..]) {
            ("imul", [source, destination]) => {
                let (right, _) = register_of(*source, &[width])?;
                let (destination, _) = register_of(*destination, &[width])?;
                form(
                    Family::IntegerAlu,
                    Op::Multiply {
                        width,
                        left: destination,
                        right: Operand::Register {
                            index: right,
                            width,
                        },
                        destination,
                    },
                )
            }
            ("imul", [Operand::Immediate(immediate), source, destination]) => {
                let (left, _) = register_of(*source, &[width])?;
                let (destination, _) = register_of(*destination, &[width])?;
                form(
                    Family::IntegerAlu,
                    Op::Multiply {
                        width,
                        left,
                        right: Operand::Immediate(*immediate),
                        destination,
                    },
                )
            }
            (_, [source]) if width == 64 => {
                let (source, _) = register_of(*source, &[64])?;
                form(
                    Family::IntegerAlu,
                    Op::WideMultiply {
                        signed: base == "imul",
                        source,
                    },
                )
            }
            _ => Err("unsupported_operand"),
        };
    }
    let shift = match base {
        "shl" | "sal" => Some(ShiftOp::Shl),
        "shr" => Some(ShiftOp::Shr),
        "sar" => Some(ShiftOp::Sar),
        _ => None,
    };
    let count_of = |operand: Operand| match operand {
        Operand::Immediate(value) => Ok(Count::Immediate(value)),
        Operand::Register { index: 1, width: 8 } => Ok(Count::Cl),
        _ => Err("unsupported_operand"),
    };
    if let Some(op) = shift {
        if width == 8 {
            return Err("operand_width_outside_reference");
        }
        let (count, destination) = match operands[..] {
            [destination] => (Count::Immediate(1), destination),
            [count, destination] => (count_of(count)?, destination),
            _ => return Err("unsupported_operand"),
        };
        let (destination, _) = register_of(destination, &[width])?;
        return form(
            Family::Shift,
            Op::Shift {
                op,
                width,
                count,
                destination,
            },
        );
    }
    if base == "shld" || base == "shrd" {
        if width != 64 {
            return Err("operand_width_outside_reference");
        }
        let [count, source, destination] = operands[..] else {
            return Err("unsupported_operand");
        };
        let count = count_of(count)?;
        let (source, _) = register_of(source, &[64])?;
        let (destination, _) = register_of(destination, &[64])?;
        return form(
            Family::Shift,
            Op::DoubleShift {
                left: base == "shld",
                count,
                source,
                destination,
            },
        );
    }
    if base == "mov" {
        let [source, destination] = operands[..] else {
            return Err("unsupported_operand");
        };
        return match (source, destination) {
            (Operand::Register { index, width: 64 }, Operand::Memory(memory))
                if width == 64
                    && matches!(
                        layout.return_shape,
                        ReturnShape::Sret {
                            qword_only: true,
                            ..
                        }
                    )
                    && memory.index.is_none()
                    && memory.scale == 1
                    && memory.displacement >= 0
                    && memory.displacement % 8 == 0
                    && matches!(
                        layout.return_shape,
                        ReturnShape::Sret { leaf_count, .. }
                            if memory.displacement / 8 < leaf_count as i64
                    ) =>
            {
                form(
                    Family::SretByteContent,
                    Op::SretStore {
                        memory,
                        source: index,
                    },
                )
            }
            (_, Operand::Memory(_)) => Err("store_lift_prohibited"),
            (Operand::Memory(memory), destination) => {
                if width != 64 {
                    return Err("mixed_width_load_outside_reference");
                }
                if memory.displacement < 0 {
                    return Err("negative_displacement_outside_reference");
                }
                if memory.displacement % 8 != 0 {
                    return Err("misaligned_displacement_outside_reference");
                }
                if layout.array == ArrayLayout::Other(memory.base)
                    || memory
                        .index
                        .is_some_and(|index| layout.array == ArrayLayout::Other(index))
                {
                    return Err("array_parameter_layout_outside_reference");
                }
                let (destination, _) = register_of(destination, &[64])?;
                form(
                    Family::ReadOnlySib,
                    Op::Load {
                        memory,
                        destination,
                    },
                )
            }
            (source, destination) => {
                if let Operand::Register { width: actual, .. } = source {
                    if actual != width {
                        return Err("operand_width_outside_reference");
                    }
                }
                let (destination, _) = register_of(destination, &[width])?;
                form(
                    Family::WidthConversion,
                    Op::Move {
                        width,
                        source,
                        destination,
                    },
                )
            }
        };
    }
    Err("outside_covered_families")
}

// ---------------------------------------------------------------------------
// Window lifting.
// ---------------------------------------------------------------------------

/// SysV INTEGER result registers in leaf order. Kept as data (rather than
/// a lifter import) because this ordering is part of the ABI contract the
/// reference checks.
const INTEGER_RESULT_REGISTERS: [usize; 3] = [0, 2, 1];

struct WindowObserver<'ctx> {
    seeds: Vec<BV<'ctx>>,
    xmm_seeds: Vec<BV<'ctx>>,
    initial_input_memory: Option<Array<'ctx>>,
    first_watched: usize,
    visits: BTreeMap<usize, Vec<MachineState<'ctx>>>,
}

impl<'ctx> LiftObserver<'ctx> for WindowObserver<'ctx> {
    fn seed_registers(
        &self,
        registers: &mut [BV<'ctx>],
        xmm: &mut [BV<'ctx>],
        _context: &'ctx Context,
    ) {
        for (register, seed) in registers.iter_mut().zip(&self.seeds) {
            *register = seed.clone();
        }
        for (register, seed) in xmm.iter_mut().zip(&self.xmm_seeds) {
            *register = seed.clone();
        }
    }

    fn observe(&mut self, index: usize, state: &MachineState<'ctx>) {
        if index == 0 {
            self.initial_input_memory
                .get_or_insert_with(|| state.input_memory.clone());
        }
        if index >= self.first_watched {
            self.visits.entry(index).or_default().push(state.clone());
        }
    }
}

enum Verdict {
    Agree,
    /// Agreement with a reference relation that leaves part of the successor
    /// state unconstrained.
    AgreeOpen,
    Disagree(Vec<String>),
    Unchecked(&'static str),
}

fn window_model<'ctx>(layout: Layout, context: &'ctx Context) -> Option<PureI64Body<'ctx>> {
    let parameters = if let ArrayLayout::Indexed { preceding } = layout.array {
        let scalars = (0..preceding)
            .map(|index| format!("a{index}: i64, "))
            .collect::<String>();
        format!("{scalars}parts: [i64], n: i64, g: f64, h: f64")
    } else {
        "a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: f64, h: f64".to_owned()
    };
    let requires = if matches!(layout.array, ArrayLayout::Indexed { .. }) {
        "len(parts) == n && n >= 4"
    } else {
        "true"
    };
    let leaf_type = |index, mask: u16| {
        if mask & (1u16 << index) != 0 {
            "f64"
        } else {
            "i64"
        }
    };
    // f64 literals are outside the admitted pure-i64 surface used for the
    // synthetic window; pass-through f64 parameters give the body the right
    // shape without giving those literals a semantics they do not need.
    let leaf_value = |index, mask: u16| {
        if mask & (1u16 << index) != 0 {
            if (0..index).filter(|leaf| mask & (1u16 << leaf) != 0).count() == 0 {
                "g"
            } else {
                "h"
            }
        } else {
            "0"
        }
    };
    let (declarations, result_type, body) = match layout.return_shape {
        ReturnShape::ScalarI64 => (String::new(), "i64".to_owned(), "0".to_owned()),
        ReturnShape::ScalarF64 => (String::new(), "f64".to_owned(), "g".to_owned()),
        ReturnShape::ScalarI128 => (String::new(), "i128".to_owned(), "0".to_owned()),
        ReturnShape::RegisterAggregate {
            leaf_count,
            double_mask,
        } => {
            let mask = double_mask;
            let fields = (0..leaf_count)
                .map(|index| format!("f{index}: {}", leaf_type(index, mask)))
                .collect::<Vec<_>>()
                .join(", ");
            let values = (0..leaf_count)
                .map(|index| format!("f{index}: {}", leaf_value(index, mask)))
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!("struct IndependentSemanticsWindowResult {{ {fields} }}\n"),
                "IndependentSemanticsWindowResult".to_owned(),
                format!("IndependentSemanticsWindowResult {{ {values} }}"),
            )
        }
        ReturnShape::Sret { leaf_count, .. } => {
            let fields = (0..leaf_count)
                .map(|index| format!("f{index}: i64"))
                .collect::<Vec<_>>()
                .join(", ");
            let values = (0..leaf_count)
                .map(|index| format!("f{index}: 0"))
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!("struct IndependentSemanticsWindowResult {{ {fields} }}\n"),
                "IndependentSemanticsWindowResult".to_owned(),
                format!("IndependentSemanticsWindowResult {{ {values} }}"),
            )
        }
        ReturnShape::Unsupported => return None,
    };
    let source = format!(
        "{declarations}atom independent_semantics_window({parameters}) -> {result_type} requires: {requires}; ensures: true; body: {{ {body} }};"
    );
    encode_pure_i64_module(&source, context, true, RefinedAdmission::CompositeV26)
        .ok()?
        .pop()
}

fn retq(offset: u64) -> Instruction {
    Instruction {
        offset,
        mnemonic: "retq".to_owned(),
        operands: String::new(),
    }
}

/// Step the independent reference through the straight-line prefix from a
/// flag producer up to (but excluding) the instruction being checked. The
/// production lifter executes the same prefix in the synthetic window; this
/// reconstruction is what makes mutating producers and intervening
/// flag-preserving moves compositional instead of fixture-shaped.
fn step_prefix<'ctx>(
    context: &'ctx Context,
    layout: Layout,
    entry: &[BV<'ctx>],
    input_memory: &Array<'ctx>,
    elements: Option<&Array<'ctx>>,
    array_base_seed: Option<&BV<'ctx>>,
    prefix: &[Instruction],
) -> Option<(Vec<BV<'ctx>>, Option<Flags<'ctx>>)> {
    let mut registers = entry.to_vec();
    let mut flags = None;
    for instruction in prefix {
        let form = classify(instruction, layout).ok()?;
        if form.op.is_boundary() {
            return None;
        }
        let expected = {
            let reference = Reference {
                context,
                entry: &registers,
                input_memory,
                elements,
                array_base_seed,
            };
            reference.step(form.op, flags.as_ref()).ok()?
        };
        registers = expected.registers;
        flags = match expected.flags {
            ExpectedFlags::Preserved => flags,
            ExpectedFlags::Set(set) => Some(set),
            ExpectedFlags::Unmodeled => None,
        };
    }
    Some((registers, flags))
}

fn check_instruction(
    instruction: &Instruction,
    form: &Form,
    prefix: Option<&[Instruction]>,
    next: u64,
    function_size: u64,
    layout: Layout,
    tamper: Option<Tamper<'_>>,
) -> Verdict {
    let mut config = Config::new();
    config.set_timeout_msec(u64::from(ESCALATED_TIMEOUT_MS));
    config.set_param_value("rlimit", &ESCALATED_RESOURCE_LIMIT.to_string());
    let context = Context::new(&config);
    let Some(model) = window_model(layout, &context) else {
        return Verdict::Unchecked("reference_model_unavailable");
    };
    let mut window = prefix.unwrap_or(&[]).to_vec();
    let position = window.len();
    let branch_target = match form.op {
        Op::Ret => None,
        Op::Jcc { displacement, .. } | Op::Jmp { displacement } => {
            let target = i128::from(next) + i128::from(displacement);
            let in_range = (0..i128::from(function_size)).contains(&target);
            let target = target as u64;
            if !in_range
                || target == instruction.offset
                || prefix
                    .unwrap_or(&[])
                    .iter()
                    .any(|prefix| prefix.offset == target)
            {
                return Verdict::Unchecked("branch_target_layout_outside_reference");
            }
            Some(target)
        }
        _ => None,
    };
    window.push(instruction.clone());
    if !matches!(form.op, Op::Ret) {
        window.push(retq(next));
        if let Some(target) = branch_target.filter(|target| *target != next) {
            window.push(retq(target));
        }
    }
    let mut observer = WindowObserver {
        seeds: (0..16)
            .map(|index| {
                BV::fresh_const(&context, &format!("independent_entry_{}", GPR64[index]), 64)
            })
            .collect(),
        xmm_seeds: (0..16)
            .map(|index| BV::fresh_const(&context, &format!("independent_entry_xmm{index}"), 128))
            .collect(),
        initial_input_memory: None,
        first_watched: if matches!(form.op, Op::Ret) {
            position
        } else {
            position + 1
        },
        visits: BTreeMap::new(),
    };
    let lifted = lift_inner(
        &window,
        function_size,
        &model,
        &BTreeMap::new(),
        &context,
        Some(&mut observer),
    );
    let Ok(lifted) = lifted else {
        return Verdict::Unchecked("lifter_rejected_window");
    };
    let mut entry = observer.seeds.clone();
    let mut elements = None;
    let mut array_base_seed = None;
    if let Some((length_register, pointer_register)) = layout.array.registers() {
        let Some(Some((length, store))) = model.array_params.iter().find(|array| array.is_some())
        else {
            return Verdict::Unchecked("reference_model_unavailable");
        };
        entry[length_register] = length.clone();
        elements = Some(store.clone());
        array_base_seed = Some(observer.seeds[pointer_register].clone());
    }
    let Some(input_memory) = observer.initial_input_memory.clone() else {
        return Verdict::Unchecked("lifter_rejected_window");
    };
    let mut visits = observer.visits;
    if let Some(tamper) = tamper {
        for states in visits.values_mut() {
            for state in states {
                tamper(instruction, state);
            }
        }
    }
    let prefix_step = prefix.map(|prefix| {
        step_prefix(
            &context,
            layout,
            &entry,
            &input_memory,
            elements.as_ref(),
            array_base_seed.as_ref(),
            prefix,
        )
    });
    let (producer_registers, prefix_flags) = match prefix_step {
        Some(Some((registers, flags))) => (registers, flags),
        Some(None) => return Verdict::Unchecked("flag_producer_outside_reference"),
        None => (entry.to_vec(), None),
    };
    // Consumers execute after the whole straight-line producer prefix, not
    // in the original function-entry state. Re-rooting the reference at the
    // reconstructed prefix output keeps mutating arithmetic producers and
    // intervening flag-preserving moves independent rather than ignoring
    // half of the instruction pair.
    let consumer_reference = Reference {
        context: &context,
        entry: &producer_registers,
        input_memory: &input_memory,
        elements: elements.as_ref(),
        array_base_seed: array_base_seed.as_ref(),
    };
    let prefix_flags = prefix_flags.as_ref();
    let mut observables = Vec::new();
    match form.op {
        Op::Ret => {
            let [path] = lifted.paths.as_slice() else {
                return Verdict::Disagree(vec!["path_shape".to_owned()]);
            };
            let expected = expected_window_returns(
                layout.return_shape,
                &producer_registers,
                &observer.xmm_seeds,
                &context,
            );
            let expected_len = match layout.return_shape {
                ReturnShape::ScalarI64 | ReturnShape::ScalarF64 | ReturnShape::ScalarI128 => 1,
                ReturnShape::RegisterAggregate { leaf_count, .. }
                | ReturnShape::Sret { leaf_count, .. } => leaf_count,
                ReturnShape::Unsupported => {
                    return Verdict::Unchecked("return_shape_outside_reference")
                }
            };
            if path.return_values.len() != expected_len
                || path
                    .return_values
                    .iter()
                    .zip(0..expected_len)
                    .any(|(value, leaf)| {
                        value.get_size()
                            != if matches!(layout.return_shape, ReturnShape::ScalarI128) {
                                128
                            } else {
                                64
                            }
                            || leaf >= 16
                    })
            {
                return Verdict::Disagree(vec!["return_shape".to_owned()]);
            }
            if let Some(expected) = expected {
                if expected.len() != path.return_values.len()
                    || expected
                        .iter()
                        .zip(&path.return_values)
                        .any(|(expected, actual)| expected.get_size() != actual.get_size())
                {
                    return Verdict::Disagree(vec!["return_shape".to_owned()]);
                }
                for (leaf, (actual, expected)) in
                    path.return_values.iter().zip(&expected).enumerate()
                {
                    observables.push((format!("return_value leaf {leaf}"), actual._eq(expected)));
                }
            }
        }
        Op::Jcc { condition, .. } => {
            let Some(flags) = prefix_flags else {
                return Verdict::Unchecked("flag_producer_outside_reference");
            };
            let Some(taken) = flags.condition(&context, condition) else {
                return Verdict::Unchecked("condition_outside_reference");
            };
            let fallthrough_index = position + 1;
            let fallthrough = visits.remove(&fallthrough_index).unwrap_or_default();
            let target = visits.remove(&(position + 2)).unwrap_or_default();
            let path_condition = single_path_condition;
            let mut finals = Vec::new();
            if target.is_empty() {
                let [first, second] = fallthrough.as_slice() else {
                    return Verdict::Disagree(vec!["path_shape".to_owned()]);
                };
                let (Some(first_condition), Some(second_condition)) =
                    (path_condition(first), path_condition(second))
                else {
                    return Verdict::Disagree(vec!["path_shape".to_owned()]);
                };
                let in_order = Bool::and(
                    &context,
                    &[
                        &first_condition._eq(&taken.not()),
                        &second_condition._eq(&taken),
                    ],
                );
                let swapped = Bool::and(
                    &context,
                    &[
                        &first_condition._eq(&taken),
                        &second_condition._eq(&taken.not()),
                    ],
                );
                observables.push((
                    "path_condition".to_owned(),
                    Bool::or(&context, &[&in_order, &swapped]),
                ));
                finals.extend(fallthrough);
            } else {
                let ([fallthrough_state], [target_state]) =
                    (fallthrough.as_slice(), target.as_slice())
                else {
                    return Verdict::Disagree(vec!["path_shape".to_owned()]);
                };
                let (Some(fallthrough_condition), Some(target_condition)) = (
                    path_condition(fallthrough_state),
                    path_condition(target_state),
                ) else {
                    return Verdict::Disagree(vec!["path_shape".to_owned()]);
                };
                observables.push((
                    "path_condition fallthrough".to_owned(),
                    fallthrough_condition._eq(&taken.not()),
                ));
                observables.push((
                    "path_condition taken".to_owned(),
                    target_condition._eq(&taken),
                ));
                finals.push(fallthrough_state.clone());
                finals.push(target_state.clone());
            }
            for state in &finals {
                consumer_reference.compare_registers(state, &producer_registers, &mut observables);
                observables.push((
                    "input_memory".to_owned(),
                    state.input_memory._eq(&input_memory),
                ));
                if let Err(label) =
                    compare_flags(&context, prefix_flags, &state.flags, &mut observables)
                {
                    return Verdict::Disagree(vec![label]);
                }
            }
        }
        Op::Jmp { .. } => {
            let fallthrough_index = position + 1;
            let target_index = position + 2;
            let fallthrough = visits.remove(&fallthrough_index).unwrap_or_default();
            let target = visits.remove(&target_index).unwrap_or_default();
            let target_is_fallthrough = branch_target == Some(next);
            let finals = if target_is_fallthrough {
                if !target.is_empty() {
                    return Verdict::Disagree(vec!["path_shape".to_owned()]);
                }
                fallthrough
            } else {
                if !fallthrough.is_empty() {
                    return Verdict::Disagree(vec!["path_shape".to_owned()]);
                }
                target
            };
            let [state] = finals.as_slice() else {
                return Verdict::Disagree(vec!["path_shape".to_owned()]);
            };
            if !state.path_conditions.is_empty() {
                return Verdict::Disagree(vec!["path_shape".to_owned()]);
            }
            consumer_reference.compare_registers(state, &producer_registers, &mut observables);
            observables.push((
                "input_memory".to_owned(),
                state.input_memory._eq(&input_memory),
            ));
            if let Err(label) =
                compare_flags(&context, prefix_flags, &state.flags, &mut observables)
            {
                return Verdict::Disagree(vec![label]);
            }
        }
        op => {
            let Some(states) = visits.remove(&(position + 1)) else {
                return Verdict::Disagree(vec!["path_shape".to_owned()]);
            };
            let [state] = states.as_slice() else {
                return Verdict::Disagree(vec!["path_shape".to_owned()]);
            };
            if !state.path_conditions.is_empty() {
                return Verdict::Disagree(vec!["path_shape".to_owned()]);
            }
            let expected = match consumer_reference.step(op, prefix_flags) {
                Ok(expected) => expected,
                Err(reason) => return Verdict::Unchecked(reason),
            };
            consumer_reference.compare_registers(state, &expected.registers, &mut observables);
            if expected.reads_input_memory {
                observables.push((
                    "input_memory_use".to_owned(),
                    Bool::from_bool(&context, state.used_input_memory),
                ));
            }
            observables.push((
                "input_memory".to_owned(),
                state.input_memory._eq(&input_memory),
            ));
            let modeled = !matches!(expected.flags, ExpectedFlags::Unmodeled);
            let flags = match expected.flags {
                ExpectedFlags::Preserved => prefix_flags.cloned(),
                ExpectedFlags::Set(flags) => Some(flags),
                ExpectedFlags::Unmodeled => None,
            };
            if modeled {
                if let Err(label) =
                    compare_flags(&context, flags.as_ref(), &state.flags, &mut observables)
                {
                    return Verdict::Disagree(vec![label]);
                }
            }
        }
    }
    decide(&context, &observables)
}

/// Return leaves of the no-op window under the SysV result convention.
/// `Sret` returns `None`: its leaves live in caller memory written by earlier
/// instructions, so an isolated `retq` can only check leaf count and width;
/// the stores themselves remain under the store-lift prohibition.
fn expected_window_returns<'ctx>(
    shape: ReturnShape,
    entry: &[BV<'ctx>],
    xmm_entry: &[BV<'ctx>],
    _context: &'ctx Context,
) -> Option<Vec<BV<'ctx>>> {
    match shape {
        ReturnShape::ScalarI64 => Some(vec![entry[0].clone()]),
        ReturnShape::ScalarF64 => Some(vec![xmm_entry[0].extract(63, 0)]),
        ReturnShape::ScalarI128 => Some(vec![entry[2].clone().concat(&entry[0])]),
        ReturnShape::RegisterAggregate {
            leaf_count,
            double_mask,
        } => {
            let mut integer = 0usize;
            let mut float = 0usize;
            let mut values = Vec::new();
            for leaf in 0..leaf_count {
                if double_mask & (1u16 << leaf) != 0 {
                    values.push(xmm_entry.get(float)?.extract(63, 0));
                    float += 1;
                } else {
                    values.push(entry[*INTEGER_RESULT_REGISTERS.get(integer)?].clone());
                    integer += 1;
                }
            }
            Some(values)
        }
        ReturnShape::Sret { .. } | ReturnShape::Unsupported => None,
    }
}

fn single_path_condition<'ctx>(state: &MachineState<'ctx>) -> Option<Bool<'ctx>> {
    match state.path_conditions.as_slice() {
        [condition] => Some(condition.clone()),
        _ => None,
    }
}

fn decide(context: &Context, observables: &[(String, Bool<'_>)]) -> Verdict {
    decide_with_assumptions(context, &[], observables)
}

/// Decide equality observables under assumptions describing the domain on
/// which the instruction is architecturally defined and the source inputs
/// are admitted. The reference itself supplies the architectural part; the
/// source part comes from the re-encoded model, not from lifter helper code.
fn decide_with_assumptions(
    context: &Context,
    assumptions: &[Bool<'_>],
    observables: &[(String, Bool<'_>)],
) -> Verdict {
    let solver = Solver::new(context);
    for assumption in assumptions {
        solver.assert(assumption);
    }
    let equalities = observables
        .iter()
        .map(|(_, equality)| equality)
        .collect::<Vec<_>>();
    solver.assert(&Bool::and(context, &equalities).not());
    match solver.check() {
        SatResult::Unsat => Verdict::Agree,
        SatResult::Unknown => Verdict::Unchecked("solver_unknown"),
        SatResult::Sat => {
            let model = solver.get_model();
            let mut labels = observables
                .iter()
                .filter(|(_, equality)| {
                    model
                        .as_ref()
                        .and_then(|model| model.eval(equality, true))
                        .and_then(|value| value.as_bool())
                        != Some(true)
                })
                .map(|(label, _)| label.clone())
                .collect::<Vec<_>>();
            if labels.is_empty() {
                labels.push("unattributed".to_owned());
            }
            Verdict::Disagree(labels)
        }
    }
}

// ---------------------------------------------------------------------------
// Reference semantics.
// ---------------------------------------------------------------------------

/// Flag state the reference expects, in the shape the lifter records it.
#[derive(Clone)]
enum Flags<'ctx> {
    Unknown,
    Compare {
        left: BV<'ctx>,
        right: BV<'ctx>,
        width: u32,
    },
    Arithmetic {
        value: BV<'ctx>,
        carry: Bool<'ctx>,
        overflow: Bool<'ctx>,
        width: u32,
    },
    Result {
        value: BV<'ctx>,
        width: u32,
    },
    ZeroFlagResult {
        value: BV<'ctx>,
        width: u32,
    },
    IncDecResult {
        value: BV<'ctx>,
        overflow: Bool<'ctx>,
        width: u32,
    },
    /// Flag bits read from a machine, used only to replay observations.
    Bits {
        carry: Bool<'ctx>,
        zero: Bool<'ctx>,
        sign: Bool<'ctx>,
        overflow: Bool<'ctx>,
    },
}

impl<'ctx> Flags<'ctx> {
    /// Canonical x86 condition `suffix` from the flags this producer leaves.
    /// Carry-consuming conditions are available only when the producer
    /// architecturally writes CF; `inc`/`dec` deliberately do not invent one.
    fn condition(&self, context: &'ctx Context, suffix: &str) -> Option<Bool<'ctx>> {
        match self {
            Flags::Compare { left, right, width } => {
                cmp_condition(context, left, right, *width, suffix)
            }
            Flags::Result { value, width } => test_condition(context, value, *width, suffix),
            Flags::Arithmetic {
                value,
                carry,
                overflow,
                width,
            } => {
                let zero = value._eq(&BV::from_u64(context, 0, *width));
                let sign = sign_bit(context, value, *width);
                let less = sign._eq(overflow).not();
                Some(match suffix {
                    "e" => zero,
                    "ne" => zero.not(),
                    "s" => sign,
                    "ns" => sign.not(),
                    "l" => less,
                    "ge" => less.not(),
                    "le" => Bool::or(context, &[&less, &zero]),
                    "g" => Bool::and(context, &[&less.not(), &zero.not()]),
                    "b" => carry.clone(),
                    "ae" => carry.not(),
                    "be" => Bool::or(context, &[carry, &zero]),
                    "a" => Bool::and(context, &[&carry.not(), &zero.not()]),
                    _ => return None,
                })
            }
            Flags::ZeroFlagResult { value, width } => {
                let zero = value._eq(&BV::from_u64(context, 0, *width));
                match suffix {
                    "e" => Some(zero),
                    "ne" => Some(zero.not()),
                    _ => None,
                }
            }
            Flags::IncDecResult {
                value,
                overflow,
                width,
            } => {
                let zero = value._eq(&BV::from_u64(context, 0, *width));
                let sign = sign_bit(context, value, *width);
                let less = sign._eq(overflow).not();
                Some(match suffix {
                    "e" => zero,
                    "ne" => zero.not(),
                    "s" => sign,
                    "ns" => sign.not(),
                    "l" => less,
                    "ge" => less.not(),
                    "le" => Bool::or(context, &[&less, &zero]),
                    "g" => Bool::and(context, &[&less.not(), &zero.not()]),
                    _ => return None,
                })
            }
            Flags::Bits {
                carry,
                zero,
                sign,
                overflow,
            } => {
                let less = sign._eq(overflow).not();
                Some(match suffix {
                    "e" => zero.clone(),
                    "ne" => zero.not(),
                    "s" => sign.clone(),
                    "ns" => sign.not(),
                    "l" => less,
                    "ge" => less.not(),
                    "le" => Bool::or(context, &[&less, zero]),
                    "g" => Bool::and(context, &[&less.not(), &zero.not()]),
                    "b" => carry.clone(),
                    "ae" => carry.not(),
                    "be" => Bool::or(context, &[carry, zero]),
                    "a" => Bool::and(context, &[&carry.not(), &zero.not()]),
                    _ => return None,
                })
            }
            Flags::Unknown => None,
        }
    }
}

enum ExpectedFlags<'ctx> {
    Preserved,
    Set(Flags<'ctx>),
    Unmodeled,
}

struct Expected<'ctx> {
    registers: Vec<BV<'ctx>>,
    flags: ExpectedFlags<'ctx>,
    reads_input_memory: bool,
}

fn sign_bit<'ctx>(context: &'ctx Context, value: &BV<'ctx>, width: u32) -> Bool<'ctx> {
    value
        .extract(width - 1, width - 1)
        ._eq(&BV::from_u64(context, 1, 1))
}

/// x86 condition codes after `cmp right, left` (AT&T), from the definition
/// of the subtraction `left - right`: ZF, SF, CF (unsigned borrow) and OF.
fn cmp_condition<'ctx>(
    context: &'ctx Context,
    left: &BV<'ctx>,
    right: &BV<'ctx>,
    width: u32,
    suffix: &str,
) -> Option<Bool<'ctx>> {
    let difference = left.bvsub(right);
    let zero = left._eq(right);
    let sign = sign_bit(context, &difference, width);
    let overflow = Bool::and(
        context,
        &[
            &sign_bit(context, left, width)
                ._eq(&sign_bit(context, right, width))
                .not(),
            &sign._eq(&sign_bit(context, left, width)).not(),
        ],
    );
    let carry = left.bvult(right);
    let less = sign._eq(&overflow).not();
    Some(match suffix {
        "e" => zero,
        "ne" => zero.not(),
        "s" => sign,
        "ns" => sign.not(),
        "l" => less,
        "ge" => less.not(),
        "le" => Bool::or(context, &[&less, &zero]),
        "g" => Bool::and(context, &[&less.not(), &zero.not()]),
        "b" => carry,
        "ae" => carry.not(),
        "be" => Bool::or(context, &[&carry, &zero]),
        "a" => Bool::and(context, &[&carry.not(), &zero.not()]),
        _ => return None,
    })
}

/// x86 condition codes after `test`: ZF and SF from the AND result, with CF
/// and OF architecturally cleared.
fn test_condition<'ctx>(
    context: &'ctx Context,
    value: &BV<'ctx>,
    width: u32,
    suffix: &str,
) -> Option<Bool<'ctx>> {
    let zero = value._eq(&BV::from_u64(context, 0, width));
    let sign = sign_bit(context, value, width);
    Some(match suffix {
        "e" | "be" => zero,
        "ne" | "a" => zero.not(),
        "s" | "l" => sign,
        "ns" | "ge" => sign.not(),
        "le" => Bool::or(context, &[&zero, &sign]),
        "g" => Bool::and(context, &[&zero.not(), &sign.not()]),
        "b" => Bool::from_bool(context, false),
        "ae" => Bool::from_bool(context, true),
        _ => return None,
    })
}

/// Independent syntactic recognition of a `leaq`-composed array address:
/// the term must be an additive tree whose leaves are exactly the array
/// pointer seed (once), any number of scale-8 multiplications, and constant
/// numerals. The reference recognizes the composition shape on its own —
/// sharing no inspection code with the lifter — so a lifter-side
/// mis-composition is still a divergence the double-check can catch.
/// Anything else (unscaled leaves, non-8 multipliers, subtractions,
/// memory terms) is not a composition and falls back to free input memory.
fn decompose_composed_array_base<'ctx>(
    term: &BV<'ctx>,
    array_base_seed: &BV<'ctx>,
) -> Option<(Vec<BV<'ctx>>, u64)> {
    fn walk<'ctx>(
        term: &BV<'ctx>,
        array_base_seed: &BV<'ctx>,
        seed_count: &mut usize,
        index_terms: &mut Vec<BV<'ctx>>,
        constant: &mut u64,
        depth: usize,
    ) -> bool {
        if depth >= 64 {
            return false;
        }
        if term.get_z3_ast() == array_base_seed.get_z3_ast() {
            *seed_count += 1;
            return true;
        }
        let dynamic = Dynamic::from(term);
        let children = dynamic.children();
        match dynamic.decl().kind() {
            DeclKind::BADD if children.len() == 2 => {
                let Some(left) = children[0].as_bv() else {
                    return false;
                };
                let Some(right) = children[1].as_bv() else {
                    return false;
                };
                walk(
                    &left,
                    array_base_seed,
                    seed_count,
                    index_terms,
                    constant,
                    depth + 1,
                ) && walk(
                    &right,
                    array_base_seed,
                    seed_count,
                    index_terms,
                    constant,
                    depth + 1,
                )
            }
            DeclKind::BMUL if children.len() == 2 => {
                let Some(left) = children[0].as_bv() else {
                    return false;
                };
                let Some(right) = children[1].as_bv() else {
                    return false;
                };
                let index = if matches!(left.decl().kind(), DeclKind::BNUM)
                    && left.as_u64() == Some(8)
                {
                    right
                } else if matches!(right.decl().kind(), DeclKind::BNUM) && right.as_u64() == Some(8)
                {
                    left
                } else {
                    return false;
                };
                index_terms.push(index);
                true
            }
            DeclKind::BNUM => {
                let Some(value) = term.as_u64() else {
                    return false;
                };
                *constant = constant.wrapping_add(value);
                true
            }
            _ => false,
        }
    }
    let mut seed_count = 0;
    let mut index_terms = Vec::new();
    let mut constant = 0u64;
    let recognized = walk(
        term,
        array_base_seed,
        &mut seed_count,
        &mut index_terms,
        &mut constant,
        0,
    );
    if !recognized || seed_count != 1 {
        return None;
    }
    Some((index_terms, constant))
}

struct Reference<'a, 'ctx> {
    context: &'ctx Context,
    entry: &'a [BV<'ctx>],
    input_memory: &'a Array<'ctx>,
    elements: Option<&'a Array<'ctx>>,
    /// Original entry seed of the array data pointer when `elements` is
    /// set. Element binding follows the lifter's copy-transparent rule:
    /// the load binds when the base register's *term* is syntactically
    /// identical to this seed, whatever register holds it — copies of the
    /// pointer share the seed term, so binding is a property of the
    /// address term shape rather than the register number.
    array_base_seed: Option<&'a BV<'ctx>>,
}

impl<'ctx> Reference<'_, 'ctx> {
    fn constant(&self, value: u64, width: u32) -> BV<'ctx> {
        BV::from_u64(self.context, value, 64).extract(width - 1, 0)
    }

    fn read(&self, operand: Operand, width: u32) -> BV<'ctx> {
        match operand {
            Operand::Register { index, .. } => self.register(index, width),
            Operand::Immediate(value) => self.constant(value, width),
            Operand::Memory(_) => unreachable!("memory operands are classified as loads"),
        }
    }

    fn register(&self, index: usize, width: u32) -> BV<'ctx> {
        // Registers hold the semantic 64-bit value, so a full-width
        // `extract(63, 0)` is the identity. Skipping the redundant node
        // mirrors the lifter exactly: a width-64 copy reproduces the
        // source term itself, which is what makes array element binding
        // copy-transparent in both semantics.
        if width == 64 {
            self.entry[index].clone()
        } else {
            self.entry[index].extract(width - 1, 0)
        }
    }

    /// Architectural register write: 64-bit replaces, 32-bit zero-extends,
    /// 8-bit merges into the low byte.
    fn write(&self, registers: &mut [BV<'ctx>], index: usize, width: u32, value: BV<'ctx>) {
        registers[index] = match width {
            64 => value,
            32 => value.zero_ext(32),
            8 => self.entry[index].extract(63, 8).concat(&value),
            _ => unreachable!("widths are classified"),
        };
    }

    fn arithmetic(
        &self,
        left: &BV<'ctx>,
        right: &BV<'ctx>,
        carry_in: &Bool<'ctx>,
        subtract: bool,
        width: u32,
    ) -> Flags<'ctx> {
        let carry_bit = carry_in.ite(
            &BV::from_u64(self.context, 1, width + 1),
            &BV::from_u64(self.context, 0, width + 1),
        );
        let wide_left = left.zero_ext(1);
        let wide_right = right.zero_ext(1);
        let wide = if subtract {
            wide_left.bvsub(&wide_right).bvsub(&carry_bit)
        } else {
            wide_left.bvadd(&wide_right).bvadd(&carry_bit)
        };
        let value = wide.extract(width - 1, 0);
        let left_sign = sign_bit(self.context, left, width);
        let right_sign = sign_bit(self.context, right, width);
        let operand_signs_match = left_sign._eq(&right_sign);
        let overflow = Bool::and(
            self.context,
            &[
                &if subtract {
                    operand_signs_match.not()
                } else {
                    operand_signs_match
                },
                &sign_bit(self.context, &value, width)._eq(&left_sign).not(),
            ],
        );
        Flags::Arithmetic {
            carry: sign_bit(self.context, &wide.extract(width, width), 1),
            value,
            overflow,
            width,
        }
    }

    fn shift(&self, op: ShiftOp, value: &BV<'ctx>, count: &BV<'ctx>) -> BV<'ctx> {
        match op {
            ShiftOp::Shl => value.bvshl(count),
            ShiftOp::Shr => value.bvlshr(count),
            ShiftOp::Sar => value.bvashr(count),
        }
    }

    /// Masked shift count: the immediate (`None` when symbolic) and the
    /// `width`-bit count term, masked to 5 or 6 bits as x86 does.
    fn count(&self, count: Count, width: u32) -> (Option<u64>, BV<'ctx>) {
        let mask_bits = if width == 64 { 6 } else { 5 };
        match count {
            Count::Immediate(value) => {
                let masked = value & ((1 << mask_bits) - 1);
                (Some(masked), self.constant(masked, width))
            }
            Count::Cl => (
                None,
                self.entry[1]
                    .extract(mask_bits - 1, 0)
                    .zero_ext(width - mask_bits),
            ),
        }
    }

    fn step(&self, op: Op, prefix: Option<&Flags<'ctx>>) -> Result<Expected<'ctx>, &'static str> {
        let context = self.context;
        let mut registers = self.entry.to_vec();
        let mut reads_input_memory = false;
        let flags = match op {
            Op::Binary {
                op,
                width,
                source,
                destination,
            } => {
                let left = self.register(destination, width);
                let right = self.read(source, width);
                let (value, flags) = match op {
                    BinaryOp::Add | BinaryOp::Sub => {
                        let flags = self.arithmetic(
                            &left,
                            &right,
                            &Bool::from_bool(context, false),
                            op == BinaryOp::Sub,
                            width,
                        );
                        let Flags::Arithmetic { value, .. } = &flags else {
                            unreachable!()
                        };
                        (Some(value.clone()), flags)
                    }
                    BinaryOp::Adc | BinaryOp::Sbb => {
                        let carry_in = prefix
                            .and_then(|flags| flags.condition(context, "b"))
                            .ok_or("flag_producer_outside_reference")?;
                        let flags =
                            self.arithmetic(&left, &right, &carry_in, op == BinaryOp::Sbb, width);
                        let Flags::Arithmetic { value, .. } = &flags else {
                            unreachable!()
                        };
                        (Some(value.clone()), flags)
                    }
                    BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => {
                        let value = match op {
                            BinaryOp::And => left.bvand(&right),
                            BinaryOp::Or => left.bvor(&right),
                            _ => left.bvxor(&right),
                        };
                        (Some(value.clone()), Flags::Result { value, width })
                    }
                    BinaryOp::Cmp => (None, Flags::Compare { left, right, width }),
                    BinaryOp::Test => (
                        None,
                        Flags::Result {
                            value: left.bvand(&right),
                            width,
                        },
                    ),
                };
                if let Some(value) = value {
                    self.write(&mut registers, destination, width, value);
                }
                ExpectedFlags::Set(flags)
            }
            Op::Unary {
                op,
                width,
                destination,
            } => {
                let value = self.register(destination, width);
                let one = self.constant(1, width);
                let zero = self.constant(0, width);
                let (result, flags) = match op {
                    UnaryOp::Inc | UnaryOp::Dec => {
                        let result = if op == UnaryOp::Inc {
                            value.bvadd(&one)
                        } else {
                            value.bvsub(&one)
                        };
                        let boundary = if op == UnaryOp::Inc {
                            1u64 << (width - 1)
                        } else {
                            (1u64 << (width - 1)) - 1
                        };
                        let overflow = result._eq(&self.constant(boundary, width));
                        (
                            result.clone(),
                            ExpectedFlags::Set(Flags::IncDecResult {
                                value: result,
                                overflow,
                                width,
                            }),
                        )
                    }
                    UnaryOp::Neg => {
                        let flags = self.arithmetic(
                            &zero,
                            &value,
                            &Bool::from_bool(context, false),
                            true,
                            width,
                        );
                        let Flags::Arithmetic { value: result, .. } = &flags else {
                            unreachable!()
                        };
                        (result.clone(), ExpectedFlags::Set(flags))
                    }
                    UnaryOp::Not => (value.bvnot(), ExpectedFlags::Preserved),
                };
                self.write(&mut registers, destination, width, result);
                flags
            }
            Op::Multiply {
                width,
                left,
                right,
                destination,
            } => {
                let product = self.register(left, width).bvmul(&self.read(right, width));
                self.write(&mut registers, destination, width, product);
                ExpectedFlags::Unmodeled
            }
            Op::WideMultiply { signed, source } => {
                let extend = |value: &BV<'ctx>| {
                    if signed {
                        value.sign_ext(64)
                    } else {
                        value.zero_ext(64)
                    }
                };
                let product = extend(&self.entry[0]).bvmul(&extend(&self.entry[source]));
                registers[0] = product.extract(63, 0);
                registers[2] = product.extract(127, 64);
                ExpectedFlags::Unmodeled
            }
            Op::Move {
                width,
                source,
                destination,
            } => {
                let value = self.read(source, width);
                self.write(&mut registers, destination, width, value);
                ExpectedFlags::Preserved
            }
            Op::Extend {
                signed,
                from,
                to,
                source,
                destination,
            } => {
                let value = self.register(source, from);
                let value = if signed {
                    value.sign_ext(to - from)
                } else {
                    value.zero_ext(to - from)
                };
                self.write(&mut registers, destination, to, value);
                ExpectedFlags::Preserved
            }
            Op::AccumulatorSign { width } => {
                let sign = self.entry[0]
                    .extract(width - 1, width - 1)
                    .sign_ext(width - 1);
                self.write(&mut registers, 2, width, sign);
                ExpectedFlags::Preserved
            }
            Op::Shift {
                op,
                width,
                count,
                destination,
            } => {
                let (immediate, count) = self.count(count, width);
                let value = self.shift(op, &self.register(destination, width), &count);
                self.write(&mut registers, destination, width, value.clone());
                shift_flags(immediate, value, width)
            }
            Op::DoubleShift {
                left,
                count,
                source,
                destination,
            } => {
                let (immediate, count) = self.count(count, 64);
                let complement = self.constant(64, 64).bvsub(&count);
                let (kept, filled) = (&self.entry[destination], &self.entry[source]);
                let value = if left {
                    kept.bvshl(&count).bvor(&filled.bvlshr(&complement))
                } else {
                    kept.bvlshr(&count).bvor(&filled.bvshl(&complement))
                };
                registers[destination] = value.clone();
                shift_flags(immediate, value, 64)
            }
            Op::Load {
                memory,
                destination,
            } => {
                let address_of = || {
                    let mut address = self.entry[memory.base].bvadd(&BV::from_i64(
                        context,
                        memory.displacement,
                        64,
                    ));
                    if let Some(index) = memory.index {
                        address = address.bvadd(&self.entry[index].bvmul(&BV::from_u64(
                            context,
                            memory.scale,
                            64,
                        )));
                    }
                    address
                };
                // Element index for array-store binding, if any: direct
                // when the base term is exactly the pointer seed,
                // compositional when it is a `leaq`-produced additive
                // composition recognized syntactically by the independent
                // `decompose_composed_array_base` — never guessed. Both
                // paths construct the index in the lifter's exact operand
                // order: decomposed/load index terms first, the total
                // displacement constant last, so one logical cell is one
                // term shape in both semantics.
                let mut composed_index_terms = Vec::new();
                let mut composed_constant = 0u64;
                let mut composed_recognized = false;
                let element_index = match (self.elements, self.array_base_seed) {
                    (Some(_), Some(array_base_seed))
                        if memory.index.is_none() || memory.scale == 8 =>
                    {
                        if memory.displacement % 8 != 0 {
                            return Err("array_parameter_layout_outside_reference");
                        }
                        if self.entry[memory.base].get_z3_ast() == array_base_seed.get_z3_ast() {
                            Some(match memory.index {
                                Some(index) => self.entry[index].bvadd(&BV::from_i64(
                                    context,
                                    memory.displacement / 8,
                                    64,
                                )),
                                None => BV::from_i64(context, memory.displacement / 8, 64),
                            })
                        } else if let Some((index_terms, constant)) =
                            decompose_composed_array_base(&self.entry[memory.base], array_base_seed)
                        {
                            composed_index_terms = index_terms;
                            composed_constant = constant;
                            composed_recognized = true;
                            None
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let element_index = match element_index {
                    Some(element_index) => Some(element_index),
                    None if composed_recognized => {
                        let mut total =
                            composed_constant as u128 + (memory.displacement as u64) as u128;
                        total %= 1u128 << 64;
                        let total = total as u64;
                        if !total.is_multiple_of(8) || total > i64::MAX as u64 {
                            None
                        } else {
                            if let Some(index) = memory.index {
                                composed_index_terms.push(self.entry[index].clone());
                            }
                            let constant = BV::from_i64(context, (total / 8) as i64, 64);
                            match composed_index_terms.len() {
                                0 => Some(constant),
                                _ => {
                                    let mut element = composed_index_terms[0].clone();
                                    for index in &composed_index_terms[1..] {
                                        element = element.bvadd(index);
                                    }
                                    Some(element.bvadd(&constant))
                                }
                            }
                        }
                    }
                    None => None,
                };
                let value = match (self.elements, element_index) {
                    (Some(elements), Some(element)) => elements.select(&element),
                    _ => {
                        reads_input_memory = true;
                        self.input_memory.select(&address_of())
                    }
                };
                let Some(value) = value.as_bv() else {
                    return Err("reference_model_unavailable");
                };
                registers[destination] = value;
                ExpectedFlags::Preserved
            }
            Op::Address {
                address,
                destination,
            } => {
                let mut value = BV::from_i64(context, address.displacement, 64);
                if let Some(base) = address.base {
                    value = value.bvadd(&self.entry[base]);
                }
                if let Some(index) = address.index {
                    value = value.bvadd(&self.entry[index].bvmul(&BV::from_u64(
                        context,
                        address.scale,
                        64,
                    )));
                }
                registers[destination] = value;
                ExpectedFlags::Preserved
            }
            Op::Push { .. }
            | Op::Pop { .. }
            | Op::StackAdjust { .. }
            | Op::FrameStore { .. }
            | Op::FrameLoad { .. }
            | Op::SretStore { .. }
            | Op::Call => unreachable!("boundary forms are checked against the lifted function"),
            Op::SetCc {
                condition,
                destination,
            } => {
                let predicate = prefix
                    .and_then(|flags| flags.condition(context, condition))
                    .ok_or("flag_producer_outside_reference")?;
                let byte = predicate.ite(&self.constant(1, 8), &self.constant(0, 8));
                self.write(&mut registers, destination, 8, byte);
                ExpectedFlags::Preserved
            }
            Op::Cmov {
                condition,
                width,
                source,
                destination,
            } => {
                let predicate = prefix
                    .and_then(|flags| flags.condition(context, condition))
                    .ok_or("flag_producer_outside_reference")?;
                let value = predicate.ite(
                    &self.register(source, width),
                    &self.register(destination, width),
                );
                self.write(&mut registers, destination, width, value);
                ExpectedFlags::Preserved
            }
            Op::Jcc { .. } | Op::Jmp { .. } | Op::Ret => {
                unreachable!("control flow is checked per path")
            }
            Op::Division { .. } => {
                unreachable!("division is checked against the lifted function")
            }
        };
        Ok(Expected {
            registers,
            flags,
            reads_input_memory,
        })
    }

    fn compare_registers(
        &self,
        state: &MachineState<'ctx>,
        expected: &[BV<'ctx>],
        observables: &mut Vec<(String, Bool<'ctx>)>,
    ) {
        for (index, (actual, expected)) in state.registers.iter().zip(expected).enumerate() {
            if actual.get_size() != 64 {
                observables.push((
                    format!("register %{}", GPR64[index]),
                    Bool::from_bool(self.context, false),
                ));
            } else {
                observables.push((format!("register %{}", GPR64[index]), actual._eq(expected)));
            }
        }
    }
}

/// Flags after a shift: a masked-zero immediate count leaves them unchanged,
/// a nonzero immediate defines ZF/SF from the result, and a register count
/// (possibly zero) leaves them unknown to the reference.
fn shift_flags(immediate: Option<u64>, value: BV<'_>, width: u32) -> ExpectedFlags<'_> {
    match immediate {
        Some(0) => ExpectedFlags::Preserved,
        Some(_) => ExpectedFlags::Set(Flags::ZeroFlagResult { value, width }),
        None => ExpectedFlags::Set(Flags::Unknown),
    }
}

/// Compare the lifter's recorded flags with the reference. A preserved
/// instruction without a known producer must leave the window's initial
/// (unknown) flags in place. A structurally different record is reported as
/// the `flags` observable.
fn compare_flags<'ctx>(
    context: &'ctx Context,
    expected: Option<&Flags<'ctx>>,
    actual: &FlagState<'ctx>,
    observables: &mut Vec<(String, Bool<'ctx>)>,
) -> Result<(), String> {
    let label = || "flags".to_owned();
    let mut push = |equalities: Vec<Bool<'ctx>>| {
        observables.push((
            label(),
            Bool::and(context, &equalities.iter().collect::<Vec<_>>()),
        ));
    };
    let same_width = |left: &BV<'ctx>, right: &BV<'ctx>| left.get_size() == right.get_size();
    match (expected.unwrap_or(&Flags::Unknown), actual) {
        (Flags::Unknown, FlagState::Unknown) => Ok(()),
        (
            Flags::Compare { left, right, width },
            FlagState::Compare {
                left: actual_left,
                right: actual_right,
                width: actual_width,
            },
        ) if width == actual_width
            && same_width(left, actual_left)
            && same_width(right, actual_right) =>
        {
            push(vec![left._eq(actual_left), right._eq(actual_right)]);
            Ok(())
        }
        (
            Flags::Arithmetic {
                value,
                carry,
                overflow,
                width,
            },
            FlagState::Arithmetic {
                value: actual_value,
                carry: actual_carry,
                overflow: actual_overflow,
                width: actual_width,
            },
        ) if width == actual_width && same_width(value, actual_value) => {
            push(vec![
                value._eq(actual_value),
                carry._eq(actual_carry),
                overflow._eq(actual_overflow),
            ]);
            Ok(())
        }
        (
            Flags::Result { value, width },
            FlagState::Result {
                value: actual_value,
                width: actual_width,
            },
        )
        | (
            Flags::ZeroFlagResult { value, width },
            FlagState::ZeroFlagResult {
                value: actual_value,
                width: actual_width,
            },
        ) if width == actual_width && same_width(value, actual_value) => {
            push(vec![value._eq(actual_value)]);
            Ok(())
        }
        (
            Flags::IncDecResult {
                value,
                overflow,
                width,
            },
            FlagState::IncDecResult {
                value: actual_value,
                overflow: actual_overflow,
                width: actual_width,
            },
        ) if width == actual_width && same_width(value, actual_value) => {
            push(vec![value._eq(actual_value), overflow._eq(actual_overflow)]);
            Ok(())
        }
        _ => Err(label()),
    }
}

/// The displacement follows a one-byte (`jmp`) or two-byte (`jcc`) opcode.
fn is_relocated_jump(instruction: &Instruction, call_targets: &BTreeMap<u64, CallTarget>) -> bool {
    instruction.mnemonic.starts_with('j')
        && (1..=2).any(|opcode| {
            instruction
                .offset
                .checked_add(opcode)
                .is_some_and(|offset| call_targets.contains_key(&offset))
        })
}

#[path = "machine_tv_independent_boundary_semantics.rs"]
mod boundary;

#[path = "machine_tv_profile_derivation.rs"]
mod profile_derivation;

#[path = "machine_tv_hardware_observation.rs"]
mod hardware_observation;

pub use hardware_observation::{
    HardwareReplay, HardwareReplayMismatch, HardwareState, HardwareStepObservation,
    HARDWARE_REGISTERS,
};

pub use profile_derivation::{
    judge_observed_profile_extension, observed_profile_families, ObservedProfileJudgment,
    ProfileInstructionFamily, StepRelation,
};

#[cfg(test)]
#[path = "machine_tv_independent_semantics_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "machine_tv_hardware_observation_tests.rs"]
mod hardware_observation_tests;

#[cfg(test)]
mod exact_step_tests {
    use super::*;

    fn checked(
        offset: u64,
        mnemonic: &str,
        operands: &str,
        family: IndependentSemanticsFamily,
    ) -> IndependentSemanticsCheckedInstruction {
        IndependentSemanticsCheckedInstruction {
            offset,
            mnemonic: mnemonic.to_owned(),
            operands: operands.to_owned(),
            family,
        }
    }

    fn unchecked(offset: u64, reason: &'static str) -> IndependentSemanticsUncheckedInstruction {
        IndependentSemanticsUncheckedInstruction {
            offset,
            mnemonic: "addq".to_owned(),
            operands: String::new(),
            reason,
        }
    }

    #[test]
    fn all_supported_checked_steps_are_exact_without_claiming_other_evidence() {
        let view = IndependentSemanticsReport {
            checked: vec![
                checked(
                    0,
                    "addq",
                    "$-1, %rax",
                    IndependentSemanticsFamily::IntegerAlu,
                ),
                checked(4, "cmpq", "%rdx, %rax", IndependentSemanticsFamily::Flags),
                checked(8, "testb", "$1, %al", IndependentSemanticsFamily::Flags),
                checked(12, "negq", "%rax", IndependentSemanticsFamily::IntegerAlu),
            ],
            ..Default::default()
        }
        .exact_step_observation();
        assert_eq!((view.exact_steps, view.unsupported_steps), (4, 0));
        assert!(view.is_exact);
        assert_eq!(view.profile.target_profile, "x86_64_finite_simple_v2");
        assert_eq!(
            view.profile.observation_granularity,
            "symbolic_registers_modeled_flags_frame_slots_and_step_location"
        );
        assert_eq!(
            (view.replay.status, view.replay.steps),
            ("not_performed", 0)
        );
        assert_eq!(
            (view.reachability.status, view.reachability.steps),
            ("not_performed", 0)
        );
        assert_eq!(view.hardware_observation, "not_observed");
    }

    #[test]
    fn checked_steps_outside_the_slice_and_unchecked_steps_are_unsupported() {
        let view = IndependentSemanticsReport {
            checked: vec![checked(0, "retq", "", IndependentSemanticsFamily::Return)],
            unchecked: vec![unchecked(4, "solver_unknown")],
            ..Default::default()
        }
        .exact_step_observation();
        assert_eq!((view.exact_steps, view.unsupported_steps), (0, 2));
        assert!(!view.is_exact);
    }

    #[test]
    fn checked_branches_divides_and_memory_forms_are_outside_the_exact_slice() {
        use IndependentSemanticsFamily::{Flags, IntegerAlu};

        for (mnemonic, operands, family) in [
            ("je", "4", Flags),
            ("jne", "-4", Flags),
            ("jge", "4", Flags),
            ("idivq", "%rdi", IntegerAlu),
            ("divq", "8(%rdi)", IntegerAlu),
            ("addq", "8(%rdi,%rcx,4), %rax", IntegerAlu),
            ("addq", "%rax, 8(%rdi)", IntegerAlu),
            ("cmpq", "$0, (%rdi)", Flags),
            ("setne", "%al", Flags),
            ("addq", "", IntegerAlu),
        ] {
            let view = IndependentSemanticsReport {
                checked: vec![checked(0, mnemonic, operands, family)],
                ..Default::default()
            }
            .exact_step_observation();
            assert_eq!(
                (view.exact_steps, view.unsupported_steps, view.is_exact),
                (0, 1, false),
                "{mnemonic} {operands}"
            );
        }
    }

    #[test]
    fn mixed_results_count_each_offset_once_and_fail_closed() {
        let view = IndependentSemanticsReport {
            checked: vec![
                checked(
                    0,
                    "addq",
                    "$1, %rax",
                    IndependentSemanticsFamily::IntegerAlu,
                ),
                checked(
                    4,
                    "addq",
                    "$1, %rdi",
                    IndependentSemanticsFamily::IntegerAlu,
                ),
                checked(8, "cmpq", "$0, %rax", IndependentSemanticsFamily::Flags),
                checked(
                    16,
                    "leaq",
                    "(%rdi,%rcx), %rax",
                    IndependentSemanticsFamily::SibAddress,
                ),
            ],
            unchecked: vec![
                unchecked(4, "solver_unknown"),
                unchecked(12, "sret_missing_return_outside_f0"),
                unchecked(12, "sret_call_outside_f0"),
            ],
            mismatches: vec![
                IndependentSemanticsMismatch {
                    offset: 8,
                    mnemonic: "cmpq".to_owned(),
                    operands: String::new(),
                    family: IndependentSemanticsFamily::Flags,
                    observables: vec!["flags".to_owned()],
                },
                IndependentSemanticsMismatch {
                    offset: 20,
                    mnemonic: "addq".to_owned(),
                    operands: String::new(),
                    family: IndependentSemanticsFamily::IntegerAlu,
                    observables: vec!["register %rax".to_owned()],
                },
            ],
            ..Default::default()
        }
        .exact_step_observation();
        assert_eq!((view.exact_steps, view.unsupported_steps), (1, 5));
        assert!(!view.is_exact);
    }

    #[test]
    fn empty_report_is_not_exact() {
        let view = IndependentSemanticsReport::default().exact_step_observation();
        assert_eq!((view.exact_steps, view.unsupported_steps), (0, 0));
        assert!(!view.is_exact);
    }

    fn conformance_profiles() -> (ProfileDescriptor, ProfileDescriptor) {
        let narrow = ProfileDescriptor {
            profile: ExactSemanticsProfile {
                target_profile: "x86_64_finite_simple_v2",
                observation_granularity:
                    "symbolic_registers_modeled_flags_frame_slots_and_step_location",
            },
            nondet_width: ProfileNondetWidth::Deterministic,
            premise_evidence: ProfileEvidenceLevel::Proven,
        };
        let wide = ProfileDescriptor {
            profile: ExactSemanticsProfile {
                target_profile: "x86_64_finite_extended_v1",
                ..narrow.profile
            },
            nondet_width: ProfileNondetWidth::Unbounded,
            ..narrow
        };
        (narrow, wide)
    }

    #[test]
    fn inclusion_and_closure_establish_equivalence_on_narrow_programs() {
        let (narrow, wide) = conformance_profiles();
        let result = evaluate_profile_conformance(narrow, wide, true, true, true);
        assert_eq!((result.narrow, result.wide), (narrow, wide));
        assert!(result.side_conditions.inclusion_holds());
        assert!(result.side_conditions.subset_sufficiency_holds());
        assert_eq!(
            result.claim,
            ProfileTransferClaim::SubsetSufficientEquivalenceOnNarrow
        );
        assert!(result.missing_side_conditions.is_empty());
    }

    #[test]
    fn inclusion_without_closure_is_not_equivalence() {
        let (narrow, wide) = conformance_profiles();
        let result = evaluate_profile_conformance(narrow, wide, true, true, false);
        assert!(result.side_conditions.inclusion_holds());
        assert!(!result.side_conditions.subset_sufficiency_holds());
        assert_eq!(result.claim, ProfileTransferClaim::InclusionOnly);
        assert_eq!(result.missing_side_conditions, ["narrow_closed"]);
    }

    #[test]
    fn closure_without_step_preservation_is_not_equivalence() {
        let (narrow, wide) = conformance_profiles();
        let result = evaluate_profile_conformance(narrow, wide, true, false, true);
        assert!(!result.side_conditions.inclusion_holds());
        assert!(result.side_conditions.subset_sufficiency_holds());
        assert_eq!(result.claim, ProfileTransferClaim::ClosureOnly);
        assert_eq!(result.missing_side_conditions, ["step_preserving"]);
    }

    #[test]
    fn premise_evidence_order_disallows_inflation() {
        use ProfileEvidenceLevel::{Assumed, Checked, Proven, Unverified};

        let levels = [Unverified, Assumed, Checked, Proven];
        for (a_rank, a) in levels.into_iter().enumerate() {
            for (b_rank, b) in levels.into_iter().enumerate() {
                assert_eq!(a.le(b), a_rank <= b_rank, "{a:?} <= {b:?}");
            }
        }

        let (mut narrow, mut wide) = conformance_profiles();
        narrow.premise_evidence = Checked;
        let result = evaluate_profile_conformance(narrow, wide, true, true, true);
        assert!(!result.side_conditions.premise_evidence_not_inflated);
        assert_eq!(result.claim, ProfileTransferClaim::ClosureOnly);
        assert_eq!(
            result.missing_side_conditions,
            ["premise_evidence_not_inflated"]
        );

        wide.premise_evidence = Assumed;
        let result = evaluate_profile_conformance(narrow, wide, true, true, false);
        assert!(result.side_conditions.premise_evidence_not_inflated);
        assert_eq!(result.claim, ProfileTransferClaim::InclusionOnly);
    }

    #[test]
    fn nondeterminism_width_compares_successor_bounds() {
        use ProfileNondetWidth::{Bounded, Deterministic, Unbounded};

        let widths = [
            (Bounded(0), Some(0)),
            (Deterministic, Some(1)),
            (Bounded(1), Some(1)),
            (Bounded(2), Some(2)),
            (Bounded(usize::MAX), Some(usize::MAX)),
            (Unbounded, None),
        ];
        for (a, a_bound) in widths {
            for (b, b_bound) in widths {
                let expected = b_bound.is_none() || a_bound.is_some_and(|a| Some(a) <= b_bound);
                assert_eq!(a.le(b), expected, "{a:?} <= {b:?}");
            }
        }

        let (mut narrow, mut wide) = conformance_profiles();
        narrow.nondet_width = Unbounded;
        wide.nondet_width = Deterministic;
        let result = evaluate_profile_conformance(narrow, wide, true, true, true);
        assert!(!result.side_conditions.nondet_width_monotonic);
        assert_eq!(result.claim, ProfileTransferClaim::ClosureOnly);
        assert_eq!(result.missing_side_conditions, ["nondet_width_monotonic"]);
    }

    #[test]
    fn observation_mismatch_or_scope_violation_blocks_inclusion() {
        let (narrow, mut wide) = conformance_profiles();
        let result = evaluate_profile_conformance(narrow, wide, false, true, true);
        assert_eq!(result.claim, ProfileTransferClaim::ClosureOnly);
        assert_eq!(result.missing_side_conditions, ["scope_subset"]);

        wide.profile.observation_granularity = "symbolic_registers_only";
        let result = evaluate_profile_conformance(narrow, wide, true, true, true);
        assert!(!result.side_conditions.observation_agrees);
        assert_eq!(result.claim, ProfileTransferClaim::ClosureOnly);
        assert_eq!(result.missing_side_conditions, ["observation_agrees"]);
    }

    #[test]
    fn no_transfer_claim_lists_all_missing_conditions() {
        let (mut narrow, mut wide) = conformance_profiles();
        narrow.nondet_width = ProfileNondetWidth::Unbounded;
        narrow.premise_evidence = ProfileEvidenceLevel::Unverified;
        wide.nondet_width = ProfileNondetWidth::Deterministic;
        wide.profile.observation_granularity = "symbolic_registers_only";
        let result = evaluate_profile_conformance(narrow, wide, false, false, false);
        assert_eq!(result.claim, ProfileTransferClaim::NotEstablished);
        assert_eq!(
            result.missing_side_conditions,
            [
                "scope_subset",
                "step_preserving",
                "observation_agrees",
                "nondet_width_monotonic",
                "premise_evidence_not_inflated",
                "narrow_closed",
            ]
        );
    }

    #[test]
    fn narrow_alu_observation_matches_the_conformance_fixture() {
        use IndependentSemanticsFamily::{Flags, IntegerAlu};

        let view = IndependentSemanticsReport {
            checked: vec![
                checked(0, "addq", "$1, %rax", IntegerAlu),
                checked(4, "subq", "%rdx, %rax", IntegerAlu),
                checked(8, "cmpq", "$0, %rax", Flags),
            ],
            ..Default::default()
        }
        .exact_step_observation();
        let (narrow, wide) = conformance_profiles();
        assert_eq!(view.profile, narrow.profile);
        assert_eq!((view.exact_steps, view.unsupported_steps), (3, 0));
        assert!(view.is_exact);

        let descriptor = ProfileDescriptor {
            profile: view.profile,
            ..narrow
        };
        let result = evaluate_profile_conformance(descriptor, wide, true, true, true);
        assert_eq!(
            result.claim,
            ProfileTransferClaim::SubsetSufficientEquivalenceOnNarrow
        );
        assert!(result.missing_side_conditions.is_empty());
    }

    fn report_of(
        steps: &[(&str, &str, StepRelation)],
        failed: &[(u64, &str, &str)],
    ) -> IndependentSemanticsReport {
        let mut report = IndependentSemanticsReport::default();
        for (index, (mnemonic, operands, relation)) in steps.iter().enumerate() {
            let offset = 4 * index as u64;
            report.checked.push(checked(
                offset,
                mnemonic,
                operands,
                IndependentSemanticsFamily::IntegerAlu,
            ));
            report.relations.insert(offset, *relation);
        }
        for (offset, mnemonic, operands) in failed {
            report
                .unchecked
                .push(IndependentSemanticsUncheckedInstruction {
                    offset: *offset,
                    mnemonic: (*mnemonic).to_owned(),
                    operands: (*operands).to_owned(),
                    reason: "test",
                });
        }
        report
    }

    #[test]
    fn instruction_families_are_classified_from_the_instruction() {
        use ProfileInstructionFamily::*;
        for (mnemonic, operands, family) in [
            ("addq", "%rsi, %rax", FiniteAlu),
            ("cmpq", "%rsi, %rax", FiniteAlu),
            ("leaq", "(%rdi,%rsi), %rax", FiniteAlu),
            ("cmovlq", "%rsi, %rax", FiniteAlu),
            ("sete", "%al", FiniteAlu),
            ("idivq", "%rsi", FiniteAlu),
            ("idivq", "8(%rsp)", MemoryAccess),
            ("movq", "(%rdi,%rsi,8), %rax", MemoryAccess),
            ("movq", "%rax, 8(%rsp)", MemoryAccess),
            ("pushq", "%rbx", MemoryAccess),
            ("popq", "%rbx", MemoryAccess),
            ("jmp", "8", Branch),
            ("je", "8", Branch),
            ("callq", "0", CallBoundary),
            ("retq", "", CallBoundary),
            ("ud2", "", Other),
        ] {
            let report = report_of(&[(mnemonic, operands, StepRelation::Exact)], &[]);
            assert_eq!(
                observed_profile_families(&report),
                BTreeSet::from([family]),
                "{mnemonic} {operands}"
            );
        }
    }

    #[test]
    fn judgments_follow_the_relation_of_every_family() {
        use ProfileEvidenceLevel::{Assumed, Checked, Unverified};
        use ProfileNondetWidth::{Deterministic, Unbounded};
        use ProfileTransferClaim::{InclusionOnly, SubsetSufficientEquivalenceOnNarrow};
        for (mnemonic, operands) in [
            ("addq", "%rsi, %rax"),
            ("movq", "(%rdi), %rax"),
            ("jne", "8"),
            ("callq", "0"),
        ] {
            for (relation, width, evidence, claim) in [
                (
                    StepRelation::Exact,
                    Deterministic,
                    Checked,
                    SubsetSufficientEquivalenceOnNarrow,
                ),
                (StepRelation::Partial, Deterministic, Checked, InclusionOnly),
                (StepRelation::Open, Unbounded, Assumed, InclusionOnly),
            ] {
                let report = report_of(&[(mnemonic, operands, relation)], &[]);
                let families = observed_profile_families(&report);
                let judgment = judge_observed_profile_extension(&report, &families, &families);
                let conformance = judgment.conformance;
                assert_eq!(conformance.claim, claim, "{mnemonic} {relation:?}");
                assert_eq!(conformance.narrow.nondet_width, width);
                assert_eq!(conformance.narrow.premise_evidence, evidence);
                assert_eq!(judgment.narrow_instructions, 1);
                assert!(judgment.program_in_narrow_scope);
            }
            // An unchecked record overrides an agreement at the same offset.
            let report = report_of(
                &[(mnemonic, operands, StepRelation::Exact)],
                &[(0, mnemonic, operands)],
            );
            let families = observed_profile_families(&report);
            let conformance =
                judge_observed_profile_extension(&report, &families, &families).conformance;
            assert_eq!(conformance.claim, ProfileTransferClaim::NotEstablished);
            assert_eq!(conformance.narrow.premise_evidence, Unverified);
        }
    }

    #[test]
    fn extension_weakens_the_wide_promise_without_changing_the_narrow_one() {
        let report = report_of(
            &[
                ("addq", "%rsi, %rax", StepRelation::Exact),
                ("callq", "0", StepRelation::Open),
            ],
            &[(8, "movq", "%rax, (%rdi)")],
        );
        let alu = BTreeSet::from([ProfileInstructionFamily::FiniteAlu]);
        let mut with_call = alu.clone();
        with_call.insert(ProfileInstructionFamily::CallBoundary);
        let all = observed_profile_families(&report);

        for (wide, width, evidence) in [
            (
                &alu,
                ProfileNondetWidth::Deterministic,
                ProfileEvidenceLevel::Checked,
            ),
            (
                &with_call,
                ProfileNondetWidth::Unbounded,
                ProfileEvidenceLevel::Assumed,
            ),
            (
                &all,
                ProfileNondetWidth::Unbounded,
                ProfileEvidenceLevel::Unverified,
            ),
        ] {
            let judgment = judge_observed_profile_extension(&report, &alu, wide);
            let conformance = judgment.conformance;
            assert_eq!(
                conformance.claim,
                ProfileTransferClaim::SubsetSufficientEquivalenceOnNarrow
            );
            assert_eq!(conformance.wide.nondet_width, width);
            assert_eq!(conformance.wide.premise_evidence, evidence);
            assert_eq!(
                conformance.narrow.nondet_width,
                ProfileNondetWidth::Deterministic
            );
            assert!(!judgment.program_in_narrow_scope);
        }

        // The reverse direction is not an inclusion.
        let reversed = judge_observed_profile_extension(&report, &with_call, &alu).conformance;
        assert!(!reversed.side_conditions.scope_subset);
        assert!(!reversed.side_conditions.nondet_width_monotonic);
        assert_eq!(reversed.claim, ProfileTransferClaim::NotEstablished);
    }

    #[test]
    fn empty_scopes_and_missing_relations_establish_nothing() {
        let branch = BTreeSet::from([ProfileInstructionFamily::Branch]);
        let mut unrelated = report_of(&[("addq", "%rsi, %rax", StepRelation::Exact)], &[]);
        for (narrow, report) in [
            (&BTreeSet::new(), &unrelated),
            (&branch, &unrelated),
            (&branch, &IndependentSemanticsReport::default()),
        ] {
            let judgment = judge_observed_profile_extension(report, narrow, narrow);
            assert_eq!(judgment.narrow_instructions, 0);
            assert_eq!(
                judgment.conformance.claim,
                ProfileTransferClaim::NotEstablished
            );
            assert_eq!(
                judgment.conformance.narrow.premise_evidence,
                ProfileEvidenceLevel::Unverified
            );
        }
        unrelated.relations.clear();
        let families = observed_profile_families(&unrelated);
        assert_eq!(
            judge_observed_profile_extension(&unrelated, &families, &families)
                .conformance
                .claim,
            ProfileTransferClaim::NotEstablished
        );
    }
}
