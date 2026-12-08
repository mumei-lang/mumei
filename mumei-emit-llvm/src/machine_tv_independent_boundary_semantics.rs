//! Stage 3 frame, call-boundary and return-boundary double-check.
//!
//! These forms only have a meaning relative to the real stack layout, so the
//! whole function is lifted once (in a fresh Z3 context, with the real
//! source model and relocation targets) and the lifter state before and
//! after every frame or call instruction is recorded. The reference computes
//! the expected after-state from the before-state using the x86-64 and SysV
//! definitions written here: `push`/`pop` move a qword across `rsp`,
//! `add`/`sub $imm, %rsp` are plain 64-bit arithmetic, an `N(%rsp)` slot is
//! the qword at entry offset `rsp_offset + N`, a call preserves `rbx`, `rbp`,
//! `r12`–`r15` and `rsp`, clobbers the flags and every other argument
//! register, and a return requires the callee-saved registers and `rsp` to
//! hold their entry values. Only lifter state is read, never lifter helpers.
//!
//! The reference treats slots below a released `rsp` as dead, so a lifter
//! that keeps them is reported. Call results (`rax`/`rdx`/`rcx`, `xmm0`/
//! `xmm1`) are bound to the source call site by Machine-TV itself and are
//! not re-derived here; caller memory is never written in this profile, so
//! input memory must be unchanged across every frame and call instruction.

use super::{
    compare_flags, decide, lift_inner, FlagState, IndependentBoundaryInput, Instruction,
    LiftObserver, MachineState, Op, Operand, Reference, Verdict, ESCALATED_RESOURCE_LIMIT,
    ESCALATED_TIMEOUT_MS, GPR64, RDI, RSI, RSP,
};
use std::collections::BTreeMap;
use z3::{
    ast::{Ast, Bool, BV},
    Config, Context, SatResult, Solver,
};
use z3_sys::DeclKind;

/// SysV callee-saved general registers: `rbx`, `rbp`, `r12`–`r15`.
const CALLEE_SAVED: [usize; 6] = [3, 5, 12, 13, 14, 15];
/// Caller-saved registers that never carry a call result: `rsi`, `rdi`,
/// `r8`–`r11`. (`rax`, `rdx` and `rcx` may hold result leaves.)
const CALLER_SAVED_NON_RESULT: [usize; 6] = [RSI, RDI, 8, 9, 10, 11];
/// XMM registers that never carry a call result (`xmm0`/`xmm1` may).
const XMM_CALLER_SAVED_NON_RESULT: std::ops::Range<usize> = 2..16;

pub(super) type BoundaryTamper<'a> =
    &'a dyn for<'ctx> Fn(&Instruction, &MachineState<'ctx>, &mut MachineState<'ctx>);

struct TraceObserver<'ctx> {
    seeds: Vec<BV<'ctx>>,
    steps: Vec<(usize, MachineState<'ctx>)>,
}

impl<'ctx> LiftObserver<'ctx> for TraceObserver<'ctx> {
    fn seed_registers(
        &self,
        registers: &mut [BV<'ctx>],
        _xmm: &mut [BV<'ctx>],
        _context: &'ctx Context,
    ) {
        for (register, seed) in registers.iter_mut().zip(&self.seeds) {
            *register = seed.clone();
        }
    }

    fn observe(&mut self, index: usize, state: &MachineState<'ctx>) {
        self.steps.push((index, state.clone()));
    }
}

/// One verdict per entry of `forms` (frame and call forms, plus `retq`).
pub(super) fn check_boundaries(
    instructions: &[Instruction],
    function_size: u64,
    forms: &BTreeMap<usize, Op>,
    input: Option<&IndependentBoundaryInput<'_>>,
    tamper: Option<BoundaryTamper<'_>>,
) -> BTreeMap<usize, Verdict> {
    let all = |reason: &'static str| {
        forms
            .keys()
            .map(|index| (*index, Verdict::Unchecked(reason)))
            .collect::<BTreeMap<_, _>>()
    };
    let Some(input) = input else {
        return all("boundary_model_unavailable");
    };
    let mut config = Config::new();
    config.set_timeout_msec(u64::from(ESCALATED_TIMEOUT_MS));
    config.set_param_value("rlimit", &ESCALATED_RESOURCE_LIMIT.to_string());
    let context = Context::new(&config);
    let Some(model) = (input.model)(&context) else {
        return all("boundary_model_unavailable");
    };
    // Indexed `%rsp` operands switch frame slots to a bounded region model
    // the reference does not describe.
    let indexed_frame = instructions
        .iter()
        .any(|instruction| instruction.operands.contains("(%rsp,"));
    let mut observer = TraceObserver {
        seeds: (0..16)
            .map(|index| {
                BV::fresh_const(
                    &context,
                    &format!("independent_boundary_entry_{}", GPR64[index]),
                    64,
                )
            })
            .collect(),
        steps: Vec::new(),
    };
    if lift_inner(
        instructions,
        function_size,
        &model,
        input.call_targets,
        &context,
        Some(&mut observer),
    )
    .is_err()
    {
        return all("lifter_rejected_function");
    }
    let seeds = observer.seeds;
    let steps = observer.steps;
    let mut collected = BTreeMap::<usize, Vec<Verdict>>::new();
    for (position, (index, before)) in steps.iter().enumerate() {
        let Some(op) = forms.get(index) else {
            continue;
        };
        let instruction = &instructions[*index];
        let verdict = if matches!(op, Op::Ret) {
            let mut state = before.clone();
            if let Some(tamper) = tamper {
                tamper(instruction, before, &mut state);
            }
            return_boundary(&context, &seeds, &state)
        } else if indexed_frame && matches!(op, Op::FrameStore { .. } | Op::FrameLoad { .. }) {
            Verdict::Unchecked("indexed_frame_outside_reference")
        } else {
            // The lifter observes each state before lifting it, so the
            // next observation is this path's after-state exactly when it
            // is at the following instruction with this visit counted.
            let paired = steps.get(position + 1).filter(|(next_index, after)| {
                *next_index == index + 1
                    && after.instruction_visits.get(*index).copied()
                        == before
                            .instruction_visits
                            .get(*index)
                            .map(|visits| visits + 1)
                    && after.path_conditions.len() == before.path_conditions.len()
            });
            match paired {
                // A visit whose after-state was not observed is reported,
                // never skipped.
                None => Verdict::Unchecked("unpaired_lifted_state"),
                Some((_, after)) => {
                    let mut after = after.clone();
                    if let Some(tamper) = tamper {
                        tamper(instruction, before, &mut after);
                    }
                    if matches!(op, Op::Call) {
                        call_boundary(&context, before, &after)
                    } else {
                        frame_step(&context, &seeds, *op, before, &after)
                    }
                }
            }
        };
        collected.entry(*index).or_default().push(verdict);
    }
    forms
        .keys()
        .map(|index| {
            let verdicts = collected.remove(index).unwrap_or_default();
            (*index, combine(verdicts))
        })
        .collect()
}

/// Every lifted visit must agree; any disagreement wins, then any
/// unchecked visit, and an instruction no lifted path reached is unchecked.
fn combine(verdicts: Vec<Verdict>) -> Verdict {
    if verdicts.is_empty() {
        return Verdict::Unchecked("unreached_in_lifted_paths");
    }
    let mut labels = Vec::new();
    let mut unchecked = None;
    for verdict in verdicts {
        match verdict {
            Verdict::Agree => (),
            Verdict::Disagree(observables) => {
                for label in observables {
                    if !labels.contains(&label) {
                        labels.push(label);
                    }
                }
            }
            Verdict::Unchecked(reason) => {
                unchecked.get_or_insert(reason);
            }
        }
    }
    if !labels.is_empty() {
        Verdict::Disagree(labels)
    } else if let Some(reason) = unchecked {
        Verdict::Unchecked(reason)
    } else {
        Verdict::Agree
    }
}

fn offset_term<'ctx>(context: &'ctx Context, offset: i64) -> BV<'ctx> {
    BV::from_i64(context, offset, 64)
}

/// Stack slots keyed by entry-relative offset; `None` if an offset repeats.
fn slots<'ctx>(state: &MachineState<'ctx>) -> Option<BTreeMap<i64, BV<'ctx>>> {
    let mut slots = BTreeMap::new();
    for (offset, value) in &state.stack {
        if slots.insert(*offset, value.clone()).is_some() {
            return None;
        }
    }
    Some(slots)
}

fn compare_slots<'ctx>(
    context: &'ctx Context,
    expected: &BTreeMap<i64, BV<'ctx>>,
    actual: &MachineState<'ctx>,
    observables: &mut Vec<(String, Bool<'ctx>)>,
) {
    let Some(actual) = slots(actual) else {
        observables.push(("stack".to_owned(), Bool::from_bool(context, false)));
        return;
    };
    let same_offsets = expected.keys().eq(actual.keys());
    observables.push(("stack".to_owned(), Bool::from_bool(context, same_offsets)));
    for (offset, value) in expected {
        if let Some(actual) = actual.get(offset) {
            let equal = if actual.get_size() == value.get_size() {
                actual._eq(value)
            } else {
                Bool::from_bool(context, false)
            };
            observables.push((format!("stack slot {offset}"), equal));
        }
    }
}

fn registers_equal<'ctx>(
    context: &'ctx Context,
    label: &str,
    actual: &BV<'ctx>,
    expected: &BV<'ctx>,
) -> (String, Bool<'ctx>) {
    let equal = if actual.get_size() == expected.get_size() {
        actual._eq(expected)
    } else {
        Bool::from_bool(context, false)
    };
    (label.to_owned(), equal)
}

/// The flag record is unchanged: same shape, equal components.
fn same_flags<'ctx>(
    context: &'ctx Context,
    before: &FlagState<'ctx>,
    after: &FlagState<'ctx>,
) -> Bool<'ctx> {
    let eq = |left: &BV<'ctx>, right: &BV<'ctx>| {
        if left.get_size() == right.get_size() {
            left._eq(right)
        } else {
            Bool::from_bool(context, false)
        }
    };
    let all =
        |equalities: &[Bool<'ctx>]| Bool::and(context, &equalities.iter().collect::<Vec<_>>());
    match (before, after) {
        (FlagState::Unknown, FlagState::Unknown) => Bool::from_bool(context, true),
        (
            FlagState::Compare { left, right, width },
            FlagState::Compare {
                left: other_left,
                right: other_right,
                width: other_width,
            },
        ) if width == other_width => all(&[eq(left, other_left), eq(right, other_right)]),
        (
            FlagState::Arithmetic {
                value,
                carry,
                overflow,
                width,
            },
            FlagState::Arithmetic {
                value: other_value,
                carry: other_carry,
                overflow: other_overflow,
                width: other_width,
            },
        ) if width == other_width => all(&[
            eq(value, other_value),
            carry._eq(other_carry),
            overflow._eq(other_overflow),
        ]),
        (
            FlagState::FloatCompare { left, right },
            FlagState::FloatCompare {
                left: other_left,
                right: other_right,
            },
        ) => all(&[eq(left, other_left), eq(right, other_right)]),
        (
            FlagState::Result { value, width },
            FlagState::Result {
                value: other_value,
                width: other_width,
            },
        )
        | (
            FlagState::ZeroFlagResult { value, width },
            FlagState::ZeroFlagResult {
                value: other_value,
                width: other_width,
            },
        ) if width == other_width => eq(value, other_value),
        (
            FlagState::IncDecResult {
                value,
                overflow,
                width,
            },
            FlagState::IncDecResult {
                value: other_value,
                overflow: other_overflow,
                width: other_width,
            },
        ) if width == other_width => all(&[eq(value, other_value), overflow._eq(other_overflow)]),
        _ => Bool::from_bool(context, false),
    }
}

/// Observables every frame and call instruction leaves alone: caller
/// memory, the array store and the path condition.
fn untouched_memory<'ctx>(
    context: &'ctx Context,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
    observables: &mut Vec<(String, Bool<'ctx>)>,
) {
    observables.push((
        "input_memory".to_owned(),
        after.input_memory._eq(&before.input_memory),
    ));
    let array_store = match (&before.array_store, &after.array_store) {
        (Some(before), Some(after)) => after._eq(before),
        (None, None) => Bool::from_bool(context, true),
        _ => Bool::from_bool(context, false),
    };
    observables.push(("array_store".to_owned(), array_store));
    for (position, (before, after)) in before
        .path_conditions
        .iter()
        .zip(&after.path_conditions)
        .enumerate()
    {
        observables.push((format!("path_condition {position}"), after._eq(before)));
    }
}

/// A fresh uninterpreted qword: a bare constant that no entry seed,
/// register or stack slot of the before-state already holds.
fn unknown_word<'ctx>(value: &BV<'ctx>, seeds: &[BV<'ctx>], before: &MachineState<'ctx>) -> bool {
    let declaration = value.decl();
    declaration.arity() == 0
        && declaration.kind() == DeclKind::UNINTERPRETED
        && seeds
            .iter()
            .chain(&before.registers)
            .chain(&before.xmm_registers)
            .chain(before.stack.iter().map(|(_, slot)| slot))
            .all(|known| known != value)
}

fn frame_step<'ctx>(
    context: &'ctx Context,
    seeds: &[BV<'ctx>],
    op: Op,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
) -> Verdict {
    if !before.rsp_is_known || before.rsp_offset % 8 != 0 {
        return Verdict::Unchecked("stack_pointer_outside_reference");
    }
    let Some(mut expected_slots) = slots(before) else {
        return Verdict::Unchecked("stack_layout_outside_reference");
    };
    let offset = before.rsp_offset;
    let mut registers = before.registers.clone();
    let mut frame_memory = before.frame_memory.clone();
    let mut flags = None;
    let value = |operand: Operand| match operand {
        Operand::Register { index, .. } => before.registers[index].clone(),
        Operand::Immediate(value) => BV::from_u64(context, value, 64),
        Operand::Memory(_) => unreachable!("frame sources are registers or immediates"),
    };
    let sret_buffers = !before.sret_call_buffers.is_empty();
    let delta = match op {
        Op::Push { source } => {
            expected_slots.insert(offset - 8, value(source));
            -8
        }
        Op::Pop { destination } => {
            registers[destination] = match expected_slots.get(&offset) {
                Some(popped) => popped.clone(),
                // SysV lets a callee overwrite its stack arguments, so a pop
                // releasing an outgoing argument word yields an unknown value.
                // A lifter that pins it to a known value is reported.
                None if before.outgoing_cleanup_slots.contains(&offset) => {
                    if unknown_word(&after.registers[destination], seeds, before) {
                        after.registers[destination].clone()
                    } else {
                        BV::fresh_const(context, "released_argument_word", 64)
                    }
                }
                None => return Verdict::Unchecked("pop_without_recorded_slot"),
            };
            8
        }
        Op::StackAdjust { amount, subtract } => {
            let reference = Reference {
                context,
                entry: &before.registers,
                input_memory: &before.input_memory,
                elements: None,
                array_pointer: usize::MAX,
            };
            flags = Some(reference.arithmetic(
                &before.registers[RSP],
                &BV::from_i64(context, amount, 64),
                &Bool::from_bool(context, false),
                subtract,
                64,
            ));
            if subtract {
                -amount
            } else {
                amount
            }
        }
        Op::FrameStore {
            displacement,
            source,
        } => {
            let slot = offset + displacement;
            if sret_buffers {
                return Verdict::Unchecked("sret_buffer_outside_reference");
            }
            if slot >= 0 {
                return Verdict::Unchecked("stack_argument_outside_reference");
            }
            if slot % 8 != 0 {
                return Verdict::Unchecked("frame_slot_outside_reference");
            }
            if offset == 0 {
                frame_memory = frame_memory.store(&offset_term(context, slot), &value(source));
            } else {
                expected_slots.insert(slot, value(source));
            }
            0
        }
        Op::FrameLoad {
            displacement,
            destination,
        } => {
            let slot = offset + displacement;
            if sret_buffers {
                return Verdict::Unchecked("sret_buffer_outside_reference");
            }
            if slot >= 0 {
                return Verdict::Unchecked("stack_argument_outside_reference");
            }
            registers[destination] = if offset == 0 {
                let Some(loaded) = frame_memory.select(&offset_term(context, slot)).as_bv() else {
                    return Verdict::Unchecked("frame_slot_outside_reference");
                };
                loaded
            } else {
                let Some(loaded) = expected_slots.get(&slot) else {
                    return Verdict::Unchecked("frame_slot_outside_reference");
                };
                loaded.clone()
            };
            0
        }
        _ => unreachable!("only frame forms reach the frame step"),
    };
    let next_offset = offset + delta;
    registers[RSP] = before.registers[RSP].bvadd(&BV::from_i64(context, delta, 64));
    if delta > 0 {
        expected_slots.retain(|slot, _| *slot >= next_offset);
    }
    let mut observables = vec![
        (
            "stack_pointer entry relation".to_owned(),
            before.registers[RSP]._eq(&seeds[RSP].bvadd(&offset_term(context, offset))),
        ),
        (
            "rsp_offset".to_owned(),
            Bool::and(
                context,
                &[
                    &Bool::from_bool(
                        context,
                        after.rsp_is_known && after.rsp_offset == next_offset,
                    ),
                    &after.registers[RSP]
                        ._eq(&seeds[RSP].bvadd(&offset_term(context, next_offset))),
                ],
            ),
        ),
    ];
    for (index, (actual, expected)) in after.registers.iter().zip(&registers).enumerate() {
        observables.push(registers_equal(
            context,
            &format!("register %{}", GPR64[index]),
            actual,
            expected,
        ));
    }
    for (index, (actual, expected)) in after
        .xmm_registers
        .iter()
        .zip(&before.xmm_registers)
        .enumerate()
    {
        observables.push(registers_equal(
            context,
            &format!("register %xmm{index}"),
            actual,
            expected,
        ));
    }
    compare_slots(context, &expected_slots, after, &mut observables);
    observables.push((
        "red_zone_frame_memory".to_owned(),
        after.frame_memory._eq(&frame_memory),
    ));
    untouched_memory(context, before, after, &mut observables);
    match flags {
        Some(flags) => {
            if let Err(label) = compare_flags(context, Some(&flags), &after.flags, &mut observables)
            {
                return Verdict::Disagree(vec![label]);
            }
        }
        None => observables.push((
            "flags".to_owned(),
            same_flags(context, &before.flags, &after.flags),
        )),
    }
    decide(context, &observables)
}

fn call_boundary<'ctx>(
    context: &'ctx Context,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
) -> Verdict {
    if !before.sret_call_buffers.is_empty() || !after.sret_call_buffers.is_empty() {
        return Verdict::Unchecked("sret_call_outside_reference");
    }
    let Some(before_slots) = slots(before) else {
        return Verdict::Unchecked("stack_layout_outside_reference");
    };
    let mut observables = Vec::new();
    for register in CALLEE_SAVED {
        observables.push(registers_equal(
            context,
            &format!("callee_saved %{}", GPR64[register]),
            &after.registers[register],
            &before.registers[register],
        ));
    }
    observables.push(registers_equal(
        context,
        "stack_pointer",
        &after.registers[RSP],
        &before.registers[RSP],
    ));
    observables.push((
        "rsp_offset".to_owned(),
        Bool::from_bool(
            context,
            after.rsp_is_known == before.rsp_is_known && after.rsp_offset == before.rsp_offset,
        ),
    ));
    observables.push((
        "flags".to_owned(),
        Bool::from_bool(context, matches!(after.flags, FlagState::Unknown)),
    ));
    // The callee may consume outgoing argument slots, so the lifter may
    // drop caller slots but must not invent or change one.
    match slots(after) {
        Some(after_slots) => {
            for (offset, value) in &after_slots {
                let label = format!("stack slot {offset}");
                match before_slots.get(offset) {
                    Some(previous) => {
                        observables.push(registers_equal(context, &label, value, previous))
                    }
                    None => observables.push((label, Bool::from_bool(context, false))),
                }
            }
        }
        None => observables.push(("stack".to_owned(), Bool::from_bool(context, false))),
    }
    untouched_memory(context, before, after, &mut observables);
    match decide(context, &observables) {
        Verdict::Agree => (),
        verdict => return verdict,
    }
    // Caller-saved registers that carry no result must not survive the
    // call: a lifter that kept the caller's value would let later code rely
    // on it.
    let solver = Solver::new(context);
    let mut retained = Vec::new();
    let general = CALLER_SAVED_NON_RESULT.iter().map(|register| {
        (
            format!("register %{} retained across call", GPR64[*register]),
            &after.registers[*register],
            &before.registers[*register],
        )
    });
    let xmm = XMM_CALLER_SAVED_NON_RESULT.map(|register| {
        (
            format!("register %xmm{register} retained across call"),
            &after.xmm_registers[register],
            &before.xmm_registers[register],
        )
    });
    for (label, actual, previous) in general.chain(xmm) {
        if actual.get_size() != previous.get_size() {
            continue;
        }
        solver.push();
        solver.assert(&actual._eq(previous).not());
        let result = solver.check();
        solver.pop(1);
        match result {
            SatResult::Sat => (),
            SatResult::Unsat => retained.push(label),
            SatResult::Unknown => return Verdict::Unchecked("solver_unknown"),
        }
    }
    if retained.is_empty() {
        Verdict::Agree
    } else {
        Verdict::Disagree(retained)
    }
}

fn return_boundary<'ctx>(
    context: &'ctx Context,
    seeds: &[BV<'ctx>],
    state: &MachineState<'ctx>,
) -> Verdict {
    let mut observables = Vec::new();
    for register in CALLEE_SAVED {
        observables.push(registers_equal(
            context,
            &format!("callee_saved %{}", GPR64[register]),
            &state.registers[register],
            &seeds[register],
        ));
    }
    observables.push(registers_equal(
        context,
        "stack_pointer",
        &state.registers[RSP],
        &seeds[RSP],
    ));
    observables.push((
        "rsp_offset".to_owned(),
        Bool::from_bool(context, state.rsp_is_known && state.rsp_offset == 0),
    ));
    observables.push((
        "stack".to_owned(),
        Bool::from_bool(context, state.stack.is_empty()),
    ));
    decide(context, &observables)
}
