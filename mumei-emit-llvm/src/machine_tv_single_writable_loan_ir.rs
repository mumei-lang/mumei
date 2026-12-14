use super::{Check, Expectation};
use inkwell::{context::Context, memory_buffer::MemoryBuffer, values::AsValueRef};
use llvm_sys::{core::*, prelude::*, LLVMIntPredicate, LLVMOpcode as Op, LLVMTypeKind};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Value {
    Int(u64),
    Address(usize),
    Loan(u64, usize),
}

impl Value {
    fn int(self) -> Check<u64> {
        match self {
            Self::Int(n) => Ok(n),
            _ => Err("loan IR expected an integer"),
        }
    }

    fn address(self) -> Check<usize> {
        match self {
            Self::Address(offset) => Ok(offset),
            _ => Err("loan IR pointer lacks allocation provenance"),
        }
    }
}

pub fn check_ir(bytes: &[u8], callee_name: &str, expected: &Expectation<'_>) -> Check<()> {
    let context = Context::create();
    let module = context
        .create_module_from_ir(MemoryBuffer::create_from_memory_range_copy(
            bytes, "loan.ll",
        ))
        .map_err(|_| "cannot parse loan IR")?;
    module.verify().map_err(|_| "invalid loan IR")?;
    if module.get_triple().as_str().to_bytes()
        != crate::translation_validation::NATIVE_TARGET.as_bytes()
        || module.get_data_layout().as_str().to_bytes()
            != crate::translation_validation::DATA_LAYOUT.as_bytes()
    {
        return Err("unsupported loan IR target or layout");
    }
    let names = ["main", "__mumei_user_main", callee_name];
    if module.get_globals().next().is_some()
        || module.get_functions().count() != names.len()
        || unsafe {
            let module = module.as_mut_ptr();
            let mut asm_len = 0;
            LLVMGetModuleInlineAsm(module, &mut asm_len);
            asm_len != 0
                || !LLVMGetFirstGlobalAlias(module).is_null()
                || !LLVMGetFirstGlobalIFunc(module).is_null()
                || !LLVMGetFirstNamedMetadata(module).is_null()
        }
    {
        return Err("unmodeled loan IR module members");
    }
    let mut functions = [std::ptr::null_mut(); 3];
    for (slot, name) in functions.iter_mut().zip(names) {
        *slot = module
            .get_function(name)
            .ok_or("missing loan IR function")?
            .as_value_ref();
    }
    let mut replay = IrReplay {
        functions,
        expected,
        allocation: None,
        initialized: BTreeMap::new(),
        stores: 0,
        calls: [false; 2],
    };
    // All values and blocks belong to the verified module above, which
    // outlives this replay.
    let result = unsafe { replay.run(0, None)? };
    if result != expected.result as u32 as u64 || replay.calls != [true; 2] {
        return Err("loan IR wrapper result or call count mismatch");
    }
    Ok(())
}

struct IrReplay<'a, 'b> {
    functions: [LLVMValueRef; 3],
    expected: &'a Expectation<'b>,
    allocation: Option<usize>,
    initialized: BTreeMap<usize, u64>,
    stores: usize,
    calls: [bool; 2],
}

unsafe fn read(values: &BTreeMap<usize, Value>, value: LLVMValueRef) -> Check<Value> {
    if let Some(value) = values.get(&(value as usize)) {
        return Ok(*value);
    }
    if !LLVMIsAConstantInt(value).is_null() && LLVMGetIntTypeWidth(LLVMTypeOf(value)) <= 64 {
        return Ok(Value::Int(LLVMConstIntGetZExtValue(value)));
    }
    Err("unknown loan IR value")
}

impl IrReplay<'_, '_> {
    unsafe fn run(&mut self, level: usize, arg: Option<Value>) -> Check<u64> {
        let function = self.functions[level];
        let mut values = BTreeMap::new();
        let params = [2, 0, 1][level];
        let signature = LLVMGlobalGetValueType(function);
        if LLVMCountParams(function) != params
            || LLVMGetFunctionCallConv(function) != 0
            || LLVMIsFunctionVarArg(signature) != 0
            || !is_int(
                LLVMGetReturnType(signature),
                if level == 0 { 32 } else { 64 },
            )
            || (0..=params)
                .chain([u32::MAX])
                .any(|i| LLVMGetAttributeCountAtIndex(function, i) != 0)
        {
            return Err("unexpected loan IR function signature");
        }
        if let Some(arg) = arg {
            let parameter = LLVMGetParam(function, 0);
            let ty = LLVMTypeOf(parameter);
            if LLVMGetTypeKind(ty) != LLVMTypeKind::LLVMStructTypeKind
                || LLVMCountStructElementTypes(ty) != 2
                || LLVMIsPackedStruct(ty) != 0
                || !is_int(LLVMStructGetTypeAtIndex(ty, 0), 64)
                || !is_default_ptr(LLVMStructGetTypeAtIndex(ty, 1))
            {
                return Err("unexpected loan IR parameter type");
            }
            values.insert(parameter as usize, arg);
        }
        let mut block = LLVMGetFirstBasicBlock(function);
        let mut previous = std::ptr::null_mut();
        let mut visited = BTreeSet::new();
        let mut steps = 0;
        while !block.is_null() && visited.insert(block as usize) {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                steps += 1;
                if steps > 1024 {
                    return Err("loan IR instruction budget");
                }
                if LLVMHasMetadata(inst) != 0 {
                    return Err("unsupported loan IR instruction metadata");
                }
                let operand = |i| LLVMGetOperand(inst, i);
                let input = |i| read(&values, operand(i));
                let value = match LLVMGetInstructionOpcode(inst) {
                    Op::LLVMAlloca if level == 1 && !self.calls[1] && self.allocation.is_none() => {
                        let ty = LLVMGetAllocatedType(inst);
                        if LLVMGetTypeKind(ty) != LLVMTypeKind::LLVMArrayTypeKind
                            || LLVMGetArrayLength2(ty) != self.expected.initial.len() as u64
                            || !is_int(LLVMGetElementType(ty), 64)
                            || input(0)?.int()? != 1
                            || LLVMGetAlignment(inst) != 8
                            || LLVMGetPointerAddressSpace(LLVMTypeOf(inst)) != 0
                        {
                            return Err("unsupported loan IR alloca");
                        }
                        self.allocation = Some(self.expected.initial.len());
                        Some(Value::Address(0))
                    }
                    Op::LLVMGetElementPtr if level != 0 => {
                        let ty = LLVMGetGEPSourceElementType(inst);
                        let base = input(0)?.address()?;
                        let index = match LLVMGetNumOperands(inst) {
                            2 if is_int(ty, 64) && is_int(LLVMTypeOf(operand(1)), 64) => {
                                input(1)?.int()?
                            }
                            3 if LLVMGetTypeKind(ty) == LLVMTypeKind::LLVMArrayTypeKind
                                && LLVMGetArrayLength2(ty)
                                    == self.expected.initial.len() as u64
                                && is_int(LLVMGetElementType(ty), 64)
                                && is_int(LLVMTypeOf(operand(1)), 64)
                                && is_int(LLVMTypeOf(operand(2)), 64)
                                && base == 0
                                && input(1)?.int()? == 0 =>
                            {
                                input(2)?.int()?
                            }
                            _ => return Err("unsupported loan IR GEP"),
                        };
                        let offset = usize::try_from(index)
                            .ok()
                            .and_then(|n| base.checked_add(n))
                            .filter(|&n| self.allocation.is_some_and(|len| n < len))
                            .ok_or("loan IR GEP outside allocation")?;
                        Some(Value::Address(offset))
                    }
                    Op::LLVMStore if level != 0 => {
                        if !is_int(LLVMTypeOf(operand(0)), 64) || !valid_memory(inst) {
                            return Err("unsupported loan IR store");
                        }
                        let cell = input(1)?.address()?;
                        let bits = input(0)?.int()?;
                        if level == 1 {
                            if self.calls[1]
                                || self.initialized.contains_key(&cell)
                                || self.expected.initial.get(cell).map(|n| *n as u64) != Some(bits)
                            {
                                return Err("loan IR initialization mismatch");
                            }
                        } else {
                            if self.expected.stores.get(self.stores) != Some(&(cell, bits as i64)) {
                                return Err("ordered loan IR store mismatch");
                            }
                            self.stores += 1;
                        }
                        self.initialized.insert(cell, bits);
                        None
                    }
                    Op::LLVMLoad
                        if level == 2 && is_int(LLVMTypeOf(inst), 64) && valid_memory(inst) =>
                    {
                        let cell = input(0)?.address()?;
                        Some(Value::Int(
                            *self
                                .initialized
                                .get(&cell)
                                .ok_or("uninitialized loan IR read")?,
                        ))
                    }
                    Op::LLVMInsertValue if level == 1 && index(inst)? == 1 => {
                        let initial = operand(0);
                        if LLVMGetNumOperands(initial) != 2
                            || LLVMIsUndef(LLVMGetOperand(initial, 1)) == 0
                        {
                            return Err("unsupported loan IR argument aggregate");
                        }
                        let len = read(&values, LLVMGetOperand(initial, 0))?.int()?;
                        Some(Value::Loan(len, input(1)?.address()?))
                    }
                    Op::LLVMExtractValue if level == 2 => {
                        let Value::Loan(len, address) = input(0)? else {
                            return Err("unsupported loan IR parameter aggregate");
                        };
                        Some(match index(inst)? {
                            0 => Value::Int(len),
                            1 => Value::Address(address),
                            _ => return Err("unsupported loan IR aggregate field"),
                        })
                    }
                    Op::LLVMICmp
                        if LLVMGetICmpPredicate(inst) == LLVMIntPredicate::LLVMIntSLT
                            && is_int(LLVMTypeOf(operand(0)), 64) =>
                    {
                        Some(Value::Int(u64::from(
                            (input(0)?.int()? as i64) < (input(1)?.int()? as i64),
                        )))
                    }
                    Op::LLVMAnd if is_int(LLVMTypeOf(inst), 1) => {
                        Some(Value::Int(input(0)?.int()? & input(1)?.int()?))
                    }
                    Op::LLVMPHI if level == 2 && is_int(LLVMTypeOf(inst), 64) => {
                        let incoming = (0..LLVMCountIncoming(inst))
                            .find(|&i| LLVMGetIncomingBlock(inst, i) == previous)
                            .ok_or("no loan IR phi predecessor")?;
                        Some(read(&values, LLVMGetIncomingValue(inst, incoming))?)
                    }
                    Op::LLVMBr if level == 2 => {
                        let edge = match LLVMGetNumSuccessors(inst) {
                            1 => 0,
                            2 => u32::from(read(&values, LLVMGetCondition(inst))?.int()? == 0),
                            _ => return Err("unsupported loan IR branch"),
                        };
                        previous = block;
                        block = LLVMGetSuccessor(inst, edge);
                        break;
                    }
                    Op::LLVMCall if level < 2 => {
                        if self.calls[level]
                            || LLVMGetCalledValue(inst) != self.functions[level + 1]
                            || LLVMGetNumArgOperands(inst) != level as u32
                            || LLVMGetNumOperands(inst) != level as i32 + 1
                            || LLVMGetInstructionCallConv(inst) != 0
                            || (0..=level as u32)
                                .chain([u32::MAX])
                                .any(|i| LLVMGetCallSiteAttributeCount(inst, i) != 0)
                            || !is_int(LLVMTypeOf(inst), 64)
                        {
                            return Err("loan IR call not unique and internal");
                        }
                        let arg = if level == 1 {
                            let arg = read(&values, LLVMGetArgOperand(inst, 0))?;
                            if !matches!(arg, Value::Loan(len, 0) if len == self.expected.initial.len() as u64)
                                || self.initialized.len() != self.expected.initial.len()
                            {
                                return Err(
                                    "loan IR call does not receive the initialized allocation",
                                );
                            }
                            Some(arg)
                        } else {
                            None
                        };
                        self.calls[level] = true;
                        Some(Value::Int(self.run(level + 1, arg)?))
                    }
                    Op::LLVMTrunc
                        if level == 0
                            && is_int(LLVMTypeOf(inst), 32)
                            && is_int(LLVMTypeOf(operand(0)), 64) =>
                    {
                        Some(Value::Int(input(0)?.int()? as u32 as u64))
                    }
                    Op::LLVMRet => {
                        if LLVMGetNumOperands(inst) != 1
                            || !is_int(LLVMTypeOf(operand(0)), if level == 0 { 32 } else { 64 })
                        {
                            return Err("unsupported loan IR return");
                        }
                        let result = input(0)?.int()?;
                        if level != 0
                            && (result != self.expected.result as u64
                                || self.stores != self.expected.stores.len())
                        {
                            return Err("loan IR return or write count mismatch");
                        }
                        return Ok(result);
                    }
                    _ => return Err("unsupported reachable loan IR instruction"),
                };
                if let Some(value) = value {
                    values.insert(inst as usize, value);
                }
                inst = LLVMGetNextInstruction(inst);
            }
        }
        Err("loan IR path did not return")
    }
}

unsafe fn is_int(ty: LLVMTypeRef, bits: u32) -> bool {
    LLVMGetTypeKind(ty) == LLVMTypeKind::LLVMIntegerTypeKind && LLVMGetIntTypeWidth(ty) == bits
}

unsafe fn is_default_ptr(ty: LLVMTypeRef) -> bool {
    LLVMGetTypeKind(ty) == LLVMTypeKind::LLVMPointerTypeKind && LLVMGetPointerAddressSpace(ty) == 0
}

unsafe fn valid_memory(inst: LLVMValueRef) -> bool {
    LLVMGetVolatile(inst) == 0
        && LLVMGetOrdering(inst) == llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingNotAtomic
        && LLVMGetAlignment(inst) <= 8
}

unsafe fn index(inst: LLVMValueRef) -> Check<u32> {
    if LLVMGetNumIndices(inst) != 1 {
        return Err("unsupported nested loan IR aggregate");
    }
    Ok(*LLVMGetIndices(inst))
}
