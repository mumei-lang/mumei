use inkwell::basic_block::BasicBlock;
use inkwell::values::{AsValueRef, BasicValue, BasicValueEnum, FunctionValue, InstructionOpcode};
use inkwell::values::{InstructionValue, PhiValue};
use inkwell::IntPredicate;
use llvm_sys::core::{LLVMGetCalledValue, LLVMGetOperand, LLVMIsAFunction};
use std::collections::HashSet;

/// Check unboxed receives emitted directly in a `task_group:any` child. LLVM
/// exposes the implicit loop poll and SSA merges that source syntax alone
/// cannot see. This is a warning, not an interprocedural cancellation analysis.
///
/// A zero payload is not a cancellation check. Only a branch on a fresh
/// current-group runtime poll is recognized (including the implicit loop
/// header check). The poll must run in the branch's block or immediately
/// before an unconditional jump into it, as in the first numeric match arm.
/// A poll before the receive, or one whose result is ignored, does not protect
/// the value.
/// Boxed payloads (e.g. structs and enums), receives inside helpers, and value
/// flow through memory are not evaluated by this lint.
pub(super) fn warn_unchecked_receives(
    wrapper: FunctionValue<'_>,
    parent: &FunctionValue<'_>,
    receives: &[InstructionValue<'_>],
) {
    if receives.is_empty() {
        return;
    }
    let reachable = reachable_blocks(wrapper);
    for &receive in receives {
        if receive
            .get_parent()
            .is_some_and(|bb| reachable.contains(&bb))
            && has_unchecked_use(receive)
        {
            eprintln!(
                "warning: [unchecked-cancelled-recv] in {}: received value may be used without checking task cancellation",
                parent.get_name().to_string_lossy()
            );
        }
    }
}

fn reachable_blocks(function: FunctionValue<'_>) -> HashSet<BasicBlock<'_>> {
    let mut reachable = HashSet::new();
    let mut pending: Vec<_> = function.get_first_basic_block().into_iter().collect();
    while let Some(block) = pending.pop() {
        if reachable.insert(block) {
            if let Some(terminator) = block.get_terminator() {
                pending.extend(successors(terminator).map(|(_, successor)| successor));
            }
        }
    }
    reachable
}

fn has_unchecked_use(receive: InstructionValue<'_>) -> bool {
    let mut pending = vec![(receive.get_next_instruction(), receive, false, None)];
    let mut seen = HashSet::new();
    while let Some((start, value, mut poll_passed, phi_edge)) = pending.pop() {
        let Some(start) = start else { continue };
        if !seen.insert((start, value, poll_passed, phi_edge)) {
            continue;
        }
        let Some(block) = start.get_parent() else {
            continue;
        };
        let guard = block.get_terminator().and_then(cancellation_guard);
        let mut cursor = Some(start);
        while let Some(inst) = cursor {
            cursor = inst.get_next_instruction();
            if inst == value && inst.get_opcode() != InstructionOpcode::Phi {
                // A loop may re-execute the receive; its next instance has
                // its own path starting at the original scan point.
                break;
            }
            if inst.get_opcode() != InstructionOpcode::Phi
                && (0..inst.get_num_operands()).any(|i| {
                    // Compare identity without trying to wrap non-basic operands as values.
                    (unsafe { LLVMGetOperand(inst.as_value_ref(), i) }) == value.as_value_ref()
                })
            {
                return true;
            }
            poll_passed |= guard.is_some_and(|(poll, _)| poll == inst);
            if inst.is_terminator() {
                let checked_edge = guard
                    .filter(|_| poll_passed)
                    .map(|(_, non_cancelled_edge)| non_cancelled_edge);
                for (edge, successor) in successors(inst) {
                    if checked_edge != Some(edge) && phi_edge.is_none_or(|taken| edge == taken) {
                        let poll_in_predecessor = inst.get_opcode() == InstructionOpcode::Br
                            && !inst.is_conditional()
                            && successor
                                .get_terminator()
                                .and_then(cancellation_guard)
                                .is_some_and(|(poll, _)| {
                                    block
                                        .get_instructions()
                                        .skip_while(|&inst| inst != start)
                                        .any(|inst| inst == poll)
                                });
                        follow_edge(&mut pending, block, successor, value, poll_in_predecessor);
                    }
                }
            }
        }
    }
    false
}

type ScanState<'ctx> = (
    Option<InstructionValue<'ctx>>,
    InstructionValue<'ctx>,
    bool,
    Option<u32>,
);

fn follow_edge<'ctx>(
    pending: &mut Vec<ScanState<'ctx>>,
    from: BasicBlock<'ctx>,
    to: BasicBlock<'ctx>,
    value: InstructionValue<'ctx>,
    poll_in_predecessor: bool,
) {
    // A short-circuited operand contributes a literal to the local branch's phi.
    let phi_edge =
        to.get_terminator()
            .and_then(boolean_branch_root)
            .and_then(|(root, zero_edge)| {
                let phi = PhiValue::try_from(root.as_instruction_value()?).ok()?;
                if phi.as_instruction().get_parent() != Some(to)
                    || root.into_int_value().get_type().get_bit_width() != 1
                {
                    return None;
                }
                let bit = phi
                    .get_incomings()
                    .find_map(|(incoming, block)| (block == from).then_some(incoming))
                    .and_then(boolean_constant)?;
                Some(if bit { 3 - zero_edge } else { zero_edge })
            });
    let mut keep_value = true;
    for phi in to
        .get_instructions()
        .map_while(|inst| PhiValue::try_from(inst).ok())
    {
        let forwarded = phi.get_incomings().any(|(incoming, block)| {
            block == from && incoming.as_value_ref() == value.as_value_ref()
        });
        if forwarded {
            pending.push((
                phi.as_instruction().get_next_instruction(),
                phi.as_instruction(),
                poll_in_predecessor,
                phi_edge,
            ));
        } else if phi.as_instruction() == value {
            keep_value = false;
        }
    }
    if keep_value {
        pending.push((
            to.get_first_instruction(),
            value,
            poll_in_predecessor,
            phi_edge,
        ));
    }
}

fn successors(inst: InstructionValue<'_>) -> impl Iterator<Item = (u32, BasicBlock<'_>)> {
    // Conditional branch operands are condition, false target, true target.
    let taken = branch_condition(inst)
        .and_then(|cond| cond.into_int_value().get_zero_extended_constant())
        .map(|v| if v == 0 { 1 } else { 2 });
    (0..inst.get_num_operands()).filter_map(move |index| {
        if taken.is_some_and(|taken| taken != index) {
            return None;
        }
        Some((index, inst.get_operand(index)?.right()?))
    })
}

fn branch_condition(inst: InstructionValue<'_>) -> Option<BasicValueEnum<'_>> {
    (inst.get_opcode() == InstructionOpcode::Br && inst.is_conditional())
        .then(|| inst.get_operand(0)?.left())
        .flatten()
}

fn boolean_constant(value: BasicValueEnum<'_>) -> Option<bool> {
    if !value.is_int_value() {
        return None;
    }
    match value.into_int_value().get_zero_extended_constant()? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn boolean_branch_root(branch: InstructionValue<'_>) -> Option<(BasicValueEnum<'_>, u32)> {
    let mut condition = branch_condition(branch)?;
    let mut non_cancelled_edge = 1;
    while let Some(inst) = condition.as_instruction_value() {
        let operand = |i| inst.get_operand(i)?.left();
        match inst.get_opcode() {
            InstructionOpcode::ZExt => condition = operand(0)?,
            InstructionOpcode::ICmp => {
                let (lhs, rhs) = (operand(0)?, operand(1)?);
                let (inner, bit, reversed) = if let Some(bit) = boolean_constant(lhs) {
                    (rhs, bit, true)
                } else {
                    (lhs, boolean_constant(rhs)?, false)
                };
                let predicate = inst.get_icmp_predicate()?;
                let test = |input| {
                    let a = i8::from(if reversed { bit } else { input });
                    let b = i8::from(if reversed { input } else { bit });
                    let signed = inner.into_int_value().get_type().get_bit_width() == 1;
                    match predicate {
                        IntPredicate::EQ => a == b,
                        IntPredicate::NE => a != b,
                        IntPredicate::UGT => a > b,
                        IntPredicate::UGE => a >= b,
                        IntPredicate::ULT => a < b,
                        IntPredicate::ULE => a <= b,
                        IntPredicate::SGT if signed => a < b,
                        IntPredicate::SGE if signed => a <= b,
                        IntPredicate::SLT if signed => a > b,
                        IntPredicate::SLE if signed => a >= b,
                        IntPredicate::SGT => a > b,
                        IntPredicate::SGE => a >= b,
                        IntPredicate::SLT => a < b,
                        IntPredicate::SLE => a <= b,
                    }
                };
                if test(false) == test(true) {
                    return None;
                }
                if test(false) {
                    non_cancelled_edge = 3 - non_cancelled_edge;
                }
                condition = inner;
            }
            _ => break,
        }
    }
    Some((condition, non_cancelled_edge))
}

fn cancellation_guard(branch: InstructionValue<'_>) -> Option<(InstructionValue<'_>, u32)> {
    let (root, zero_edge) = boolean_branch_root(branch)?;
    // The peeled comparisons assume a 0-or-1 root, as returned by this poll.
    let poll = root.as_instruction_value()?;
    if poll.get_opcode() != InstructionOpcode::Call {
        return None;
    }
    let callee = unsafe { LLVMGetCalledValue(poll.as_value_ref()) };
    if callee.is_null() || unsafe { LLVMIsAFunction(callee) }.is_null() {
        return None;
    }
    let callee = unsafe { FunctionValue::new(callee) }?;
    (callee.count_basic_blocks() == 0
        && callee.get_name().to_bytes() == b"__mumei_task_group_should_cancel_current")
        .then_some((poll, zero_edge))
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;
    use inkwell::memory_buffer::MemoryBuffer;

    #[test]
    fn indirect_condition_through_switch_does_not_prove_cancellation_was_checked() {
        let context = Context::create();
        let buffer = MemoryBuffer::create_from_memory_range_copy(
            br#"
                declare i64 @__mumei_chan_recv(i64)
                define i64 @probe(ptr %poll, i64 %selector) {
                entry:
                  %received = call i64 @__mumei_chan_recv(i64 0)
                  switch i64 %selector, label %skip [ i64 1, label %check ]
                check:
                  %status = call i64 %poll()
                  %ok = icmp eq i64 %status, 0
                  br i1 %ok, label %use, label %skip
                use:
                  ret i64 %received
                skip:
                  ret i64 0
                }
            "#,
            "indirect_cancel_check",
        );
        let module = context.create_module_from_ir(buffer).unwrap();
        let recv = module
            .get_function("probe")
            .unwrap()
            .get_first_basic_block()
            .unwrap()
            .get_first_instruction()
            .unwrap();
        assert!(has_unchecked_use(recv));
    }
}
