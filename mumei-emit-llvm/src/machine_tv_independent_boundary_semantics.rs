//! Frame, call-boundary, division-boundary and return-boundary double-check.
//!
//! These forms only have a meaning relative to the real stack layout, so the
//! whole function is lifted once (in a fresh Z3 context, with the real
//! source model and relocation targets) and the lifter state before and
//! after every frame, call or division instruction is recorded. The reference computes
//! the expected after-state from the before-state using the x86-64 and SysV
//! definitions written here: `push`/`pop` move a qword across `rsp`,
//! `add`/`sub $imm, %rsp` are plain 64-bit arithmetic, an `N(%rsp)` slot is
//! the qword at entry offset `rsp_offset + N` (positive qword-aligned slots
//! are read-only incoming argument leaves under an independently recomputed
//! SysV spill layout), a call preserves `rbx`, `rbp`,
//! `r12`–`r15` and `rsp`, clobbers the flags and every other argument
//! register, and a return requires the callee-saved registers and `rsp` to
//! hold their entry values. Register `idivq`/`divl` update only the
//! architecturally defined quotient/remainder registers on the non-trapping
//! domain. Unsigned `divq` follows the same boundary with `rdx:rax` as an
//! unsigned 128-bit dividend. Signed and unsigned qword division also admit
//! read-only input-memory divisors in the same aligned SIB subset as explicit
//! input loads. Only lifter state is read, never lifter helpers.
//!
//! The reference treats slots below a released `rsp` as dead, so a lifter
//! that keeps them is reported. Direct scalar INTEGER calls independently
//! reconstruct the argument obligations and place the source result in
//! `rax`. Caller input memory is never written in this
//! profile; outside the pinned F0 result-object lane, caller-memory stores
//! remain prohibited, so input memory must be unchanged across every frame
//! and call instruction.

use super::{
    classify, compare_flags, decide, decide_with_assumptions, independent_sret_result_leaf_count,
    independent_stack_argument_leaves, lift_inner, CallTarget, FlagState, IndependentBoundaryInput,
    Instruction, Layout, LiftObserver, MachineState, Memory, Op, Operand, Reference, Verdict,
    ESCALATED_RESOURCE_LIMIT, ESCALATED_TIMEOUT_MS, GPR64, RDI, RSI, RSP,
};
use crate::translation_validation::{native_function_name, CANCEL_POLL_INTRINSIC};
use mumei_core::semantic_contract::{CallValueShape, PureI64Body};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use z3::{
    ast::{Ast, Bool, BV},
    Config, Context, SatResult, Solver,
};
use z3_sys::DeclKind;

/// SysV callee-saved general registers: `rbx`, `rbp`, `r12`–`r15`.
const CALLEE_SAVED: [usize; 6] = [3, 5, 12, 13, 14, 15];
/// SysV INTEGER argument registers in ABI order: rdi, rsi, rdx, rcx, r8, r9.
const INTEGER_ARGUMENTS: [usize; 6] = [RDI, RSI, 2, 1, 8, 9];
/// SysV volatile GPRs other than rax, the sole result register in this lane.
const CALLER_SAVED_NON_RESULT: [usize; 8] = [1, 2, 6, 7, 8, 9, 10, 11];

pub(super) type BoundaryTamper<'a> =
    &'a dyn for<'ctx> Fn(&Instruction, &MachineState<'ctx>, &mut MachineState<'ctx>);

struct TraceObserver<'ctx> {
    seeds: Vec<BV<'ctx>>,
    arguments: RefCell<Vec<BV<'ctx>>>,
    independent_spilled: Vec<(usize, bool)>,
    independent_stack_values: Vec<(bool, BV<'ctx>)>,
    stack_layout_matches: Cell<bool>,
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

    fn seed_stack_arguments(
        &self,
        spilled: &[(usize, bool)],
        arguments: &mut [BV<'ctx>],
        _context: &'ctx Context,
    ) {
        // The production lifter reports its spill layout, but the reference
        // trusts only its own recomputation. On agreement, replace the
        // production fresh constants with independent ABI seeds so a wrong
        // value mapping cannot pass unnoticed.
        let matches = spilled == self.independent_spilled.as_slice()
            && self
                .independent_spilled
                .iter()
                .all(|(input_index, _)| *input_index < arguments.len());
        self.stack_layout_matches.set(matches);
        if matches {
            for ((input_index, _), (_, value)) in self
                .independent_spilled
                .iter()
                .zip(&self.independent_stack_values)
            {
                arguments[*input_index] = value.clone();
            }
        }
        *self.arguments.borrow_mut() = arguments.to_vec();
    }

    fn observe(&mut self, index: usize, state: &MachineState<'ctx>) {
        self.steps.push((index, state.clone()));
    }
}

/// Independent path-local F0 result-object state. The keys are the lifted
/// path's branch-edge lineage; branch states extend that lineage, so the
/// longest stored prefix is the path's inherited state.
#[derive(Clone, Default)]
struct F0PathCoverage<'ctx> {
    writes: BTreeMap<usize, BV<'ctx>>,
    duplicate_write: bool,
    memory_read: bool,
}

type F0PathKey = Vec<(usize, usize, bool)>;

fn f0_path_key(state: &MachineState<'_>) -> F0PathKey {
    state.path_edges.clone()
}

fn f0_coverage_for<'ctx>(
    coverages: &BTreeMap<F0PathKey, F0PathCoverage<'ctx>>,
    key: &[(usize, usize, bool)],
) -> F0PathCoverage<'ctx> {
    for length in (0..=key.len()).rev() {
        if let Some(coverage) = coverages.get(&key[..length]) {
            return coverage.clone();
        }
    }
    F0PathCoverage::default()
}

fn f0_qword_leaf_count(model: &PureI64Body<'_>) -> Option<usize> {
    let leaf_count = independent_sret_result_leaf_count(model)?;
    (model.result_leaf_doubles.len() == leaf_count
        && model
            .result_leaf_doubles
            .iter()
            .all(|is_double| !*is_double))
    .then_some(leaf_count)
}

/// Encode one qword as its eight little-endian memory bytes, concatenated in
/// increasing address order. Exact-cover F0 has no partial or overlapping
/// accesses, so this byte-oriented transition is the complete memory effect
/// of one store.
pub(super) fn independent_qword_le_byte_encoding<'ctx>(value: &BV<'ctx>) -> BV<'ctx> {
    let mut result = value.extract(7, 0);
    for byte in 1..8u32 {
        result = result.concat(&value.extract(byte * 8 + 7, byte * 8));
    }
    result.simplify()
}

fn f0_memory_read_form(instruction: &Instruction, layout: Layout) -> bool {
    match classify(instruction, layout) {
        Ok(form) => matches!(
            form.op,
            Op::Load { .. }
                | Op::Division {
                    source: Operand::Memory(_),
                    ..
                }
        ),
        Err(_) => false,
    }
}

struct F0StoreInput<'a, 'ctx> {
    context: &'ctx Context,
    seeds: &'a [BV<'ctx>],
    model: &'a PureI64Body<'ctx>,
    arguments: &'a [BV<'ctx>],
    leaf_count: usize,
    has_call: bool,
}

fn f0_store_transition<'ctx>(
    input: F0StoreInput<'_, 'ctx>,
    op: Op,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
    coverage: &F0PathCoverage<'ctx>,
) -> (Verdict, Option<(usize, BV<'ctx>)>) {
    let F0StoreInput {
        context,
        seeds,
        model,
        arguments,
        leaf_count,
        has_call,
    } = input;
    let Op::SretStore { memory, source } = op else {
        unreachable!("classified by the caller")
    };
    if has_call {
        return (Verdict::Unchecked("sret_call_outside_f0"), None);
    }
    if memory.index.is_some()
        || memory.scale != 1
        || memory.displacement < 0
        || memory.displacement % 8 != 0
        || memory.displacement / 8 >= leaf_count as i64
    {
        return (Verdict::Unchecked("sret_store_shape_outside_f0"), None);
    }
    let leaf = usize::try_from(memory.displacement / 8).expect("validated nonnegative qword leaf");
    let assumptions = model_assumptions(model, arguments, before);
    let base_equal = before.registers[memory.base]._eq(&seeds[RDI]);
    if !assumptions_imply(context, &assumptions, &base_equal) {
        return (Verdict::Unchecked("sret_store_base_unproven"), None);
    }
    if coverage.writes.contains_key(&leaf) {
        return (Verdict::Unchecked("sret_duplicate_write_outside_f0"), None);
    }

    let independent_value = before.registers[source].clone();
    let byte_decoded_value = independent_qword_le_byte_encoding(&independent_value);
    let mut observables = Vec::new();
    for (index, (actual, expected)) in after.registers.iter().zip(&before.registers).enumerate() {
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
    observables.push((
        "flags".to_owned(),
        same_flags(context, &before.flags, &after.flags),
    ));
    observables.push((
        "rsp_offset".to_owned(),
        Bool::from_bool(
            context,
            after.rsp_is_known == before.rsp_is_known && after.rsp_offset == before.rsp_offset,
        ),
    ));
    let Some(before_slots) = slots(before) else {
        return (Verdict::Unchecked("stack_layout_outside_reference"), None);
    };
    compare_slots(context, &before_slots, after, &mut observables);
    observables.push((
        "red_zone_frame_memory".to_owned(),
        after.frame_memory._eq(&before.frame_memory),
    ));
    untouched_memory(context, before, after, &mut observables);
    observables.push((
        "input_memory_use".to_owned(),
        Bool::from_bool(context, after.used_input_memory == before.used_input_memory),
    ));
    observables.push((
        "frame_memory_use".to_owned(),
        Bool::from_bool(
            context,
            after.used_frame_memory == before.used_frame_memory
                && after.used_allocated_frame_memory == before.used_allocated_frame_memory,
        ),
    ));
    observables.push((
        "sret_store_count".to_owned(),
        Bool::from_bool(
            context,
            after.sret_stores.len() == before.sret_stores.len() + 1,
        ),
    ));
    for (position, ((before_offset, before_value), (after_offset, after_value))) in before
        .sret_stores
        .iter()
        .zip(&after.sret_stores)
        .enumerate()
    {
        observables.push((
            format!("prior sret_store {position} offset"),
            Bool::from_bool(context, before_offset == after_offset),
        ));
        observables.push(registers_equal(
            context,
            &format!("prior sret_store {position} value"),
            after_value,
            before_value,
        ));
    }
    if let Some((offset, value)) = after.sret_stores.last() {
        observables.push((
            "stored leaf displacement".to_owned(),
            Bool::from_bool(context, *offset == memory.displacement),
        ));
        let produced_byte_decoded = independent_qword_le_byte_encoding(value);
        observables.push(registers_equal(
            context,
            "stored leaf byte value",
            &produced_byte_decoded,
            &byte_decoded_value,
        ));
    } else {
        observables.push((
            "stored leaf byte value".to_owned(),
            Bool::from_bool(context, false),
        ));
    }
    (
        decide(context, &observables),
        Some((leaf, byte_decoded_value)),
    )
}

fn f0_return_boundary<'ctx>(
    context: &'ctx Context,
    seeds: &[BV<'ctx>],
    state: &MachineState<'ctx>,
    coverage: &F0PathCoverage<'ctx>,
    leaf_count: usize,
) -> Verdict {
    if coverage.memory_read {
        return Verdict::Unchecked("memory_input_or_result_read_outside_f0");
    }
    if coverage.duplicate_write {
        return Verdict::Unchecked("sret_duplicate_write_outside_f0");
    }
    if coverage.writes.len() != leaf_count
        || !(0..leaf_count).all(|leaf| coverage.writes.contains_key(&leaf))
    {
        return Verdict::Unchecked("sret_exact_coverage_outside_f0");
    }

    let mut observables = vec![registers_equal(
        context,
        "sret return pointer",
        &state.registers[0],
        &seeds[RDI],
    )];
    let mut offsets = BTreeMap::new();
    let mut unique_offsets = true;
    for (offset, value) in &state.sret_stores {
        unique_offsets &= offsets.insert(*offset, value.clone()).is_none();
    }
    observables.push((
        "sret store map shape".to_owned(),
        Bool::from_bool(
            context,
            unique_offsets
                && offsets.len() == leaf_count
                && (0..leaf_count).all(|leaf| offsets.contains_key(&(leaf as i64 * 8))),
        ),
    ));
    for leaf in 0..leaf_count {
        let Some(independent) = coverage.writes.get(&leaf) else {
            return Verdict::Unchecked("sret_exact_coverage_outside_f0");
        };
        let Some(produced) = offsets.get(&(leaf as i64 * 8)) else {
            continue;
        };
        let produced = independent_qword_le_byte_encoding(produced);
        observables.push(registers_equal(
            context,
            &format!("sret byte leaf {leaf}"),
            &produced,
            independent,
        ));
    }
    decide(context, &observables)
}

/// One verdict per entry of `forms` (frame and call forms, plus `retq`).
pub(super) fn check_boundaries(
    instructions: &[Instruction],
    function_size: u64,
    layout: Layout,
    forms: &BTreeMap<usize, Op>,
    input: Option<&IndependentBoundaryInput<'_>>,
    tamper: Option<BoundaryTamper<'_>>,
    before_tamper: Option<super::Tamper<'_>>,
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
    let Ok(independent_spilled) = independent_stack_argument_leaves(&model) else {
        return all("stack_layout_outside_reference");
    };
    let independent_stack_values = independent_spilled
        .iter()
        .enumerate()
        .map(|(ordinal, (_, is_double))| {
            (
                *is_double,
                BV::fresh_const(
                    &context,
                    &format!("independent_incoming_stack_argument_{ordinal}"),
                    64,
                ),
            )
        })
        .collect::<Vec<_>>();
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
        arguments: RefCell::new(Vec::new()),
        independent_spilled,
        independent_stack_values,
        stack_layout_matches: Cell::new(true),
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
    let stack_layout_matches = observer.stack_layout_matches.get();
    let independent_stack_values = observer.independent_stack_values;
    let seeds = observer.seeds;
    let arguments = observer.arguments.into_inner();
    let steps = observer.steps;
    if !stack_layout_matches {
        return all("stack_layout_outside_reference");
    }
    let f0_leaf_count = f0_qword_leaf_count(&model);
    let has_call = instructions.iter().any(|instruction| {
        matches!(
            classify(instruction, layout),
            Ok(super::Form { op: Op::Call, .. })
        ) || (matches!(instruction.mnemonic.as_str(), "jmp" | "jmpq")
            && instruction
                .offset
                .checked_add(1)
                .is_some_and(|offset| input.call_targets.contains_key(&offset)))
    });
    let mut f0_coverages = BTreeMap::<F0PathKey, F0PathCoverage<'_>>::new();
    let mut collected = BTreeMap::<usize, Vec<Verdict>>::new();
    for (position, (index, before)) in steps.iter().enumerate() {
        let instruction = &instructions[*index];
        let path_key = f0_path_key(before);
        let mut f0_coverage = f0_leaf_count.map(|_| f0_coverage_for(&f0_coverages, &path_key));
        if f0_coverage.is_some() && f0_memory_read_form(instruction, layout) {
            if let Some(coverage) = f0_coverage.as_mut() {
                coverage.memory_read = true;
            }
        }
        let Some(op) = forms.get(index) else {
            if let Some(coverage) = f0_coverage {
                f0_coverages.insert(path_key, coverage);
            }
            continue;
        };
        let verdict = if matches!(op, Op::Ret) {
            let mut state = before.clone();
            if let Some(tamper) = tamper {
                tamper(instruction, before, &mut state);
            }
            let base = return_boundary(&context, &seeds, &state);
            match (f0_leaf_count, f0_coverage.as_ref()) {
                (Some(leaf_count), Some(coverage)) => combine(vec![
                    base,
                    f0_return_boundary(&context, &seeds, &state, coverage, leaf_count),
                ]),
                _ => base,
            }
        } else if indexed_frame
            && matches!(op, Op::FrameStore { .. } | Op::FrameLoad { .. } | Op::Call)
        {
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
                    let mut injected_before = None;
                    if let Some(before_tamper) = before_tamper {
                        let mut state = (*before).clone();
                        before_tamper(instruction, &mut state);
                        injected_before = Some(state);
                    }
                    let before = injected_before.as_ref().unwrap_or(before);
                    if matches!(op, Op::Call) {
                        let target = instruction
                            .offset
                            .checked_add(1)
                            .and_then(|offset| input.call_targets.get(&offset));
                        call_boundary(&context, &model, &arguments, target, before, &after)
                    } else if matches!(op, Op::Division { .. }) {
                        division_step(&context, &model, &arguments, *op, before, &after)
                    } else if matches!(op, Op::SretStore { .. }) {
                        match (f0_leaf_count, f0_coverage.as_ref()) {
                            (Some(leaf_count), Some(coverage)) => {
                                let (verdict, update) = f0_store_transition(
                                    F0StoreInput {
                                        context: &context,
                                        seeds: &seeds,
                                        model: &model,
                                        arguments: &arguments,
                                        leaf_count,
                                        has_call,
                                    },
                                    *op,
                                    before,
                                    &after,
                                    coverage,
                                );
                                if let (Some((leaf, value)), Some(coverage)) =
                                    (update, f0_coverage.as_mut())
                                {
                                    coverage.writes.insert(leaf, value);
                                }
                                verdict
                            }
                            _ => Verdict::Unchecked("sret_shape_outside_f0"),
                        }
                    } else {
                        frame_step(
                            &context,
                            &seeds,
                            &independent_stack_values,
                            instruction.mnemonic.as_str(),
                            *op,
                            before,
                            &after,
                        )
                    }
                }
            }
        };
        if let Some(mut coverage) = f0_coverage {
            if matches!(
                verdict,
                Verdict::Unchecked("sret_duplicate_write_outside_f0")
            ) {
                coverage.duplicate_write = true;
            }
            f0_coverages.insert(path_key, coverage);
        }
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
    let mut open = false;
    for verdict in verdicts {
        match verdict {
            Verdict::Agree => (),
            Verdict::AgreeOpen => open = true,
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
    } else if open {
        Verdict::AgreeOpen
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

/// Resolve the same read-only qword input-memory operand shape the object
/// profile admits: non-negative qword-aligned displacement, non-frame base,
/// optional scaled index. The effective address is wrapping architectural
/// arithmetic. An array-parameter base with an element-aligned index reads
/// the array store cell; every other admitted address reads the constant
/// input-memory array. No caller memory is written or lifted.
fn independent_input_memory_value<'ctx>(
    memory: Memory,
    before: &MachineState<'ctx>,
    context: &'ctx Context,
) -> Option<BV<'ctx>> {
    if memory.displacement < 0 || memory.displacement % 8 != 0 {
        return None;
    }
    let mut address = before.registers[memory.base].clone();
    if let Some(index) = memory.index {
        address =
            address.bvadd(&before.registers[index].bvmul(&BV::from_u64(context, memory.scale, 64)));
    }
    address = address.bvadd(&BV::from_i64(context, memory.displacement, 64));
    let array_element_index = memory.index.and_then(|index| {
        (memory.scale == 8).then(|| {
            before.registers[index].bvadd(&BV::from_i64(context, memory.displacement / 8, 64))
        })
    });
    let value = if let (Some(array_base), Some(array_store)) =
        (before.array_base.as_ref(), before.array_store.as_ref())
    {
        let element_index = match array_element_index {
            Some(index) => Some(index),
            None if memory.index.is_none() => {
                Some(BV::from_i64(context, memory.displacement / 8, 64))
            }
            None => None,
        };
        match element_index {
            Some(element_index)
                if before.registers[memory.base].get_z3_ast() == array_base.get_z3_ast() =>
            {
                array_store.select(&element_index).as_bv()?
            }
            _ => before.input_memory.select(&address).as_bv()?,
        }
    } else {
        before.input_memory.select(&address).as_bv()?
    };
    Some(value)
}

/// Fold source-domain and path terms onto the machine argument seeds.
fn input_substitutions<'a, 'ctx>(
    model: &'a PureI64Body<'ctx>,
    arguments: &'a [BV<'ctx>],
) -> Vec<(&'a BV<'ctx>, &'a BV<'ctx>)> {
    model.inputs.iter().zip(arguments.iter()).collect()
}

fn machine_path_assumptions<'ctx>(
    model: &PureI64Body<'ctx>,
    arguments: &[BV<'ctx>],
    before: &MachineState<'ctx>,
) -> Vec<Bool<'ctx>> {
    let substitutions = input_substitutions(model, arguments);
    before
        .path_conditions
        .iter()
        .map(|condition| condition.substitute(&substitutions))
        .collect()
}

fn model_assumptions<'ctx>(
    model: &PureI64Body<'ctx>,
    arguments: &[BV<'ctx>],
    before: &MachineState<'ctx>,
) -> Vec<Bool<'ctx>> {
    let substitutions = input_substitutions(model, arguments);
    let mut assumptions = model
        .param_domain
        .iter()
        .chain(&model.requires_domain)
        .chain(&model.array_len_domain)
        .chain(&model.definedness)
        .chain(&model.call_result_bounds)
        .chain(model.loop_bound_exits.iter())
        .map(|assumption| assumption.substitute(&substitutions))
        .collect::<Vec<_>>();
    assumptions.extend(
        before
            .path_conditions
            .iter()
            .map(|condition| condition.substitute(&substitutions)),
    );
    assumptions
}

fn compare_sret_stores<'ctx>(
    context: &'ctx Context,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
    observables: &mut Vec<(String, Bool<'ctx>)>,
) {
    observables.push((
        "sret_store_count".to_owned(),
        Bool::from_bool(context, before.sret_stores.len() == after.sret_stores.len()),
    ));
    for (position, ((before_offset, before_value), (after_offset, after_value))) in before
        .sret_stores
        .iter()
        .zip(&after.sret_stores)
        .enumerate()
    {
        observables.push((
            format!("sret_store {position} offset"),
            Bool::from_bool(context, before_offset == after_offset),
        ));
        observables.push(registers_equal(
            context,
            &format!("sret_store {position} value"),
            after_value,
            before_value,
        ));
    }
}

/// Decode a top-level bit-vector `ite` after Z3 simplification.
fn independent_bv_ite_parts<'ctx>(value: &BV<'ctx>) -> Option<(Bool<'ctx>, BV<'ctx>, BV<'ctx>)> {
    let simplified = value.simplify();
    if simplified.decl().name() != "if" {
        return None;
    }
    let mut children = simplified.children().into_iter();
    Some((
        children.next()?.as_bool()?,
        children.next()?.as_bv()?,
        children.next()?.as_bv()?,
    ))
}

/// Apply the independent algebraic recurrence
/// `op(x, ite(c, a, b)) == ite(c, op(x, a), op(x, b))`
/// to signed division. Z3 bit-vector division is total, so the identity holds
/// even for inactive zero-divisor branches; the nontrapping domain is still
/// established separately before this recurrence is used.
fn independent_signed_division_64<'ctx>(
    numerator: &BV<'ctx>,
    divisor: &BV<'ctx>,
    remainder: bool,
) -> BV<'ctx> {
    if let Some((condition, then_divisor, else_divisor)) = independent_bv_ite_parts(divisor) {
        let then_result = if remainder {
            numerator.bvsrem(&then_divisor)
        } else {
            numerator.bvsdiv(&then_divisor)
        };
        let else_result = if remainder {
            numerator.bvsrem(&else_divisor)
        } else {
            numerator.bvsdiv(&else_divisor)
        };
        condition.ite(&then_result, &else_result).simplify()
    } else if remainder {
        numerator.bvsrem(divisor)
    } else {
        numerator.bvsdiv(divisor)
    }
}

/// Return whether the already-established source and path assumptions make
/// `conclusion` unavoidable. This helper is used only for a semantics-
/// preserving refinement of the division encoding; a SAT or unknown answer
/// falls back to the direct wide architectural encoding rather than
/// changing the verdict domain.
fn assumptions_imply(context: &Context, assumptions: &[Bool<'_>], conclusion: &Bool<'_>) -> bool {
    let solver = Solver::new(context);
    for assumption in assumptions {
        solver.assert(assumption);
    }
    solver.assert(&conclusion.not());
    solver.check() == SatResult::Unsat
}

/// Prove a machine-side operand shape with the cheapest sufficient context
/// first. Source definedness for division-heavy atoms can itself contain
/// expensive division terms, while the zero/sign-extension fact usually
/// follows either structurally or from the machine branch condition alone.
/// Weakening the context can only make the proof fail and fall back to the
/// wide architectural encoding; it cannot strengthen the verdict domain.
fn assumptions_imply_layered(
    context: &Context,
    path_assumptions: &[Bool<'_>],
    all_assumptions: &[Bool<'_>],
    conclusion: &Bool<'_>,
) -> bool {
    assumptions_imply(context, &[], conclusion)
        || assumptions_imply(context, path_assumptions, conclusion)
        || assumptions_imply(context, all_assumptions, conclusion)
}

/// Architectural `idivq`/`divl` state transition. The comparison is confined
/// to inputs on which the x86 instruction does not trap; outside that domain
/// the result is architecturally undefined. Everything except `rax`, `rdx`
/// and the flags must be unchanged.
fn division_step<'ctx>(
    context: &'ctx Context,
    model: &PureI64Body<'ctx>,
    arguments: &[BV<'ctx>],
    op: Op,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
) -> Verdict {
    if !before.sret_call_buffers.is_empty() || !after.sret_call_buffers.is_empty() {
        return Verdict::Unchecked("sret_call_outside_reference");
    }
    let Op::Division {
        signed,
        width,
        source,
    } = op
    else {
        unreachable!("only division reaches the division step")
    };
    let (source_register, memory_source) = match source {
        Operand::Register {
            index,
            width: actual_width,
        } if actual_width == width => (Some(index), None),
        Operand::Memory(memory) if width == 64 => (None, Some(memory)),
        _ => return Verdict::Unchecked("division_shape_outside_reference"),
    };
    let divisor64 = match (source_register, memory_source) {
        (Some(index), None) => before.registers[index].clone(),
        (None, Some(memory)) => {
            let Some(value) = independent_input_memory_value(memory, before, context) else {
                return Verdict::Unchecked("memory_operand_outside_reference");
            };
            value
        }
        _ => return Verdict::Unchecked("division_shape_outside_reference"),
    };
    let mut expected = before.registers.clone();
    let mut assumptions = model_assumptions(model, arguments, before);
    let path_assumptions = machine_path_assumptions(model, arguments, before);
    match (signed, width) {
        (true, 64) => {
            let divisor = divisor64;
            let dividend64 = before.registers[0].clone();
            let sign_bit = dividend64.extract(63, 63)._eq(&BV::from_u64(context, 1, 1));
            let sign_filled_rdx = sign_bit.ite(
                &BV::from_i64(context, -1, 64),
                &BV::from_u64(context, 0, 64),
            );
            let nonzero = divisor._eq(&BV::from_u64(context, 0, 64)).not();
            if assumptions_imply_layered(
                context,
                &path_assumptions,
                &assumptions,
                &before.registers[2]._eq(&sign_filled_rdx),
            ) {
                // When `rdx` is exactly the sign extension of `rax`, the
                // 128-bit `rdx:rax` dividend is the sign extension of the
                // 64-bit dividend. The quotient and remainder therefore
                // reduce to the narrower signed bit-vector operations on
                // the no-overflow domain. This is an algebraic refinement
                // of the architectural definition, not a lifter shortcut:
                // the wide encoding below remains the fallback when the
                // relation is not established.
                let no_overflow = Bool::and(
                    context,
                    &[
                        &dividend64._eq(&BV::from_i64(context, i64::MIN, 64)),
                        &divisor._eq(&BV::from_i64(context, -1, 64)),
                    ],
                )
                .not();
                assumptions.push(Bool::and(context, &[&nonzero, &no_overflow]));
                expected[0] = independent_signed_division_64(&dividend64, &divisor, false);
                expected[2] = independent_signed_division_64(&dividend64, &divisor, true);
            } else {
                let dividend = before.registers[2].concat(&before.registers[0]);
                let wide_divisor = divisor.sign_ext(64);
                let quotient = dividend.bvsdiv(&wide_divisor);
                let remainder = dividend.bvsrem(&wide_divisor);
                let quotient_low = quotient.extract(63, 0);
                assumptions.push(Bool::and(
                    context,
                    &[&nonzero, &quotient._eq(&quotient_low.sign_ext(64))],
                ));
                expected[0] = quotient_low;
                expected[2] = remainder.extract(63, 0);
            }
        }
        (false, 64) => {
            let divisor = divisor64;
            let nonzero = divisor._eq(&BV::from_u64(context, 0, 64)).not();
            let high_half_zero = before.registers[2]._eq(&BV::from_u64(context, 0, 64));
            if assumptions_imply_layered(context, &path_assumptions, &assumptions, &high_half_zero)
            {
                // When `rdx` is zero, the architectural `rdx:rax` dividend is
                // exactly the zero extension of `rax`; the quotient then
                // cannot overflow 64 bits on the non-zero-divisor domain.
                // This is an algebraic refinement of the wide encoding, not
                // a lifter shortcut.
                let dividend64 = before.registers[0].clone();
                assumptions.push(nonzero);
                expected[0] = dividend64.bvudiv(&divisor);
                expected[2] = dividend64.bvurem(&divisor);
            } else {
                let dividend = before.registers[2].concat(&before.registers[0]);
                let wide_divisor = divisor.zero_ext(64);
                let quotient = dividend.bvudiv(&wide_divisor);
                let remainder = dividend.bvurem(&wide_divisor);
                let quotient_high = quotient.extract(127, 64);
                assumptions.push(Bool::and(
                    context,
                    &[&nonzero, &quotient_high._eq(&BV::from_u64(context, 0, 64))],
                ));
                expected[0] = quotient.extract(63, 0);
                expected[2] = remainder.extract(63, 0);
            }
        }
        (false, 32) => {
            let Some(source) = source_register else {
                return Verdict::Unchecked("division_shape_outside_reference");
            };
            let divisor = before.registers[source].extract(31, 0);
            let nonzero = divisor._eq(&BV::from_u64(context, 0, 32)).not();
            let zero = BV::from_u64(context, 0, 32);
            let zero_extended_operands = Bool::and(
                context,
                &[
                    &before.registers[0].extract(63, 32)._eq(&zero),
                    &before.registers[2].extract(31, 0)._eq(&zero),
                    &before.registers[source].extract(63, 32)._eq(&zero),
                ],
            );
            if assumptions_imply_layered(
                context,
                &path_assumptions,
                &assumptions,
                &zero_extended_operands,
            ) {
                // On the zero-extended 32-bit operand domain the unsigned
                // `edx:eax` recurrence is positive as a 64-bit signed
                // bit-vector recurrence too: every operand is below 2^32,
                // hence below the i64 sign boundary, and the quotient cannot
                // overflow its 32-bit architectural result width. Using the
                // positive signed recurrence here is therefore an algebraic
                // refinement of `divl`, not a lifter behavior import. The
                // direct wide encoding below remains the fallback.
                let dividend64 = before.registers[0].clone();
                let divisor64 = before.registers[source].clone();
                assumptions.push(nonzero);
                expected[0] = independent_signed_division_64(&dividend64, &divisor64, false);
                expected[2] = independent_signed_division_64(&dividend64, &divisor64, true);
            } else {
                let dividend = before.registers[2]
                    .extract(31, 0)
                    .concat(&before.registers[0].extract(31, 0));
                let wide_divisor = divisor.zero_ext(32);
                let quotient = dividend.bvudiv(&wide_divisor);
                let remainder = dividend.bvurem(&wide_divisor);
                let quotient_low = quotient.extract(31, 0);
                assumptions.push(Bool::and(
                    context,
                    &[
                        &nonzero,
                        &quotient.extract(63, 32)._eq(&BV::from_u64(context, 0, 32)),
                    ],
                ));
                expected[0] = quotient_low.zero_ext(32);
                expected[2] = remainder.extract(31, 0).zero_ext(32);
            }
        }
        _ => return Verdict::Unchecked("division_shape_outside_reference"),
    }
    let Some(expected_slots) = slots(before) else {
        return Verdict::Unchecked("stack_layout_outside_reference");
    };
    let mut observables = Vec::new();
    for (index, (actual, expected)) in after.registers.iter().zip(&expected).enumerate() {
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
    observables.push((
        "flags".to_owned(),
        Bool::from_bool(context, matches!(after.flags, FlagState::Unknown)),
    ));
    observables.push((
        "rsp_offset".to_owned(),
        Bool::from_bool(
            context,
            after.rsp_is_known == before.rsp_is_known && after.rsp_offset == before.rsp_offset,
        ),
    ));
    compare_slots(context, &expected_slots, after, &mut observables);
    observables.push((
        "red_zone_frame_memory".to_owned(),
        after.frame_memory._eq(&before.frame_memory),
    ));
    compare_sret_stores(context, before, after, &mut observables);
    if memory_source.is_some() {
        observables.push((
            "input_memory_use".to_owned(),
            Bool::from_bool(context, after.used_input_memory),
        ));
    }
    untouched_memory(context, before, after, &mut observables);
    decide_with_assumptions(context, &assumptions, &observables)
}

fn incoming_stack_argument_value<'ctx>(
    entry_offset: i64,
    independent_stack_values: &[(bool, BV<'ctx>)],
) -> Option<BV<'ctx>> {
    if entry_offset <= 0 || entry_offset % 8 != 0 {
        return None;
    }
    let ordinal = usize::try_from(entry_offset / 8).ok()?;
    let (is_double, value) = independent_stack_values.get(ordinal.checked_sub(1)?)?;
    if *is_double {
        return None;
    }
    Some(value.clone())
}

fn frame_step<'ctx>(
    context: &'ctx Context,
    seeds: &[BV<'ctx>],
    independent_stack_values: &[(bool, BV<'ctx>)],
    mnemonic: &str,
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
    let mut open = false;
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
                    open = true;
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
                array_base_seed: None,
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
                if mnemonic != "movq" {
                    return Verdict::Unchecked("stack_argument_outside_reference");
                }
                let Some(argument) = incoming_stack_argument_value(slot, independent_stack_values)
                else {
                    return Verdict::Unchecked("stack_argument_outside_reference");
                };
                registers[destination] = argument;
            } else {
                registers[destination] = if offset == 0 {
                    let Some(loaded) = frame_memory.select(&offset_term(context, slot)).as_bv()
                    else {
                        return Verdict::Unchecked("frame_slot_outside_reference");
                    };
                    loaded
                } else {
                    let Some(loaded) = expected_slots.get(&slot) else {
                        return Verdict::Unchecked("frame_slot_outside_reference");
                    };
                    loaded.clone()
                };
            }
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
    match decide(context, &observables) {
        Verdict::Agree if open => Verdict::AgreeOpen,
        verdict => verdict,
    }
}

fn call_boundary<'ctx>(
    context: &'ctx Context,
    model: &PureI64Body<'ctx>,
    arguments: &[BV<'ctx>],
    target: Option<&CallTarget>,
    before: &MachineState<'ctx>,
    after: &MachineState<'ctx>,
) -> Verdict {
    if !before.sret_call_buffers.is_empty() || !after.sret_call_buffers.is_empty() {
        return Verdict::Unchecked("sret_call_outside_reference");
    }
    let Some(mut before_slots) = slots(before) else {
        return Verdict::Unchecked("stack_layout_outside_reference");
    };
    let Some(target) = target.filter(|target| target.name != CANCEL_POLL_INTRINSIC) else {
        return Verdict::Unchecked("call_target_outside_reference");
    };
    let start = before.call_state.call_index;
    let Some(remaining) = model.call_sites.get(start..) else {
        return Verdict::Disagree(vec!["call site cursor".to_owned()]);
    };
    // Resolve guards on the lifted path, not the contract domain: a
    // requires clause may exclude this visit, but cannot establish which
    // source call it implements. Keep checking its ABI bindings.
    let substitutions = input_substitutions(model, arguments);
    let guard_solver = Solver::new(context);
    for assumption in model
        .param_domain
        .iter()
        .chain(&model.definedness)
        .chain(&model.call_result_bounds)
        .chain(&model.loop_bound_exits)
        .chain(&before.path_conditions)
    {
        guard_solver.assert(&assumption.substitute(&substitutions));
    }
    if guard_solver.check() != SatResult::Sat {
        return Verdict::Unchecked("call_guard_outside_reference");
    }
    let mut selected = None;
    for (position, site) in remaining.iter().enumerate() {
        let guard = site.guard.substitute(&substitutions);
        match reference_call_guard(&guard_solver, &guard) {
            Some(false) => (),
            Some(true) => {
                selected = Some((start + position, site));
                break;
            }
            None => return Verdict::Unchecked("call_guard_outside_reference"),
        }
    }
    let Some((index, site)) =
        selected.filter(|(_, site)| native_function_name(&site.callee) == target.name)
    else {
        return Verdict::Unchecked("call_target_outside_reference");
    };
    if site.result_is_double
        || site.arg_leaf_doubles.contains(&true)
        || site.result_leaf_doubles.contains(&true)
    {
        return Verdict::Unchecked("sse_call_outside_reference");
    }
    let qword = CallValueShape::Scalar { leaf_count: 1 };
    if site.result_shape != qword
        || site.result.get_size() != 64
        || site.result_leaf_doubles != [false]
        || !site.callback_arguments.is_empty()
        || site.argument_shapes.len() != site.args.len()
        || site.arg_leaf_doubles.len() != site.args.len()
        || site.argument_shapes.iter().any(|shape| *shape != qword)
        || site.args.iter().any(|arg| arg.get_size() != 64)
    {
        return Verdict::Unchecked("call_shape_outside_reference");
    }
    let prefix = &before.call_state.argument_obligations;
    let Some(obligations) = after
        .call_state
        .argument_obligations
        .strip_prefix(prefix.as_slice())
    else {
        return Verdict::Disagree(vec!["call argument obligation history".to_owned()]);
    };
    if obligations.len() != site.args.len() {
        return Verdict::Disagree(vec!["call argument obligation count".to_owned()]);
    }
    let mut observables = vec![
        (
            "call site cursor".to_owned(),
            Bool::from_bool(context, after.call_state.call_index == index + 1),
        ),
        registers_equal(
            context,
            "call result %rax",
            &after.registers[0],
            &site.result,
        ),
    ];
    let mut expected_cleanup = before.outgoing_cleanup_slots.clone();
    for (ordinal, (argument, actual)) in site.args.iter().zip(obligations).enumerate() {
        let (location, value) = if let Some(&register) = INTEGER_ARGUMENTS.get(ordinal) {
            (
                format!("%{}", GPR64[register]),
                before.registers[register].clone(),
            )
        } else {
            // At callee entry this is 8(%rsp), 16(%rsp), ...: CALL pushes
            // the return address below the caller's current stack pointer.
            let offset = ((ordinal - INTEGER_ARGUMENTS.len()) as i64)
                .checked_mul(8)
                .and_then(|offset| before.rsp_offset.checked_add(offset));
            let Some(slot) = offset.filter(|_| before.rsp_is_known && before.rsp_offset % 8 == 0)
            else {
                return Verdict::Unchecked("call_stack_arguments_outside_reference");
            };
            let Some(value) = before_slots.remove(&slot) else {
                return Verdict::Unchecked("call_stack_arguments_outside_reference");
            };
            expected_cleanup.insert(slot);
            (format!("stack slot {slot}"), value)
        };
        let label = format!("call argument {} ({location})", ordinal + 1);
        if value.get_size() != 64
            || !actual.is_app()
            || actual.decl().kind() != DeclKind::EQ
            || actual.num_children() != 2
        {
            return Verdict::Disagree(vec![label]);
        }
        let (Some(source_leaf), Some(abi_leaf)) = (
            actual.nth_child(0).and_then(|leaf| leaf.as_bv()),
            actual.nth_child(1).and_then(|leaf| leaf.as_bv()),
        ) else {
            return Verdict::Disagree(vec![label]);
        };
        // Compare each operand, not the truth value of the whole equality.
        // Distinct wrong bindings can produce equivalent Boolean formulas.
        observables.push(registers_equal(
            context,
            &format!("{label} source"),
            &source_leaf,
            argument,
        ));
        observables.push(registers_equal(context, &label, &abi_leaf, &value));
    }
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
            for offset in before_slots
                .keys()
                .filter(|offset| !after_slots.contains_key(offset))
            {
                observables.push((
                    format!("stack slot {offset}"),
                    Bool::from_bool(context, false),
                ));
            }
        }
        None => observables.push(("stack".to_owned(), Bool::from_bool(context, false))),
    }
    observables.push((
        "outgoing stack cleanup".to_owned(),
        Bool::from_bool(context, after.outgoing_cleanup_slots == expected_cleanup),
    ));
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
    let xmm = (0..16).map(|register| {
        (
            format!("register %xmm{register} retained across call"),
            &after.xmm_registers[register],
            &before.xmm_registers[register],
        )
    });
    for (label, actual, previous) in general.chain(xmm) {
        if actual.get_size() != previous.get_size() {
            retained.push(label.replace(" retained across call", " has wrong width after call"));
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
        // Caller-saved registers may take any value after the call.
        Verdict::AgreeOpen
    } else {
        Verdict::Disagree(retained)
    }
}

fn reference_call_guard<'ctx>(solver: &Solver<'ctx>, guard: &Bool<'ctx>) -> Option<bool> {
    if let Some(value) = guard.simplify().as_bool() {
        return Some(value);
    }
    match (
        solver.check_assumptions(std::slice::from_ref(guard)),
        solver.check_assumptions(&[guard.not()]),
    ) {
        (SatResult::Sat, SatResult::Unsat) => Some(true),
        (SatResult::Unsat, SatResult::Sat) => Some(false),
        _ => None,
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
