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
/// header check). A poll before the receive, or one whose result is ignored,
/// does not protect the value. Boxed payloads (e.g. structs and enums), calls
/// into helpers, and value flow through memory are not evaluated by this lint.
pub(super) fn warn_unchecked_receives(
    parent: &FunctionValue<'_>,
    receives: &[InstructionValue<'_>],
) {
    for &receive in receives {
        if has_unchecked_use(receive) {
            eprintln!(
                "warning: [unchecked-cancelled-recv] in {}: received value may be used without checking task cancellation",
                parent.get_name().to_string_lossy()
            );
        }
    }
}

fn has_unchecked_use(receive: InstructionValue<'_>) -> bool {
    let mut pending = vec![(receive.get_next_instruction(), receive)];
    let mut seen = HashSet::new();
    while let Some((start, value)) = pending.pop() {
        let Some(start) = start else { continue };
        if !seen.insert((start, value)) {
            continue;
        }
        let Some(block) = start.get_parent() else {
            continue;
        };
        let guard = block.get_terminator().and_then(cancellation_guard);
        let mut poll_passed = false;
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
                    if checked_edge != Some(edge) {
                        follow_edge(&mut pending, block, successor, value);
                    }
                }
            }
        }
    }
    false
}

fn follow_edge<'ctx>(
    pending: &mut Vec<(Option<InstructionValue<'ctx>>, InstructionValue<'ctx>)>,
    from: BasicBlock<'ctx>,
    to: BasicBlock<'ctx>,
    value: InstructionValue<'ctx>,
) {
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
            ));
        } else if phi.as_instruction() == value {
            keep_value = false;
        }
    }
    if keep_value {
        pending.push((to.get_first_instruction(), value));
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

fn cancellation_guard(branch: InstructionValue<'_>) -> Option<(InstructionValue<'_>, u32)> {
    let mut condition = branch_condition(branch)?;
    let mut non_cancelled_edge = 1;
    loop {
        let inst = condition.as_instruction_value()?;
        let operand = |i| inst.get_operand(i)?.left();
        match inst.get_opcode() {
            InstructionOpcode::ZExt => condition = operand(0)?,
            InstructionOpcode::ICmp => {
                match inst.get_icmp_predicate()? {
                    IntPredicate::EQ => non_cancelled_edge = 3 - non_cancelled_edge,
                    IntPredicate::NE => {}
                    _ => return None,
                }
                let (lhs, rhs) = (operand(0)?, operand(1)?);
                condition = if lhs.is_int_value() && lhs.into_int_value().is_null() {
                    rhs
                } else if rhs.is_int_value() && rhs.into_int_value().is_null() {
                    lhs
                } else {
                    return None;
                };
            }
            InstructionOpcode::Call => {
                let callee = unsafe { LLVMIsAFunction(LLVMGetCalledValue(inst.as_value_ref())) };
                let callee = unsafe { FunctionValue::new(callee) }?;
                return (callee.count_basic_blocks() == 0
                    && callee.get_name().to_bytes()
                        == b"__mumei_task_group_should_cancel_current")
                    .then_some((inst, non_cancelled_edge));
            }
            _ => return None,
        }
    }
}
