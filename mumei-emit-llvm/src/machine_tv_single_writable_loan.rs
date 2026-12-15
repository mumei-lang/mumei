//! Independent replay for a closed, no-input Linux x86-64 SysV call slice.

use super::{
    branch_target_displacement, disassemble, parse_integer, parse_register, split_operands,
};
use std::collections::{BTreeMap, BTreeSet};

#[path = "machine_tv_single_writable_loan_ir.rs"]
mod ir;

pub use ir::check_ir;

type Check<T> = Result<T, &'static str>;
const RSP: usize = 4;
const SAVED: [usize; 6] = [3, 5, 12, 13, 14, 15];
const MAX_FRAME: i64 = 512;

pub struct Function<'a> {
    pub address: u64,
    pub bytes: &'a [u8],
}

pub struct Expectation<'a> {
    pub initial: &'a [i64],
    pub stores: &'a [(usize, i64)],
    pub result: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LoanInspection {
    /// Interval relative to the wrapper's entry stack pointer.
    pub offset: i64,
    pub bytes: u64,
    pub alignment: u64,
    pub callee: u64,
    /// Ordered callee writes: instruction address and stack-relative offset.
    pub writes: Vec<(u64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Unknown,
    Saved(usize),
    Bits(u64),
    Stack(i64),
    Return(u64),
    EntryReturn,
}

struct Replay<'a> {
    functions: [Function<'a>; 3],
    expected: Expectation<'a>,
    regs: [Value; 16],
    memory: BTreeMap<i64, Value>,
    flags: Option<(bool, bool)>,
    loan: Option<(i64, i64)>,
    loan_live: bool,
    writes: Vec<(u64, i64)>,
    calls: [bool; 2],
}

pub fn inspect(
    wrapper: Function<'_>,
    caller: Function<'_>,
    callee: Function<'_>,
    expected: Expectation<'_>,
) -> Check<LoanInspection> {
    if !(1..=32).contains(&expected.initial.len()) || !(1..=32).contains(&expected.stores.len()) {
        return Err("loan size or write count outside profile");
    }
    let mut ranges = Vec::new();
    for function in [&wrapper, &caller, &callee] {
        if function.bytes.is_empty() || function.bytes.len() > 4096 {
            return Err("function size outside loan profile");
        }
        let end = function
            .address
            .checked_add(function.bytes.len() as u64)
            .ok_or("function address wraps")?;
        if ranges
            .iter()
            .any(|&(lo, hi)| function.address < hi && lo < end)
        {
            return Err("overlapping loan functions");
        }
        ranges.push((function.address, end));
    }
    // Entry data is arbitrary except for the ABI stack relation.
    // A branch is traversable only when its condition is constant in
    // this abstract state, so each accepted slice has one feasible path.
    let mut replay = Replay {
        functions: [wrapper, caller, callee],
        expected,
        regs: [Value::Unknown; 16],
        memory: BTreeMap::from([(0, Value::EntryReturn)]),
        flags: None,
        loan: None,
        loan_live: false,
        writes: Vec::new(),
        calls: [false; 2],
    };
    replay.regs[RSP] = Value::Stack(0);
    for r in SAVED {
        replay.regs[r] = Value::Saved(r);
    }
    replay.run(0, Value::EntryReturn)?;
    if replay.calls != [true; 2]
        || replay.reg("%eax")? != Value::Bits(replay.expected.result as u32 as u64)
    {
        return Err("wrapper result or call count mismatch");
    }
    let (offset, end) = replay.loan.ok_or("missing loan")?;
    Ok(LoanInspection {
        offset,
        bytes: (end - offset) as u64,
        alignment: 8,
        callee: replay.functions[2].address,
        writes: replay.writes,
    })
}

impl Replay<'_> {
    fn sp(&self) -> i64 {
        let Value::Stack(sp) = self.regs[RSP] else {
            unreachable!("only set_sp writes rsp")
        };
        sp
    }

    fn set_sp(&mut self, sp: i64) -> Check<()> {
        if !(-MAX_FRAME..=0).contains(&sp) || sp % 8 != 0 {
            return Err("stack adjustment outside verified envelope");
        }
        self.regs[RSP] = Value::Stack(sp);
        Ok(())
    }

    fn reg(&self, operand: &str) -> Check<Value> {
        let (id, width) = parse_register(operand).ok_or("unsupported register")?;
        match (self.regs[id], width) {
            (value, 64) => Ok(value),
            (Value::Bits(value), 32) => Ok(Value::Bits(value & u64::from(u32::MAX))),
            (Value::Bits(value), 8) => Ok(Value::Bits(value & u64::from(u8::MAX))),
            (Value::Unknown, _) => Ok(Value::Unknown),
            _ => Err("unsupported partial pointer or register access"),
        }
    }

    fn put(&mut self, operand: &str, value: Value, expected_width: u32) -> Check<()> {
        let (id, width) = parse_register(operand).ok_or("unsupported register destination")?;
        if id == RSP || width != expected_width {
            return Err("unsupported register destination");
        }
        self.regs[id] = match (width, value) {
            (64, value) => value,
            (32, Value::Bits(n)) => Value::Bits(n & u64::from(u32::MAX)),
            _ => return Err("unsupported partial register write"),
        };
        Ok(())
    }

    fn address(&self, operand: &str) -> Check<i64> {
        let (displacement, base) = operand.split_once('(').ok_or("unsupported address")?;
        let base = base.strip_suffix(')').ok_or("unsupported address")?;
        let Value::Stack(base) = self.reg(base)? else {
            return Err("untracked pointer provenance");
        };
        let disp = if displacement.is_empty() {
            0
        } else {
            let disp = parse_integer(displacement).ok_or("unsupported displacement")? as i64;
            i32::try_from(disp).map_err(|_| "unsupported displacement")? as i64
        };
        base.checked_add(disp).ok_or("address wraps")
    }

    fn push(&mut self, value: Value) -> Check<()> {
        let slot = self.sp() - 8;
        self.set_sp(slot)?;
        self.memory.insert(slot, value);
        Ok(())
    }

    fn bind_loan(&mut self, frame_end: i64, initialized: &BTreeSet<i64>) -> Check<()> {
        let [Value::Stack(base), Value::Bits(len)] = self.regs[6..8] else {
            return Err("loan ABI arguments lack stack provenance or constant length");
        };
        if len != self.expected.initial.len() as u64 {
            return Err("loan ABI length mismatch");
        }
        let end = base.checked_add(len as i64 * 8).ok_or("loan wraps")?;
        if base < self.sp() || end > frame_end || base % 8 != 0 {
            return Err("loan is not an aligned live caller allocation");
        }
        let slots = (base..end).step_by(8).collect::<BTreeSet<_>>();
        if &slots != initialized
            || slots
                .iter()
                .zip(self.expected.initial)
                .any(|(slot, n)| self.memory.get(slot) != Some(&Value::Bits(*n as u64)))
        {
            return Err("loan initialization mismatch");
        }
        self.loan = Some((base, end));
        self.loan_live = true;
        Ok(())
    }

    fn run(&mut self, level: usize, return_value: Value) -> Check<()> {
        let func = &self.functions[level];
        let address = func.address;
        let size = func.bytes.len() as u64;
        let decoded = disassemble(func.bytes, address).map_err(|_| "loan disassembly failed")?;
        let boundaries = decoded
            .iter()
            .enumerate()
            .map(|(i, insn)| (insn.offset, i))
            .collect::<BTreeMap<_, _>>();
        let entry = self.sp();
        let saved = SAVED.map(|r| self.regs[r]);
        let mut initialized = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut i = 0;
        loop {
            let insn = decoded.get(i).ok_or("fell off loan function")?;
            if !visited.insert(i) {
                return Err("cyclic loan path");
            }
            let next = decoded.get(i + 1).map_or(size, |n| n.offset);
            let pc = address + insn.offset;
            let target = || {
                let disp =
                    branch_target_displacement(insn).ok_or("not a direct control transfer")?;
                (address + next)
                    .checked_add_signed(disp)
                    .ok_or("control transfer wraps")
            };
            let operands = split_operands(&insn.operands);
            match (insn.mnemonic.as_str(), operands.as_slice()) {
                ("pushq", ["%rax"]) if level == 0 && i == 0 => self.push(self.regs[0])?,
                ("popq", ["%rcx"]) if level == 0 && self.calls[0] && self.sp() == entry - 8 => {
                    self.regs[1] = self
                        .memory
                        .remove(&self.sp())
                        .ok_or("missing wrapper stack word")?;
                    self.set_sp(entry)?;
                }
                ("subq", [imm, "%rsp"]) if level == 1 && i == 0 => {
                    let n = immediate(imm)?;
                    if n == 0 || n > MAX_FRAME as u64 {
                        return Err("unsupported caller allocation");
                    }
                    self.set_sp(entry - n as i64)?;
                    self.flags = None;
                }
                ("addq", [imm, "%rsp"]) if level == 1 && self.calls[1] => {
                    let n = immediate(imm)?;
                    if n != (entry - self.sp()) as u64 || n == 0 {
                        return Err("caller did not restore its frame");
                    }
                    self.set_sp(entry)?;
                    self.flags = None;
                }
                ("leaq", [src, "%rsi"])
                    if level == 1 && !self.calls[1] && src.ends_with("(%rsp)") =>
                {
                    let base = self.address(src)?;
                    if base < self.sp() || base >= entry {
                        return Err("loan pointer outside live caller allocation");
                    }
                    self.put("%rsi", Value::Stack(base), 64)?;
                }
                ("movq" | "movabsq" | "movl", [src, dst]) => {
                    let width = if insn.mnemonic == "movl" { 32 } else { 64 };
                    let value = if src.starts_with('$') {
                        Value::Bits(immediate(src)?)
                    } else if let Some((_, register_width)) = parse_register(src) {
                        if register_width != width {
                            return Err("move source width mismatch");
                        }
                        let value = self.reg(src)?;
                        if matches!(value, Value::Stack(_)) {
                            return Err("loan pointer copied or escaped");
                        }
                        value
                    } else {
                        if level != 2 || width != 64 {
                            return Err("unsupported memory load");
                        }
                        let slot = self.address(src)?;
                        self.loan_slot(slot)?;
                        *self.memory.get(&slot).ok_or("uninitialized loan read")?
                    };
                    if parse_register(dst).is_some() {
                        self.put(dst, value, width)?;
                    } else {
                        if width != 64 || !matches!(value, Value::Bits(_)) {
                            return Err("unsupported memory store width or value");
                        }
                        let slot = self.address(dst)?;
                        match level {
                            1 if !self.calls[1]
                                && slot >= self.sp()
                                && slot.checked_add(8).is_some_and(|end| end <= entry)
                                && slot % 8 == 0
                                && initialized.insert(slot) => {}
                            2 => {
                                let cell = self.loan_slot(slot)?;
                                let Value::Bits(bits) = value else {
                                    return Err("non-scalar loan store");
                                };
                                if self.expected.stores.get(self.writes.len())
                                    != Some(&(cell, bits as i64))
                                {
                                    return Err("ordered loan store mismatch");
                                }
                                self.writes.push((pc, slot));
                            }
                            _ => return Err("write outside permitted frame or initialization"),
                        }
                        self.memory.insert(slot, value);
                    }
                }
                ("xorl", [src, dst]) if src == dst => {
                    self.put(dst, Value::Bits(0), 32)?;
                    self.flags = Some((true, false));
                }
                ("testq" | "testl" | "testb", [lhs, rhs]) => {
                    let width = match insn.mnemonic.as_str() {
                        "testq" => 64,
                        "testl" => 32,
                        _ => 8,
                    };
                    let read = |operand| {
                        if parse_register(operand).map(|(_, w)| w) != Some(width) {
                            return Err("test operand width outside profile");
                        }
                        let Value::Bits(n) = self.reg(operand)? else {
                            return Err("unknown branch flags");
                        };
                        Ok(n)
                    };
                    let n = read(lhs)? & read(rhs)?;
                    self.flags = Some((n == 0, n & (1 << (width - 1)) != 0));
                }
                ("jle" | "jge" | "jl" | "jg" | "je" | "jne" | "jmp", [_]) => {
                    let offset = target()?
                        .checked_sub(address)
                        .ok_or("branch outside function")?;
                    let dest = *boundaries
                        .get(&offset)
                        .ok_or("branch not on instruction boundary")?;
                    if dest <= i {
                        return Err("backward branch outside loan profile");
                    }
                    let taken = if insn.mnemonic == "jmp" {
                        true
                    } else {
                        let (zero, sign) = self.flags.ok_or("unknown branch flags")?;
                        match insn.mnemonic.as_str() {
                            "jle" => zero || sign,
                            "jge" => !sign,
                            "jl" => sign,
                            "jg" => !zero && !sign,
                            "je" => zero,
                            _ => !zero,
                        }
                    };
                    if taken {
                        i = dest;
                        continue;
                    }
                }
                ("callq", [_]) if level < 2 => {
                    if self.calls[level] || target()? != self.functions[level + 1].address {
                        return Err("loan call not unique and internal");
                    }
                    if (8 + self.sp()) % 16 != 0 {
                        return Err("misaligned call frame");
                    }
                    if level == 1 {
                        self.bind_loan(entry, &initialized)?;
                    }
                    self.calls[level] = true;
                    let ret = Value::Return(address + next);
                    self.push(ret)?;
                    self.flags = None;
                    self.run(level + 1, ret)?;
                    if level == 1 {
                        self.loan_live = false;
                    }
                    self.flags = None;
                }
                ("retq", []) => {
                    if self.sp() != entry
                        || self.memory.get(&entry) != Some(&return_value)
                        || SAVED.map(|r| self.regs[r]) != saved
                    {
                        return Err("invalid return or callee-saved state");
                    }
                    if level == 2
                        && (self.writes.len() != self.expected.stores.len()
                            || self.regs[0] != Value::Bits(self.expected.result as u64))
                    {
                        return Err("callee return or write count mismatch");
                    }
                    if level == 1
                        && (self.loan_live
                            || self.regs[0] != Value::Bits(self.expected.result as u64))
                    {
                        return Err("caller result or lifetime mismatch");
                    }
                    if level != 0 {
                        self.memory.remove(&entry);
                        self.set_sp(entry + 8)?;
                    }
                    return Ok(());
                }
                _ => return Err("unsupported reachable loan instruction"),
            }
            i += 1;
        }
    }

    fn loan_slot(&self, slot: i64) -> Check<usize> {
        if !self.loan_live {
            return Err("loan is not live");
        }
        let (base, end) = self.loan.ok_or("loan is not live")?;
        if slot < base || slot % 8 != 0 || slot.checked_add(8).is_none_or(|stop| stop > end) {
            return Err("access outside aligned loan bounds");
        }
        Ok(((slot - base) / 8) as usize)
    }
}

fn immediate(operand: &str) -> Check<u64> {
    operand
        .strip_prefix('$')
        .and_then(parse_integer)
        .ok_or("invalid immediate operand")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Addresses are arbitrary; only the relative distances determine calls.
    const WRAPPER: &[u8] = &[0x50, 0xe8, 0x0a, 0, 0, 0, 0x59, 0xc3];
    const CALLER: &[u8] = &[
        0x48, 0x83, 0xec, 0x18, // sub $24, rsp
        0x48, 0xc7, 0x44, 0x24, 0x08, 0, 0, 0, 0, // initialize first word
        0x48, 0xc7, 0x44, 0x24, 0x10, 9, 0, 0, 0, // initialize second word
        0x48, 0x8d, 0x74, 0x24, 0x08, // lea 8(rsp), rsi
        0xbf, 2, 0, 0, 0, // length
        0xe8, 0x4b, 0, 0, 0, // call callee
        0x48, 0x83, 0xc4, 0x18, 0xc3, // restore and return
    ];
    const CALLEE: &[u8] = &[
        0x48, 0x85, 0xff, // test rdi, rdi
        0x7e, 0x0a, // jle to return
        0x48, 0xc7, 0x06, 7, 0, 0, 0, // authorized store
        0x48, 0x8b, 0x06, // load result
        0xc3,
    ];

    fn check(wrapper: &[u8], caller: &[u8], callee: &[u8]) -> Check<LoanInspection> {
        inspect(
            Function {
                address: 0x100,
                bytes: wrapper,
            },
            Function {
                address: 0x110,
                bytes: caller,
            },
            Function {
                address: 0x180,
                bytes: callee,
            },
            Expectation {
                initial: &[0, 9],
                stores: &[(0, 7)],
                result: 7,
            },
        )
    }

    #[test]
    fn checks_closed_call_and_exact_write() {
        let report = check(WRAPPER, CALLER, CALLEE).unwrap();
        assert_eq!(report.offset, -32);
        assert_eq!(report.bytes, 16);
        assert_eq!(report.writes, [(0x185, -32)]);
    }

    #[test]
    fn rejects_bad_machine_paths_and_transient_writes() {
        for (prefix, error) in [
            (
                &[0x48, 0xc7, 0x46, 0x10, 9, 0, 0, 0][..],
                "access outside aligned loan bounds",
            ),
            (
                &[
                    0x48, 0xc7, 0x46, 0x10, 0, 0, 0, 0, 0x48, 0xc7, 0x46, 0x10, 9, 0, 0, 0,
                ],
                "access outside aligned loan bounds",
            ),
            (
                &[0x48, 0xc7, 0x46, 0x01, 7, 0, 0, 0],
                "access outside aligned loan bounds",
            ),
            (
                &[0x48, 0xc7, 0x04, 0x24, 7, 0, 0, 0],
                "access outside aligned loan bounds",
            ),
            (&[0x48, 0x89, 0x36], "loan pointer copied or escaped"),
            (&[0x48, 0x89, 0xf2], "loan pointer copied or escaped"),
            (&[0x48, 0x85, 0xd2], "unknown branch flags"),
            (&[0x75, 0x00], "unknown branch flags"),
            (&[0xeb, 0x01], "branch not on instruction boundary"),
            (&[0xeb, 0xfe], "backward branch outside loan profile"),
            (&[0x90], "unsupported reachable loan instruction"),
            (&[0xff, 0xd6], "unsupported reachable loan instruction"),
        ] {
            assert_eq!(
                check(WRAPPER, CALLER, &[prefix, CALLEE].concat()),
                Err(error),
                "{prefix:x?}"
            );
        }
        assert_eq!(
            check(WRAPPER, CALLER, &[0xb8, 7, 0, 0, 0, 0xc3]),
            Err("callee return or write count mismatch")
        );
        let mut changed = CALLEE.to_vec();
        changed[8] = 8;
        assert_eq!(
            check(WRAPPER, CALLER, &changed),
            Err("ordered loan store mismatch")
        );
        let mut changed = CALLEE.to_vec();
        changed.pop();
        assert_eq!(
            check(WRAPPER, CALLER, &changed),
            Err("branch not on instruction boundary")
        );
    }

    #[test]
    fn rejects_bad_frame_lifetime_and_target() {
        for (index, byte, error) in [
            (8, 3, "write outside permitted frame or initialization"),
            (17, 24, "write outside permitted frame or initialization"),
            (26, 0x10, "loan is not an aligned live caller allocation"),
            (26, 0x09, "loan is not an aligned live caller allocation"),
            (26, 0x80, "loan pointer outside live caller allocation"),
            (33, 0x4c, "loan call not unique and internal"),
            (40, 0x10, "caller did not restore its frame"),
        ] {
            let mut caller = CALLER.to_vec();
            caller[index] = byte;
            assert_eq!(check(WRAPPER, &caller, CALLEE), Err(error), "{index}");
        }
        let mut wrapper = WRAPPER.to_vec();
        wrapper[2] = 0x09;
        assert_eq!(
            check(&wrapper, CALLER, CALLEE),
            Err("loan call not unique and internal")
        );
        assert_eq!(
            inspect(
                Function {
                    address: u64::MAX,
                    bytes: WRAPPER
                },
                Function {
                    address: 0x110,
                    bytes: CALLER
                },
                Function {
                    address: 0x180,
                    bytes: CALLEE
                },
                Expectation {
                    initial: &[0, 9],
                    stores: &[(0, 7)],
                    result: 7
                },
            ),
            Err("function address wraps")
        );
    }
}
