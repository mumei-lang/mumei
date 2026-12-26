//! Replays register-level observations reported from a machine against the
//! independent reference.
//!
//! An observation is an input the reference did not choose: its pre-state
//! drives one reference step and the reported post-state must match. Nothing
//! here authenticates that a CPU produced the values, so agreement is reported
//! as `reported_*` and establishes neither reachability nor a proof. Frame
//! forms and `%rsp`-based `leaq` are not observable this way and are never
//! counted as observed.

use super::*;

/// Registers of an observation, by GPR index. `%rsp` is never observed.
pub const HARDWARE_REGISTERS: [(&str, usize); 15] = [
    ("rax", 0),
    ("rcx", 1),
    ("rdx", 2),
    ("rbx", 3),
    ("rbp", 5),
    ("rsi", 6),
    ("rdi", 7),
    ("r8", 8),
    ("r9", 9),
    ("r10", 10),
    ("r11", 11),
    ("r12", 12),
    ("r13", 13),
    ("r14", 14),
    ("r15", 15),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HardwareState {
    /// Indexed by GPR number; the `%rsp` entry is ignored.
    pub registers: [u64; 16],
    pub cf: bool,
    pub zf: bool,
    pub sf: bool,
    pub of: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwareStepObservation {
    pub offset: u64,
    pub instruction: String,
    pub before: HardwareState,
    pub after: HardwareState,
    /// Required for a conditional branch and rejected for every other form.
    pub branch_taken: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwareReplayMismatch {
    pub offset: u64,
    pub observables: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HardwareReplay {
    pub observations: usize,
    /// Distinct exact-step offsets with at least one observation.
    pub observed_offsets: BTreeSet<u64>,
    pub mismatches: Vec<HardwareReplayMismatch>,
}

impl HardwareReplay {
    pub fn apply(&self, view: &mut ExactStepObservationView) {
        if self.observations == 0 {
            return;
        }
        let mismatched = self
            .mismatches
            .iter()
            .map(|mismatch| mismatch.offset)
            .collect::<BTreeSet<_>>();
        view.hardware_observation = if !mismatched.is_empty() {
            "reported_mismatch"
        } else if self.observed_offsets.len() == view.exact_steps && view.unsupported_steps == 0 {
            "reported_agreement"
        } else {
            "reported_agreement_partial"
        };
        view.replay = ExactStepEvidence {
            status: if mismatched.is_empty() {
                "reference_replay_agreed"
            } else {
                "reference_replay_mismatch"
            },
            steps: self.observed_offsets.difference(&mismatched).count(),
        };
    }
}

fn observable_form(instruction: &IndependentSemanticsCheckedInstruction) -> Option<Form> {
    let layout = Layout {
        array: ArrayLayout::None,
        return_shape: ReturnShape::Unsupported,
    };
    let form = classify(
        &Instruction {
            offset: instruction.offset,
            mnemonic: instruction.mnemonic.clone(),
            operands: instruction.operands.clone(),
        },
        layout,
    )
    .ok()?;
    // `jmp` and frame forms leave nothing a register snapshot can observe, and
    // an address based on `%rsp` reads a value the snapshot does not carry.
    let unobservable = match form.op {
        Op::Jmp { .. } => true,
        Op::Address { address, .. } => address.base == Some(RSP),
        _ => form.family == IndependentSemanticsFamily::Frame,
    };
    (!unobservable).then_some(form)
}

impl IndependentSemanticsReport {
    fn observable_forms(&self) -> BTreeMap<u64, (String, Form)> {
        let view_steps = self.exact_step_offsets();
        self.checked
            .iter()
            .filter(|instruction| view_steps.contains(&instruction.offset))
            .filter_map(|instruction| {
                let text = if instruction.operands.is_empty() {
                    instruction.mnemonic.clone()
                } else {
                    format!("{} {}", instruction.mnemonic, instruction.operands)
                };
                observable_form(instruction).map(|form| (instruction.offset, (text, form)))
            })
            .collect()
    }

    /// Exact steps a register snapshot can observe, with their text.
    pub fn hardware_observable_steps(&self) -> BTreeMap<u64, String> {
        self.observable_forms()
            .into_iter()
            .map(|(offset, (text, _))| (offset, text))
            .collect()
    }

    /// Replay `observations` against the reference. An observation that does
    /// not name an observable exact step of this function is an error rather
    /// than ignored evidence.
    pub fn replay_hardware_observations(
        &self,
        observations: &[HardwareStepObservation],
    ) -> Result<HardwareReplay, &'static str> {
        let forms = self.observable_forms();
        let context = Context::new(&Config::new());
        let mut replay = HardwareReplay::default();
        for observation in observations {
            let (text, form) = forms
                .get(&observation.offset)
                .ok_or("hardware observation names a step that is not observable and exact")?;
            if *text != observation.instruction {
                return Err("hardware observation instruction differs from the object");
            }
            let observables = replay_step(&context, form.op, observation)?;
            replay.observations += 1;
            replay.observed_offsets.insert(observation.offset);
            if !observables.is_empty() {
                replay.mismatches.push(HardwareReplayMismatch {
                    offset: observation.offset,
                    observables,
                });
            }
        }
        Ok(replay)
    }
}

/// Names of the observed values that differ from one reference step.
fn replay_step(
    context: &Context,
    op: Op,
    observation: &HardwareStepObservation,
) -> Result<Vec<String>, &'static str> {
    const UNEVALUATED: &str = "hardware observation could not be replayed";
    let (before, after) = (&observation.before, &observation.after);
    if matches!(op, Op::Jcc { .. }) != observation.branch_taken.is_some() {
        return Err("hardware observation branch_taken does not match the instruction");
    }
    let bit = |value| Bool::from_bool(context, value);
    let flags = Flags::Bits {
        carry: bit(before.cf),
        zero: bit(before.zf),
        sign: bit(before.sf),
        overflow: bit(before.of),
    };
    let entry = before
        .registers
        .iter()
        .map(|value| BV::from_u64(context, *value, 64))
        .collect::<Vec<_>>();
    let input_memory = Array::fresh_const(
        context,
        "hardware_replay_memory",
        &z3::Sort::bitvector(context, 64),
        &z3::Sort::bitvector(context, 64),
    );
    let reference = Reference {
        context,
        entry: &entry,
        input_memory: &input_memory,
        elements: None,
        array_base_seed: None,
    };
    let truth = |value: Bool<'_>| value.simplify().as_bool().ok_or(UNEVALUATED);
    let mut differing = Vec::new();
    // `None` means the reference leaves that flag unmodeled.
    let mut expected_flags = [
        Some(before.cf),
        Some(before.zf),
        Some(before.sf),
        Some(before.of),
    ];
    let mut expected_registers = before.registers;
    if let Op::Jcc { condition, .. } = op {
        let taken = flags.condition(context, condition).ok_or(UNEVALUATED)?;
        if observation.branch_taken != Some(truth(taken)?) {
            differing.push("branch_taken".to_owned());
        }
    } else {
        let expected = reference.step(op, Some(&flags))?;
        for (slot, value) in expected_registers.iter_mut().zip(&expected.registers) {
            *slot = value.simplify().as_u64().ok_or(UNEVALUATED)?;
        }
        let zero =
            |value: &BV<'_>, width| truth(value._eq(&BV::from_u64(context, 0, width))).map(Some);
        let sign = |value: &BV<'_>, width| truth(sign_bit(context, value, width)).map(Some);
        expected_flags = match expected.flags {
            ExpectedFlags::Preserved => expected_flags,
            ExpectedFlags::Unmodeled => [None; 4],
            ExpectedFlags::Set(set) => {
                let set = match set {
                    Flags::Compare { left, right, width } => {
                        reference.arithmetic(&left, &right, &bit(false), true, width)
                    }
                    set => set,
                };
                match set {
                    Flags::Arithmetic {
                        value,
                        carry,
                        overflow,
                        width,
                    } => [
                        Some(truth(carry)?),
                        zero(&value, width)?,
                        sign(&value, width)?,
                        Some(truth(overflow)?),
                    ],
                    // Logic forms clear CF and OF, as `test_condition` assumes.
                    Flags::Result { value, width } => [
                        Some(false),
                        zero(&value, width)?,
                        sign(&value, width)?,
                        Some(false),
                    ],
                    Flags::ZeroFlagResult { value, width } => {
                        [None, zero(&value, width)?, None, None]
                    }
                    Flags::IncDecResult {
                        value,
                        overflow,
                        width,
                    } => [
                        None,
                        zero(&value, width)?,
                        sign(&value, width)?,
                        Some(truth(overflow)?),
                    ],
                    Flags::Unknown => [None; 4],
                    Flags::Compare { .. } | Flags::Bits { .. } => return Err(UNEVALUATED),
                }
            }
        };
    }
    for (name, index) in HARDWARE_REGISTERS {
        if after.registers[index] != expected_registers[index] {
            differing.push(format!("register %{name}"));
        }
    }
    for ((name, expected), actual) in ["cf", "zf", "sf", "of"]
        .into_iter()
        .zip(expected_flags)
        .zip([after.cf, after.zf, after.sf, after.of])
    {
        if expected.is_some_and(|expected| expected != actual) {
            differing.push(format!("flag {name}"));
        }
    }
    Ok(differing)
}
