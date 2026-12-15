use super::*;
use core::arch::asm;
use mumei_core::semantic_contract::{encode_pure_i64_module, RefinedAdmission};
use std::mem::offset_of;
use z3::{Config, SatResult, Solver};

#[path = "machine_tv_byte_alias_oracle.rs"]
mod byte_alias_oracle;
#[path = "machine_tv_decode_semantics.rs"]
pub(super) mod decode_semantics;

const GPRS: [usize; 6] = [0, 1, 2, 6, 7, 8]; // rax, rcx, rdx, rsi, rdi, r8
const CF: u64 = 1 << 0;
const PF: u64 = 1 << 2;
const ZF: u64 = 1 << 6;
const SF: u64 = 1 << 7;
const OF: u64 = 1 << 11;
const STATUS: u64 = CF | ZF | SF | OF;

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Snapshot {
    gpr: [u64; 6],
    xmm: [[u64; 2]; 2],
    incoming: u64,
    local: u64,
    flags_before: u64,
    flags_after: u64,
    rsp_delta: i64,
}

pub(super) struct Probe<'ctx> {
    input: Snapshot,
    symbolic_registers: Option<Vec<BV<'ctx>>>,
    initial_input_memory: Option<Array<'ctx>>,
    end: usize,
    local_at: Option<usize>,
    flags_before: Option<FlagState<'ctx>>,
    final_state: Option<MachineState<'ctx>>,
    local: Option<BV<'ctx>>,
}

impl<'ctx> Probe<'ctx> {
    fn symbolic(end: usize, context: &'ctx Context) -> Self {
        let symbolic_registers = (0..16)
            .map(|index| {
                BV::fresh_const(
                    context,
                    &format!("independent_initial_register_{index}"),
                    64,
                )
            })
            .collect();
        Self {
            input: Snapshot::default(),
            symbolic_registers: Some(symbolic_registers),
            initial_input_memory: None,
            end,
            local_at: None,
            flags_before: None,
            final_state: None,
            local: None,
        }
    }
}

impl<'ctx> LiftObserver<'ctx> for Probe<'ctx> {
    fn seed_registers(
        &self,
        registers: &mut [BV<'ctx>],
        xmm: &mut [BV<'ctx>],
        context: &'ctx Context,
    ) {
        if let Some(symbolic) = &self.symbolic_registers {
            for (register, value) in registers.iter_mut().zip(symbolic) {
                *register = value.clone();
            }
            return;
        }
        for (index, value) in GPRS.into_iter().zip(self.input.gpr) {
            registers[index] = BV::from_u64(context, value, 64);
        }
        for (register, [low, high]) in xmm.iter_mut().zip(self.input.xmm) {
            *register = BV::from_u64(context, high, 64).concat(&BV::from_u64(context, low, 64));
        }
    }

    fn seed_stack_arguments(
        &self,
        spilled: &[(usize, bool)],
        arguments: &mut [BV<'ctx>],
        context: &'ctx Context,
    ) {
        if let [(index, _)] = spilled {
            arguments[*index] = BV::from_u64(context, self.input.incoming, 64);
        } else {
            assert!(
                spilled.is_empty(),
                "fixture has more than one incoming slot"
            );
        }
    }

    fn observe(&mut self, index: usize, state: &MachineState<'ctx>) {
        if index == 0 && self.symbolic_registers.is_some() {
            self.initial_input_memory
                .get_or_insert_with(|| state.input_memory.clone());
        }
        if index == 1 {
            assert!(self.flags_before.replace(state.flags.clone()).is_none());
        }
        if index == self.end {
            assert!(self.final_state.replace(state.clone()).is_none());
        }
        if Some(index) == self.local_at {
            let value = state.stack.iter().find(|(offset, _)| *offset == -8);
            self.local = value.map(|(_, value)| value.clone());
        }
    }
}

// Reserve space below Rust's red zone and restore RSP and MXCSR before
// returning to Rust. The snippets are compile-time strings, and the only
// memory they use is the private stack area and the two Snapshot pointers.
macro_rules! cpu {
    ($input:expr; $($line:expr),* $(; capture_then $pop:literal)? $(,)?) => {{
        let input: &Snapshot = $input;
        let mut output = Snapshot::default();
        // SAFETY: both pointers are live, all clobbers are declared, and the
        // test snippets use only the registers/stack slots set up here.
        unsafe {
            asm!(
                "leaq -160(%rsp), %rsp",
                "movq %rsp, %r11",
                "stmxcsr 16(%rsp)",
                "movl $0x1f80, 24(%rsp)",
                "ldmxcsr 24(%rsp)",
                "movq {incoming}({input}), %r10",
                "movq %r10, 8(%rsp)",
                "movq 0({input}), %rax",
                "movq 8({input}), %rcx",
                "movq 16({input}), %rdx",
                "movq 24({input}), %rsi",
                "movq 32({input}), %rdi",
                "movq 40({input}), %r8",
                "movups {xmm0}({input}), %xmm0",
                "movups {xmm1}({input}), %xmm1",
                "cmpq %rdi, %rcx",
                "pushfq",
                "popq %r10",
                "movq %r10, {flags_before}({output})",
                "movq $0, %r10",
                $($line,)*
                $(
                    "movq (%rsp), %r10",
                    $pop,
                )?
                "movq %r10, {local}({output})",
                "pushfq",
                "popq %r10",
                "movq %r10, {flags_after}({output})",
                "movq 8(%r11), %r10",
                "movq %r10, {incoming}({output})",
                "movq %rsp, %r10",
                "subq %r11, %r10",
                "movq %r10, {rsp_delta}({output})",
                "movq %rax, 0({output})",
                "movq %rcx, 8({output})",
                "movq %rdx, 16({output})",
                "movq %rsi, 24({output})",
                "movq %rdi, 32({output})",
                "movq %r8, 40({output})",
                "movups %xmm0, {xmm0}({output})",
                "movups %xmm1, {xmm1}({output})",
                "ldmxcsr 16(%r11)",
                "leaq 160(%r11), %rsp",
                input = in(reg) input,
                output = in(reg) &mut output,
                xmm0 = const offset_of!(Snapshot, xmm),
                xmm1 = const offset_of!(Snapshot, xmm) + 16,
                incoming = const offset_of!(Snapshot, incoming),
                local = const offset_of!(Snapshot, local),
                flags_before = const offset_of!(Snapshot, flags_before),
                flags_after = const offset_of!(Snapshot, flags_after),
                rsp_delta = const offset_of!(Snapshot, rsp_delta),
                out("rax") _, out("rcx") _, out("rdx") _, out("rsi") _,
                out("rdi") _, out("r8") _, out("r10") _, out("r11") _,
                out("xmm0") _, out("xmm1") _,
                options(att_syntax),
            );
        }
        output
    }};
}

#[derive(Clone, Copy)]
enum Flags {
    All,
    Float,
    Zero,
    IncDec,
    Unmodeled,
    ShiftCl,
    ShiftImm(u8),
}

impl Flags {
    fn mask(self, input: &Snapshot) -> u64 {
        match self {
            Self::All => STATUS,
            Self::Float => STATUS | PF,
            Self::Zero => ZF,
            // inc/dec never update CF in hardware, so the modeled mask
            // covers exactly the flags they do set: SF/ZF/OF (PF is not
            // modeled by the production condition decoder).
            Self::IncDec => SF | ZF | OF,
            Self::Unmodeled => 0,
            Self::ShiftCl if input.gpr[1] & 63 == 0 => STATUS,
            Self::ShiftImm(count) if count & 63 == 0 => STATUS,
            Self::ShiftCl | Self::ShiftImm(_) => ZF,
        }
    }
}

fn flags_bits(flags: &FlagState<'_>, context: &Context) -> Option<(u64, u64)> {
    let condition = |suffix| {
        condition_for_flags(flags, suffix, context)
            .ok()?
            .simplify()
            .as_bool()
    };
    let bit = |value, mask| if value { mask } else { 0 };
    match flags {
        FlagState::Unknown => Some((0, 0)),
        FlagState::ZeroFlagResult { .. } => Some((ZF, bit(condition("e")?, ZF))),
        FlagState::IncDecResult { .. } => {
            let sign = condition("s")?;
            let overflow = sign != condition("l")?;
            Some((
                SF | ZF | OF,
                bit(condition("e")?, ZF) | bit(sign, SF) | bit(overflow, OF),
            ))
        }
        _ => {
            let sign = condition("s")?;
            // The production condition decoder exposes SF and SF xor OF.
            let overflow = sign != condition("l")?;
            let mut mask = STATUS;
            let mut bits = bit(condition("b")?, CF)
                | bit(condition("e")?, ZF)
                | bit(sign, SF)
                | bit(overflow, OF);
            if matches!(flags, FlagState::FloatCompare { .. }) {
                mask |= PF;
                bits |= bit(condition("p")?, PF);
            }
            Some((mask, bits))
        }
    }
}

fn instructions(code: &[&str]) -> Vec<Instruction> {
    std::iter::once("cmpq %rdi, %rcx")
        .chain(code.iter().copied())
        .chain(std::iter::once("retq"))
        .enumerate()
        .map(|(offset, asm)| {
            let (mnemonic, operands) = asm.split_once(' ').unwrap_or((asm, ""));
            Instruction {
                offset: offset as u64,
                mnemonic: mnemonic.into(),
                operands: operands.into(),
            }
        })
        .collect()
}

fn decode_replay_sections() -> [Vec<u8>; 3] {
    let sections: Vec<_> = include_str!("machine_tv_decode_replay.hex")
        .split("\n\n")
        .map(|section| {
            section
                .split_ascii_whitespace()
                .flat_map(|line| {
                    assert_eq!(line.len() % 2, 0, "whole bytes in replay fixture");
                    (0..line.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&line[i..i + 2], 16).expect("hex byte"))
                })
                .collect()
        })
        .collect();
    sections.try_into().expect("three replay sections")
}

#[test]
fn real_byte_decode_replay_matches_scalar_and_sib_records() {
    let [fixture, _, _] = decode_replay_sections();
    let decoded = disassemble(&fixture, 0x1000).expect("decode assembled replay section");
    let expected: Vec<_> = include_str!("machine_tv_decode_replay.ll")
        .lines()
        .filter_map(|line| line.strip_prefix("module asm \"")?.strip_suffix('"'))
        .filter(|line| !line.starts_with('.') && !line.ends_with(':'))
        .collect();
    assert_eq!(decoded.len(), expected.len());
    for (actual, assembly) in decoded.iter().zip(expected) {
        let canonical = match assembly {
            "je 1f" => "je 0",
            "movq (%rsi,%rcx,1), %rax" => "movq (%rsi,%rcx), %rax",
            "movq 8(%r8,%rsi,1), %rax" => "movq 8(%r8,%rsi), %rax",
            _ => assembly,
        };
        let (mnemonic, operands) = canonical.split_once(' ').unwrap_or((canonical, ""));
        assert_eq!(actual.mnemonic, mnemonic, "{assembly} at {}", actual.offset);
        assert_eq!(actual.operands, operands, "{assembly} at {}", actual.offset);
    }
}

#[test]
fn real_byte_decode_replay_matches_independent_scale_one_semantics() {
    fn lift_probe<'ctx>(
        instructions: &[Instruction],
        function_size: u64,
        model: &PureI64Body<'ctx>,
        context: &'ctx Context,
        probe: &mut Probe<'ctx>,
    ) {
        let lifted = lift_inner(
            instructions,
            function_size,
            model,
            &BTreeMap::new(),
            context,
            Some(probe),
        )
        .expect("decoded load is admitted");
        assert_eq!(lifted.paths.len(), 1);
        assert!(lifted.paths[0].path_conditions.is_empty());
    }

    let [_, scale_eight, scale_one] = decode_replay_sections();
    let context = Context::new(&Config::new());
    let suite = Suite::new(&context, ReturnClass::I64);
    for (bytes, expected, ret_offset, is_scale_one) in [
        (&scale_eight, "16(%rdi,%rsi,8), %rax", 5, false),
        (&scale_one, "(%rdi,%rsi), %rax", 4, true),
    ] {
        let decoded = disassemble(bytes, 0x2000).expect("decode generated load");
        let [load, ret] = decoded.as_slice() else {
            panic!("expected one generated load and retq: {decoded:?}");
        };
        assert_eq!((load.offset, load.mnemonic.as_str()), (0, "movq"));
        assert_eq!(load.operands, expected);
        assert_eq!((ret.offset, ret.mnemonic.as_str()), (ret_offset, "retq"));
        let mut probe = Probe::symbolic(1, &context);
        lift_probe(
            &decoded,
            bytes.len() as u64,
            &suite.model,
            &context,
            &mut probe,
        );
        let state = probe.final_state.unwrap();
        assert!(state.used_input_memory);
        if !is_scale_one {
            continue;
        }
        let registers = probe.symbolic_registers.unwrap();
        let memory = probe.initial_input_memory.unwrap();
        let expected = memory
            .select(&registers[7].bvadd(&registers[6]))
            .as_bv()
            .unwrap();
        assert_proved_equal(
            &context,
            &state.registers[0],
            &expected,
            "real-byte scale 1",
        );

        let wrong = memory.select(&registers[7]).as_bv().unwrap();
        let solver = Solver::new(&context);
        solver.assert(&state.registers[0]._eq(&wrong).not());
        assert_eq!(solver.check(), SatResult::Sat, "dropping the index");

        let mut explicit = decoded;
        explicit[0].operands = "(%rdi,%rsi,1), %rax".into();
        let mut explicit_probe = Probe::symbolic(1, &context);
        explicit_probe.symbolic_registers = Some(registers);
        lift_probe(
            &explicit,
            bytes.len() as u64,
            &suite.model,
            &context,
            &mut explicit_probe,
        );
        let explicit_memory = explicit_probe.initial_input_memory.unwrap();
        let explicit_value = &explicit_probe.final_state.unwrap().registers[0];
        let solver = Solver::new(&context);
        solver.assert(&memory._eq(&explicit_memory));
        assert_eq!(solver.check(), SatResult::Sat, "shared entry memory");
        solver.assert(&state.registers[0]._eq(explicit_value).not());
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "explicit scale equivalence"
        );
    }
}

#[test]
fn omitted_sib_scale_only_normalizes_existing_scale_one_operands() {
    let context = Context::new(&Config::new());
    let model = array_fixture_model(&context);
    for disp in ["", "0", "8", "0x10", "2147483640"] {
        for (base, index) in [("%rdi", "%rsi"), ("%rsi", "%rcx"), ("%r8", "%r12")] {
            let (omitted, explicit) = (
                format!("{disp}({base},{index})"),
                format!("{disp}({base},{index},1)"),
            );
            let a = parse_input_memory_operand(&omitted).expect(&omitted);
            let b = parse_input_memory_operand(&explicit).expect(&explicit);
            assert_eq!(
                (a.displacement, a.base, a.index),
                (b.displacement, b.base, b.index)
            );
        }
    }
    for operand in [
        "(,%rcx)",
        "(,%rcx,1)",
        "(%rsi,)",
        "(%rsi,,1)",
        "(%rsi,%rcx,)",
        "(%rsi,%rcx,1,1)",
        "(%rsi,%rcx,0)",
        "(%rsi,%rcx,3)",
        "(%rsi,%rcx,16)",
        "(%rsi,%rsp)",
        "(%rsi,%rsp,1)",
        "(%rsp,%rsi)",
        "(%rsp,%rsi,1)",
        "(%esi,%rcx)",
        "(%esi,%rcx,1)",
        "(%rsi,%ecx)",
        "(%rsi,%ecx,1)",
        "4(%rsi,%rcx)",
        "4(%rsi,%rcx,1)",
        "-8(%rsi,%rcx)",
        "-8(%rsi,%rcx,1)",
    ] {
        assert!(parse_input_memory_operand(operand).is_none(), "{operand}");
        let code = instructions(&[&format!("movq {operand}, %rax")]);
        assert_eq!(
            lift(&code, code.len() as u64, &model, &BTreeMap::new(), &context).err(),
            Some(FunctionOutcome::OutsideProfile("unsupported_instruction")),
            "{operand}"
        );
    }
}

fn lift_case<'ctx>(
    model: &PureI64Body<'ctx>,
    instructions: &[Instruction],
    input: Snapshot,
    local: bool,
    context: &'ctx Context,
) -> Result<(Probe<'ctx>, LiftedPath<'ctx>), FunctionOutcome> {
    let end = instructions.len() - 1;
    let mut probe = Probe {
        input,
        symbolic_registers: None,
        initial_input_memory: None,
        end,
        local_at: local.then_some(end - 1),
        flags_before: None,
        final_state: None,
        local: None,
    };
    let mut lifted = lift_inner(
        instructions,
        instructions.len() as u64,
        model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    )?;
    assert_eq!(lifted.paths.len(), 1, "fixture input is concrete");
    Ok((probe, lifted.paths.pop().unwrap()))
}

fn compare(
    probe: Probe<'_>,
    path: LiftedPath<'_>,
    actual: Snapshot,
    actual_return: u64,
    flags: Flags,
    local: bool,
    context: &Context,
) -> Result<(), String> {
    let value = |bv: &BV<'_>| bv.simplify().as_u64();
    let state = probe.final_state.ok_or("no modeled state reached retq")?;
    for (index, actual) in GPRS.into_iter().zip(actual.gpr) {
        let modeled = value(&state.registers[index]);
        if modeled != Some(actual) {
            return Err(format!("GPR {index}: model {modeled:#x?}, CPU {actual:#x}"));
        }
    }
    for (index, [low, high]) in actual.xmm.into_iter().enumerate() {
        let register = &state.xmm_registers[index];
        let modeled = [
            value(&register.extract(63, 0)),
            value(&register.extract(127, 64)),
        ];
        if modeled != [Some(low), Some(high)] {
            return Err(format!(
                "xmm{index}: model {modeled:#x?}, CPU [{low:#x}, {high:#x}]"
            ));
        }
    }
    let before = probe.flags_before.ok_or("no modeled initial flags")?;
    let after = state.flags;
    let pairs = [
        ("before", &before, STATUS, actual.flags_before),
        (
            "after",
            &after,
            flags.mask(&probe.input),
            actual.flags_after,
        ),
    ];
    for (when, flags, expected_mask, actual) in pairs {
        let modeled = flags_bits(flags, context);
        if modeled != Some((expected_mask, actual & expected_mask)) {
            return Err(format!(
                "flags {when}: model (mask, bits) {modeled:#x?}, CPU mask {expected_mask:#x} bits {:#x}",
                actual & expected_mask
            ));
        }
    }
    if !matches!(path.return_values.as_slice(), [result] if value(result) == Some(actual_return)) {
        let modeled: Vec<_> = path.return_values.iter().map(value).collect();
        return Err(format!(
            "completed return: model {modeled:#x?}, CPU {actual_return:#x}"
        ));
    }
    if path.final_rsp_offset != actual.rsp_delta {
        return Err(format!(
            "completed RSP delta: model {}, CPU {}",
            path.final_rsp_offset, actual.rsp_delta
        ));
    }
    if probe.input.incoming != actual.incoming {
        return Err(format!(
            "incoming slot changed: model {:#x}, CPU {:#x}",
            probe.input.incoming, actual.incoming
        ));
    }
    if local {
        let modeled = probe.local.as_ref().and_then(value);
        if modeled != Some(actual.local) {
            return Err(format!(
                "local slot: model {modeled:#x?}, CPU {:#x}",
                actual.local
            ));
        }
    }
    Ok(())
}

enum ReturnClass {
    I64,
    F64,
}

struct Suite<'ctx> {
    context: &'ctx Context,
    model: PureI64Body<'ctx>,
    return_class: ReturnClass,
    mismatches: Vec<String>,
}

impl<'ctx> Suite<'ctx> {
    fn new(context: &'ctx Context, return_class: ReturnClass) -> Self {
        let (return_type, parameters, admission, body) = match return_class {
            ReturnClass::I64 => (
                "i64",
                "a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64",
                RefinedAdmission::Reject,
                "0",
            ),
            ReturnClass::F64 => (
                "f64",
                "a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, h: f64, i: f64",
                RefinedAdmission::CompositeV23,
                "a",
            ),
        };
        let source = format!(
            "atom fixture({parameters}) -> {return_type} requires: true; ensures: true; body: {{ {body} }};"
        );
        let model = encode_pure_i64_module(&source, context, true, admission)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            model_result_is_double(&model),
            matches!(return_class, ReturnClass::F64),
            "model misclassified the fixture's declared {return_type} return"
        );
        Self {
            context,
            model,
            return_class,
            mismatches: Vec::new(),
        }
    }

    fn check(
        &mut self,
        shape: &str,
        code: &[&str],
        flags: Flags,
        local: bool,
        inputs: &[Snapshot],
        run_cpu: impl Fn(&Snapshot) -> Snapshot,
    ) {
        let instructions = instructions(code);
        let mut failures = 0;
        for input in inputs {
            let actual = run_cpu(input);
            let actual_return = match self.return_class {
                ReturnClass::I64 => actual.gpr[0],
                ReturnClass::F64 => actual.xmm[0][0],
            };
            let result = lift_case(&self.model, &instructions, *input, local, self.context)
                .map_err(|error| format!("model rejected fixture: {error:?}"))
                .and_then(|(probe, path)| {
                    compare(
                        probe,
                        path,
                        actual,
                        actual_return,
                        flags,
                        local,
                        self.context,
                    )
                });
            if let Err(error) = result {
                if failures < 2 {
                    self.mismatches
                        .push(format!("({code:?}, {shape}, input={input:#x?}): {error}"));
                }
                failures += 1;
            }
        }
        eprintln!(
            "{shape:<20} {code:?}: {} cases, {failures} mismatches",
            inputs.len()
        );
    }

    fn finish(self) {
        assert!(self.mismatches.is_empty(), "{}", self.mismatches.join("\n"));
    }
}

macro_rules! form {
    ($suite:ident, $inputs:expr, $shape:literal, $flags:expr, $($asm:expr),+ $(,)?) => {
        $suite.check($shape, &[$($asm),+], $flags, false, $inputs, |input| cpu!(input; $($asm),+));
    };
}

fn random_word(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn concrete_inputs() -> Vec<Snapshot> {
    let mut seed = 0xb42d_b35f_ae39_1de1;
    let mut next = || random_word(&mut seed);
    let mut inputs: Vec<_> = (0..16)
        .map(|index| {
            let mut input = Snapshot {
                gpr: std::array::from_fn(|_| next()),
                xmm: std::array::from_fn(|_| [next(), next()]),
                incoming: next(),
                ..Snapshot::default()
            };
            // Force both incoming carry values, independent of random chance.
            input.gpr[4] = if index % 2 == 0 { 0 } else { u64::MAX };
            input
        })
        .collect();
    let sign32 = 1 << 31;
    let sign64 = 1 << 63;
    for (index, (left, right)) in [
        (0, 0),
        (1, 1),
        (0, 1),
        (1, 0),
        (u64::MAX, 1),
        (u64::MAX, u64::MAX),
        (sign64 - 1, 1),
        (sign64, 1),
        (sign64, u64::MAX),
        (sign64, sign64),
        (sign32 - 1, 1),
        (sign32, 1),
        (sign32, sign32),
        (0xffff_ffff, 1),
        (0x7f, 1),
        (0x80, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let mut input = inputs[index];
        input.gpr[0] = left;
        input.gpr[3] = right;
        input.gpr[1] = if index % 2 == 0 { 0 } else { sign64 };
        input.gpr[4] = if index % 2 == 0 { 0 } else { 1 };
        input.incoming = right;
        inputs.push(input);
    }
    inputs
}

#[test]
fn integer() {
    let context = Context::new(&Config::new());
    let mut suite = Suite::new(&context, ReturnClass::I64);
    let inputs = concrete_inputs();
    macro_rules! binary {
        ($flags:expr, $source:literal, $dest:literal; $($mnemonic:literal),+) => {
            $(
                form!(suite, &inputs, "reg/reg", $flags, concat!($mnemonic, " ", $source, ", ", $dest));
                form!(suite, &inputs, "imm/reg", $flags, concat!($mnemonic, " $-1, ", $dest));
                form!(suite, &inputs, "imm/reg", $flags, concat!($mnemonic, " $127, ", $dest));
            )+
        };
    }
    binary!(Flags::All, "%rsi", "%rax"; "adcq", "addq", "andq", "cmpq", "movq", "orq", "sbbq", "subq", "testq", "xorq");
    binary!(Flags::All, "%esi", "%eax"; "adcl", "andl", "cmpl", "movl", "orl", "sbbl", "testl", "xorl");
    binary!(Flags::All, "%sil", "%al"; "cmpb", "testb");
    binary!(Flags::Unmodeled, "%rsi", "%rax"; "imulq");
    form!(
        suite,
        &inputs,
        "imm/reg/reg",
        Flags::Unmodeled,
        "imulq $-128, %rsi, %rax"
    );
    form!(
        suite,
        &inputs,
        "imm/reg/reg",
        Flags::Unmodeled,
        "imulq $2147483647, %rsi, %rax"
    );
    form!(suite, &inputs, "reg", Flags::Unmodeled, "imulq %rsi");
    form!(suite, &inputs, "reg", Flags::Unmodeled, "mulq %rsi");
    form!(suite, &inputs, "reg", Flags::All, "negq %rax");
    form!(suite, &inputs, "reg", Flags::All, "negl %eax");
    form!(suite, &inputs, "reg", Flags::IncDec, "decq %rax");
    form!(suite, &inputs, "reg", Flags::IncDec, "decl %eax");
    form!(suite, &inputs, "reg", Flags::IncDec, "incq %rax");
    form!(suite, &inputs, "reg", Flags::IncDec, "incl %eax");
    form!(suite, &inputs, "implicit", Flags::All, "cltd");
    form!(suite, &inputs, "implicit", Flags::All, "cqto");
    form!(
        suite,
        &inputs,
        "implicit/reg",
        Flags::ShiftImm(1),
        "sarq %rax"
    );
    macro_rules! immediate_shift {
        ($($count:literal),+) => {
            $(
                form!(suite, &inputs, "imm/reg", Flags::ShiftImm($count),
                    concat!("sarq $", stringify!($count), ", %rax"));
                form!(suite, &inputs, "imm/reg/reg", Flags::ShiftImm($count),
                    concat!("shldq $", stringify!($count), ", %rsi, %rax"));
            )+
        };
    }
    immediate_shift!(0, 1, 63, 64, 65, 255);
    let shift_inputs: Vec<_> = inputs
        .iter()
        .copied()
        .enumerate()
        .map(|(index, mut input)| {
            if index >= 16 {
                input.gpr[1] = [0, 1, 63, 64, 65, 127, 128, 255][index % 8];
            }
            input
        })
        .collect();
    form!(
        suite,
        &shift_inputs,
        "cl/reg",
        Flags::ShiftCl,
        "sarq %cl, %rax"
    );
    form!(
        suite,
        &shift_inputs,
        "cl/reg/reg",
        Flags::ShiftCl,
        "shldq %cl, %rsi, %rax"
    );

    // LLVM can also spell the same 64-bit SHLD without the width suffix.
    suite.check(
        "cl/reg/reg (alias)",
        &["shld %cl, %rsi, %rax"],
        Flags::ShiftCl,
        false,
        &shift_inputs,
        |input| cpu!(input; "shldq %cl, %rsi, %rax"),
    );
    suite.finish();
}

#[test]
fn stack_memory() {
    let context = Context::new(&Config::new());
    let mut suite = Suite::new(&context, ReturnClass::I64);
    let inputs = concrete_inputs();
    macro_rules! load_op {
        ($($mnemonic:literal),+) => {
            $(
                form!(suite, &inputs, "mem/reg", Flags::All, concat!($mnemonic, " 8(%rsp), %rax"));
            )+
        };
    }
    load_op!("addq", "andq", "cmpq", "movq", "orq", "subq", "testq", "xorq");
    form!(
        suite,
        &inputs,
        "mem/reg",
        Flags::Unmodeled,
        "imulq 8(%rsp), %rax"
    );
    form!(suite, &inputs, "reg/mem", Flags::All, "cmpq %rax, 8(%rsp)");
    form!(suite, &inputs, "reg/mem", Flags::All, "testq %rax, 8(%rsp)");
    form!(suite, &inputs, "imm/mem", Flags::All, "cmpq $-1, 8(%rsp)");
    form!(suite, &inputs, "imm/mem", Flags::All, "testq $-1, 8(%rsp)");
    macro_rules! stack_roundtrip {
        ($shape:literal, $($asm:literal),+ $(,)?) => {
            suite.check($shape, &[$($asm),+, "popq %rdx"], Flags::All, true, &inputs,
                |input| cpu!(input; $($asm),+; capture_then "popq %rdx"));
        };
    }
    stack_roundtrip!("reg", "pushq %rsi");
    stack_roundtrip!("imm", "pushq $-128");
    stack_roundtrip!("imm", "pushq $-2147483648");
    stack_roundtrip!("mem", "pushq 8(%rsp)");
    stack_roundtrip!("reg/mem", "pushq %rsi", "movq %rax, (%rsp)");
    stack_roundtrip!("imm/mem", "pushq %rsi", "movq $-1, (%rsp)");
    stack_roundtrip!("local mem/reg", "pushq %rsi", "movq (%rsp), %rax");
    check_retq(&mut suite, &inputs);
    suite.finish();
}

fn check_retq(suite: &mut Suite<'_>, inputs: &[Snapshot]) {
    // The CPU uses a local call only to supply a real return address.
    // Machine-TV's call abstraction models source calls, not this trampoline.
    suite.check(
        "implicit retq",
        &[],
        Flags::All,
        false,
        inputs,
        |input| cpu!(input; "callq 2f", "jmp 3f", "2:", "retq", "3:"),
    );
}

fn float_inputs() -> Vec<Snapshot> {
    let mut inputs = concrete_inputs();
    let snan = 0x7ff0_0000_0000_0123;
    let qnan = 0xfff8_0000_0000_0456;
    let pairs = [
        (0, (-0.0f64).to_bits()),
        ((-0.0f64).to_bits(), (-0.0f64).to_bits()),
        (1.0f64.to_bits(), 1.0f64.to_bits()),
        (1.0f64.to_bits(), 2.0f64.to_bits()),
        (2.0f64.to_bits(), 1.0f64.to_bits()),
        (1.0f64.to_bits(), (-1.0f64).to_bits()),
        (1.0f64.to_bits(), f64::EPSILON.to_bits() - (1 << 52)),
        (f64::MIN_POSITIVE.to_bits(), 1),
        (1, 1),
        (f64::MAX.to_bits(), f64::MAX.to_bits()),
        (f64::INFINITY.to_bits(), f64::NEG_INFINITY.to_bits()),
        (f64::INFINITY.to_bits(), f64::INFINITY.to_bits()),
        (0, f64::INFINITY.to_bits()),
        (1.0f64.to_bits(), (-0.0f64).to_bits()),
        (qnan, 1.0f64.to_bits()),
        (1.0f64.to_bits(), snan),
        (qnan, snan),
        (snan, qnan),
    ];
    for (index, (left, right)) in pairs.into_iter().enumerate() {
        let mut input = inputs[index];
        input.xmm[0][0] = left;
        input.xmm[1][0] = right;
        inputs.push(input);
    }
    for input in &mut inputs {
        input.incoming = input.xmm[1][0];
    }
    inputs
}

#[test]
fn scalar_sse() {
    let context = Context::new(&Config::new());
    let mut suite = Suite::new(&context, ReturnClass::F64);
    let inputs = float_inputs();
    macro_rules! sse {
        ($flags:expr; $($mnemonic:literal),+) => {
            $(
                form!(suite, &inputs, "xmm/xmm", $flags, concat!($mnemonic, " %xmm1, %xmm0"));
                form!(suite, &inputs, "mem/xmm", $flags, concat!($mnemonic, " 8(%rsp), %xmm0"));
            )+
        };
    }
    sse!(Flags::All; "addsd", "subsd", "mulsd", "divsd", "movsd");
    sse!(Flags::Float; "comisd", "ucomisd");
    form!(suite, &inputs, "xmm/reg", Flags::All, "movq %xmm1, %rax");
    form!(suite, &inputs, "reg/xmm", Flags::All, "movq %rax, %xmm1");
    suite.check(
        "xmm/mem",
        &["pushq %rsi", "movsd %xmm0, (%rsp)", "popq %rdx"],
        Flags::All,
        true,
        &inputs,
        |input| cpu!(input; "pushq %rsi", "movsd %xmm0, (%rsp)"; capture_then "popq %rdx"),
    );
    check_retq(&mut suite, &inputs);
    suite.finish();
}

#[test]
fn conditions() {
    let context = Context::new(&Config::new());
    let mut integers = Suite::new(&context, ReturnClass::I64);
    let mut floats = Suite::new(&context, ReturnClass::F64);
    let integer_inputs = concrete_inputs();
    let float_inputs = float_inputs();
    macro_rules! both_forms {
        ($suite:ident, $inputs:ident, $compare:literal, $flags:expr, $suffix:literal) => {
            form!($suite, &$inputs, "reg8", $flags, $compare, concat!("set", $suffix, " %r8b"));
            $suite.check("relative branch", &[$compare, "movl $1, %r8d", concat!("j", $suffix, " 1"), "movl $0, %r8d"],
                $flags, false, &$inputs, |input| cpu!(input;
                    $compare, "movl $1, %r8d", concat!("j", $suffix, " 2f"), "movl $0, %r8d", "2:"));
        };
    }
    macro_rules! conditions {
        ($($suffix:literal),+) => {$(
            both_forms!(integers, integer_inputs, "cmpq %rsi, %rax", Flags::All, $suffix);
            both_forms!(floats, float_inputs, "ucomisd %xmm1, %xmm0", Flags::Float, $suffix);
        )+};
    }
    conditions!(
        "e", "z", "ne", "nz", "l", "nge", "le", "ng", "g", "nle", "ge", "nl", "b", "c", "nae",
        "be", "na", "a", "nbe", "ae", "nb", "nc", "s", "ns"
    );
    both_forms!(
        floats,
        float_inputs,
        "ucomisd %xmm1, %xmm0",
        Flags::Float,
        "p"
    );
    both_forms!(
        floats,
        float_inputs,
        "ucomisd %xmm1, %xmm0",
        Flags::Float,
        "pe"
    );
    both_forms!(
        floats,
        float_inputs,
        "ucomisd %xmm1, %xmm0",
        Flags::Float,
        "np"
    );
    both_forms!(
        floats,
        float_inputs,
        "ucomisd %xmm1, %xmm0",
        Flags::Float,
        "po"
    );
    integers.finish();
    floats.finish();
}

#[test]
fn division() {
    let context = Context::new(&Config::new());
    let mut suite = Suite::new(&context, ReturnClass::I64);
    let inputs = concrete_inputs();
    let unsigned = |narrow: bool| {
        inputs
            .iter()
            .copied()
            .enumerate()
            .map(|(index, mut input)| {
                let divisor = if narrow {
                    input.gpr[3] & 0xffff_ffff
                } else {
                    input.gpr[3]
                };
                let divisor = divisor.max(1);
                // A high half smaller than the divisor guarantees the quotient fits.
                let high = if index % 2 == 0 {
                    0
                } else {
                    input.gpr[2] % divisor
                };
                input.gpr[3] = if narrow {
                    divisor | (input.gpr[3] & !0xffff_ffff)
                } else {
                    divisor
                };
                input.gpr[2] = if narrow {
                    high | (input.gpr[2] & !0xffff_ffff)
                } else {
                    high
                };
                input
            })
            .collect::<Vec<_>>()
    };
    let signed: Vec<_> = inputs
        .iter()
        .copied()
        .enumerate()
        .map(|(index, mut input)| {
            let mut divisor = input.gpr[3] as i64;
            if divisor == 0 || (input.gpr[0] == i64::MIN as u64 && divisor == -1) {
                divisor = 1;
            }
            input.gpr[3] = divisor as u64;
            let dividend = i128::from(input.gpr[0] as i64);
            // Alternate sign-extended 64-bit and full 128-bit dividends whose
            // exact quotient is an i64; neither can raise a hardware #DE.
            let dividend = if index % 2 == 0 {
                dividend
            } else {
                dividend * i128::from(divisor)
            };
            input.gpr[0] = dividend as u64;
            input.gpr[2] = (dividend >> 64) as u64;
            input
        })
        .collect();
    form!(
        suite,
        &unsigned(true),
        "reg32",
        Flags::Unmodeled,
        "divl %esi"
    );
    form!(
        suite,
        &unsigned(false),
        "reg64",
        Flags::Unmodeled,
        "divq %rsi"
    );
    form!(suite, &signed, "reg64", Flags::Unmodeled, "idivq %rsi");

    // Check traps only in Machine-TV; never feed them to inline assembly.
    for (op, overflow) in [
        ("divl %esi", [0, 1, 1]),
        ("divq %rsi", [0, 1, 1]),
        ("idivq %rsi", [i64::MIN as u64, u64::MAX, u64::MAX]),
    ] {
        for (trap, [low, high, divisor]) in
            [("zero divisor", [0; 3]), ("quotient overflow", overflow)]
        {
            let mut input = Snapshot::default();
            [input.gpr[0], input.gpr[2], input.gpr[3]] = [low, high, divisor];
            let result = lift_case(&suite.model, &instructions(&[op]), input, false, &context);
            assert_eq!(
                result.err(),
                Some(FunctionOutcome::OutsideProfile("division_trap")),
                "({op}, register, {trap}, input={input:#x?})"
            );
        }
    }
    suite.finish();
}

/// Lift one symbolic single-instruction binary form and return its final
/// machine state plus the symbolic initial registers, shared by the
/// independent-semantics proofs below. Panics when the form leaves the
/// lifter profile — an unsupported form must be excluded, never proved.
fn lift_symbolic_binary_form<'ctx>(
    assembly: &str,
    context: &'ctx Context,
) -> (MachineState<'ctx>, Vec<BV<'ctx>>) {
    let suite = Suite::new(context, ReturnClass::I64);
    let instructions = instructions(&[assembly]);
    let end = instructions.len() - 1;
    let mut probe = Probe::symbolic(end, context);
    let mut lifted = lift_inner(
        &instructions,
        instructions.len() as u64,
        &suite.model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    )
    .expect("independent-semantics forms stay inside the lifter profile");
    assert_eq!(lifted.paths.len(), 1);
    let path = lifted.paths.pop().unwrap();
    assert!(path.path_conditions.is_empty());
    let state = probe.final_state.expect("binary form reaches retq");
    let initial = probe.symbolic_registers.expect("symbolic pilot seeds");
    (state, initial)
}

/// Z3 proof that two bit-vectors are equal over every input: asserting the
/// negation of equality must be unsatisfiable.
fn assert_proved_equal(context: &Context, left: &BV, right: &BV, what: &str) {
    let solver = Solver::new(context);
    solver.assert(&left._eq(right).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "{what} differs from the independent reference"
    );
}

/// Z3 proof that two booleans are equal over every input.
fn assert_proved_bool_equal(context: &Context, left: &Bool, right: &Bool, what: &str) {
    let solver = Solver::new(context);
    solver.assert(&left._eq(right).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "{what} differs from the independent reference"
    );
}

/// Arithmetic flags of a lifted form, or panic — the independent proofs only
/// run on forms whose flag modeling is arithmetic.
fn arithmetic_flags<'ctx>(
    state: &MachineState<'ctx>,
    width: u32,
) -> (BV<'ctx>, Bool<'ctx>, Bool<'ctx>) {
    let FlagState::Arithmetic {
        value,
        carry,
        overflow,
        width: actual,
    } = &state.flags
    else {
        panic!("form did not produce arithmetic flags");
    };
    assert_eq!(*actual, width, "unexpected arithmetic flag width");
    (value.clone(), carry.clone(), overflow.clone())
}

/// Independent reference for the addition family over `width` bits:
/// wrapped result, carry-out above the modulus, and signed overflow when
/// same-signed operands produce a differently signed result.
fn addition_reference<'ctx>(
    context: &'ctx Context,
    left: &BV<'ctx>,
    right: &BV<'ctx>,
    width: u32,
) -> (BV<'ctx>, Bool<'ctx>, Bool<'ctx>) {
    let result = left.bvadd(right);
    let wide_left = left.zero_ext(width);
    let wide_right = right.zero_ext(width);
    let wide_sum = wide_left.bvadd(&wide_right);
    let carry = wide_sum
        .extract(width, width)
        ._eq(&BV::from_u64(context, 1, 1));
    let one = BV::from_u64(context, 1, 1);
    let left_sign = left.extract(width - 1, width - 1)._eq(&one);
    let right_sign = right.extract(width - 1, width - 1)._eq(&one);
    let result_sign = result.extract(width - 1, width - 1)._eq(&one);
    let same_sign = left_sign._eq(&right_sign);
    let result_sign_changed = result_sign._eq(&left_sign).not();
    let overflow = Bool::and(context, &[&same_sign, &result_sign_changed]);
    (result, carry, overflow)
}

/// Independent reference for the subtraction family over `width` bits:
/// wrapped difference, borrow when the unsigned minuend is below the
/// subtrahend, and signed overflow when differently signed operands produce
/// a result whose sign differs from the minuend's.
fn subtraction_reference<'ctx>(
    context: &'ctx Context,
    left: &BV<'ctx>,
    right: &BV<'ctx>,
    width: u32,
) -> (BV<'ctx>, Bool<'ctx>, Bool<'ctx>) {
    let result = left.bvsub(right);
    let carry = left.bvult(right);
    let one = BV::from_u64(context, 1, 1);
    let left_sign = left.extract(width - 1, width - 1)._eq(&one);
    let right_sign = right.extract(width - 1, width - 1)._eq(&one);
    let result_sign = result.extract(width - 1, width - 1)._eq(&one);
    let signs_differ = left_sign._eq(&right_sign).not();
    let result_sign_changed = result_sign._eq(&left_sign).not();
    let overflow = Bool::and(context, &[&signs_differ, &result_sign_changed]);
    (result, carry, overflow)
}

/// Independent-semantics proof for `subq %rsi, %rdi` (AT&T order).
/// Proved scope: the 64-bit destination result, the arithmetic flag value,
/// CF and OF. Every other state item — AF, PF, memory, control flow,
/// instruction bytes, other registers and flags, other forms — is excluded.
#[test]
fn subq_register_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_binary_form("subq %rsi, %rdi", &context);
    let left = &initial[7]; // rdi
    let right = &initial[6]; // rsi
    let (expected, expected_carry, expected_overflow) =
        subtraction_reference(&context, left, right, 64);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "destination result",
    );
    let (value, carry, overflow) = arithmetic_flags(&state, 64);
    assert_proved_equal(&context, &value, &expected, "flag value");
    assert_proved_bool_equal(&context, &carry, &expected_carry, "CF");
    assert_proved_bool_equal(&context, &overflow, &expected_overflow, "OF");
}

/// Independent-semantics proof for the 32-bit `addl %esi, %edi` form.
/// Proved scope: the destination result zero-extended into `%rdi`, the
/// arithmetic flag value over 32 bits, CF and OF. The exclusion discipline
/// matches the 64-bit forms; 32-bit operand and result bits above bit 31 of
/// the sources are outside the reference.
#[test]
fn addl_register_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_binary_form("addl %esi, %edi", &context);
    let left = initial[7].extract(31, 0);
    let right = initial[6].extract(31, 0);
    let (expected, expected_carry, expected_overflow) =
        addition_reference(&context, &left, &right, 32);
    // Writing a 32-bit result zero-extends into the 64-bit destination.
    let expected_register = expected.zero_ext(32);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected_register,
        "destination result",
    );
    let (value, carry, overflow) = arithmetic_flags(&state, 32);
    assert_proved_equal(&context, &value, &expected, "flag value");
    assert_proved_bool_equal(&context, &carry, &expected_carry, "CF");
    assert_proved_bool_equal(&context, &overflow, &expected_overflow, "OF");
}

/// Independent-semantics proof for the 32-bit `subl %esi, %edi` form, same
/// scope and exclusion discipline as `addl`.
#[test]
fn subl_register_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_binary_form("subl %esi, %edi", &context);
    let left = initial[7].extract(31, 0);
    let right = initial[6].extract(31, 0);
    let (expected, expected_carry, expected_overflow) =
        subtraction_reference(&context, &left, &right, 32);
    let expected_register = expected.zero_ext(32);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected_register,
        "destination result",
    );
    let (value, carry, overflow) = arithmetic_flags(&state, 32);
    assert_proved_equal(&context, &value, &expected, "flag value");
    assert_proved_bool_equal(&context, &carry, &expected_carry, "CF");
    assert_proved_bool_equal(&context, &overflow, &expected_overflow, "OF");
}

/// Bitwise operation selector for the independent references — mirror of the
/// lifter's operand combination, written separately.
#[derive(Clone, Copy)]
enum BitwiseReference {
    And,
    Or,
    Xor,
}

/// Independent reference for the logical family: the bitwise combination of
/// the operands. x86 clears CF/OF for these forms; the lifter does not model
/// flag clearing, so those bits stay excluded rather than proved.
fn bitwise_reference<'ctx>(
    left: &BV<'ctx>,
    right: &BV<'ctx>,
    operation: BitwiseReference,
) -> BV<'ctx> {
    match operation {
        BitwiseReference::And => left.bvand(right),
        BitwiseReference::Or => left.bvor(right),
        BitwiseReference::Xor => left.bvxor(right),
    }
}

/// Prove one 64-bit logical register/register form: destination result and
/// the result-valued flag state. CF/OF clearing is unmodeled in the lifter
/// and therefore excluded, matching the pilot's exclusion discipline.
fn prove_logical_form64(assembly: &str, operation: BitwiseReference, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let left = &initial[7]; // rdi
    let right = &initial[6]; // rsi
    let expected = bitwise_reference(left, right, operation);
    assert_proved_equal(
        context,
        &state.registers[7],
        &expected,
        "destination result",
    );
    let FlagState::Result { value, width } = &state.flags else {
        panic!("logical form did not produce result flags");
    };
    assert_eq!(*width, 64, "unexpected logical flag width");
    assert_proved_equal(context, value, &expected, "flag value");
}

/// Prove one 32-bit logical register/register form: the destination is the
/// zero-extended 32-bit result, the flag value is the 32-bit result.
fn prove_logical_form32(assembly: &str, operation: BitwiseReference, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let left = initial[7].extract(31, 0);
    let right = initial[6].extract(31, 0);
    let expected = bitwise_reference(&left, &right, operation);
    let expected_register = expected.zero_ext(32);
    assert_proved_equal(
        context,
        &state.registers[7],
        &expected_register,
        "destination result",
    );
    let FlagState::Result { value, width } = &state.flags else {
        panic!("logical form did not produce result flags");
    };
    assert_eq!(*width, 32, "unexpected logical flag width");
    assert_proved_equal(context, value, &expected, "flag value");
}

/// Independent reference for the inc/dec family over `width` bits: the
/// wrapped step-by-one, plus overflow exactly when the input sits at the
/// signed boundary the step crosses — sign bit clear and result sign bit
/// set for inc, sign bit set and result sign bit clear for dec.
fn inc_dec_reference<'ctx>(
    context: &'ctx Context,
    input: &BV<'ctx>,
    width: u32,
    decrement: bool,
) -> (BV<'ctx>, Bool<'ctx>) {
    let one = BV::from_u64(context, 1, width);
    let result = if decrement {
        input.bvsub(&one)
    } else {
        input.bvadd(&one)
    };
    let sign_bit = BV::from_u64(context, 1, 1);
    let input_sign = input.extract(width - 1, width - 1)._eq(&sign_bit);
    let result_sign = result.extract(width - 1, width - 1)._eq(&sign_bit);
    let overflow = if decrement {
        Bool::and(context, &[&input_sign, &result_sign.not()])
    } else {
        Bool::and(context, &[&input_sign.not(), &result_sign])
    };
    (result, overflow)
}

/// Prove one inc/dec form: destination result, result-valued flag state and
/// OF. CF is unaffected by inc/dec in hardware and stays unmodeled — and
/// therefore excluded — matching the lifter's honest scope comment.
fn prove_inc_dec_form(assembly: &str, width: u32, decrement: bool, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let input = if width == 64 {
        initial[7].clone()
    } else {
        initial[7].extract(width - 1, 0)
    };
    let (expected, expected_overflow) = inc_dec_reference(context, &input, width, decrement);
    let expected_register = if width == 64 {
        expected.clone()
    } else {
        expected.zero_ext(64 - width)
    };
    assert_proved_equal(
        context,
        &state.registers[7],
        &expected_register,
        "destination result",
    );
    let FlagState::IncDecResult {
        value,
        overflow,
        width: actual,
    } = &state.flags
    else {
        panic!("inc/dec form did not produce inc/dec flags");
    };
    assert_eq!(*actual, width, "unexpected inc/dec flag width");
    assert_proved_equal(context, value, &expected, "flag value");
    assert_proved_bool_equal(context, overflow, &expected_overflow, "OF");
}

macro_rules! logical_form_tests {
    ($(($name:ident, $assembly:expr, $width:expr, $op:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the logical register form;
            /// scope and exclusion discipline match the add/sub proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                if $width == 64 {
                    prove_logical_form64($assembly, $op, &context);
                } else {
                    prove_logical_form32($assembly, $op, &context);
                }
            }
        )*
    };
}

logical_form_tests!(
    (
        andq_register_form_matches_independent_reference_semantics,
        "andq %rsi, %rdi",
        64,
        BitwiseReference::And
    ),
    (
        orq_register_form_matches_independent_reference_semantics,
        "orq %rsi, %rdi",
        64,
        BitwiseReference::Or
    ),
    (
        xorq_register_form_matches_independent_reference_semantics,
        "xorq %rsi, %rdi",
        64,
        BitwiseReference::Xor
    ),
    (
        andl_register_form_matches_independent_reference_semantics,
        "andl %esi, %edi",
        32,
        BitwiseReference::And
    ),
    (
        orl_register_form_matches_independent_reference_semantics,
        "orl %esi, %edi",
        32,
        BitwiseReference::Or
    ),
    (
        xorl_register_form_matches_independent_reference_semantics,
        "xorl %esi, %edi",
        32,
        BitwiseReference::Xor
    ),
);

macro_rules! inc_dec_form_tests {
    ($(($name:ident, $assembly:expr, $width:expr, $dec:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the inc/dec form; scope and
            /// exclusion discipline match the arithmetic proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                prove_inc_dec_form($assembly, $width, $dec, &context);
            }
        )*
    };
}

inc_dec_form_tests!(
    (
        incq_register_form_matches_independent_reference_semantics,
        "incq %rdi",
        64,
        false
    ),
    (
        decq_register_form_matches_independent_reference_semantics,
        "decq %rdi",
        64,
        true
    ),
    (
        incl_register_form_matches_independent_reference_semantics,
        "incl %edi",
        32,
        false
    ),
    (
        decl_register_form_matches_independent_reference_semantics,
        "decl %edi",
        32,
        true
    ),
);

/// Prove one cmp form: cmp subtracts and discards, so the lifter keeps the
/// operands lazily in `FlagState::Compare`. The independent reference proves
/// (a) the captured operands are exactly the destination/source register
/// values at the instruction width — operand order matters — and (b) no
/// register is written. CF/OF/SF/ZF are not materialized in this flag model
/// and stay excluded.
fn prove_cmp_form(assembly: &str, width: u32, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let FlagState::Compare {
        left,
        right,
        width: actual,
    } = &state.flags
    else {
        panic!("cmp form did not produce compare flags");
    };
    assert_eq!(*actual, width, "unexpected cmp flag width");
    let reference_left = initial[7].extract(width - 1, 0);
    let reference_right = initial[6].extract(width - 1, 0);
    assert_proved_equal(context, left, &reference_left, "cmp left operand");
    assert_proved_equal(context, right, &reference_right, "cmp right operand");
    for index in [7usize, 6usize] {
        assert_proved_equal(
            context,
            &state.registers[index],
            &initial[index],
            "cmp must not write registers",
        );
    }
}

/// Prove one test form: the flag value is the bitwise AND of the operands —
/// proved against an independently written conjunction — and no register is
/// written. As with the logical forms, CF/OF clearing is unmodeled and
/// excluded.
fn prove_test_form(assembly: &str, width: u32, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let reference_left = initial[7].extract(width - 1, 0);
    let reference_right = initial[6].extract(width - 1, 0);
    let expected = reference_left.bvand(&reference_right);
    let FlagState::Result {
        value,
        width: actual,
    } = &state.flags
    else {
        panic!("test form did not produce result flags");
    };
    assert_eq!(*actual, width, "unexpected test flag width");
    assert_proved_equal(context, value, &expected, "test flag value");
    for index in [7usize, 6usize] {
        assert_proved_equal(
            context,
            &state.registers[index],
            &initial[index],
            "test must not write registers",
        );
    }
}

macro_rules! flag_only_form_tests {
    ($(($name:ident, $assembly:expr, $width:expr, $cmp:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the flag-only form; scope and
            /// exclusion discipline match the arithmetic proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                if $cmp {
                    prove_cmp_form($assembly, $width, &context);
                } else {
                    prove_test_form($assembly, $width, &context);
                }
            }
        )*
    };
}

flag_only_form_tests!(
    (
        cmpq_register_form_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        64,
        true
    ),
    (
        cmpl_register_form_matches_independent_reference_semantics,
        "cmpl %esi, %edi",
        32,
        true
    ),
    (
        testq_register_form_matches_independent_reference_semantics,
        "testq %rsi, %rdi",
        64,
        false
    ),
    (
        testl_register_form_matches_independent_reference_semantics,
        "testl %esi, %edi",
        32,
        false
    ),
);

/// Independent x86-spec condition reference for a `cmp` of width `width`:
/// computes ZF/SF/OF/CF from the operands exactly as the architecture
/// specifies — the difference's sign bit, the subtraction overflow and the
/// unsigned borrow — then derives the condition from those flags. The
/// lifter instead shortcuts `l`/`g` directly to `bvslt`/`bvult` families, so
/// agreement is a genuine two's-complement theorem, not a tautology.
fn cmp_condition_reference<'ctx>(
    context: &'ctx Context,
    left: &BV<'ctx>,
    right: &BV<'ctx>,
    width: u32,
    suffix: &str,
) -> Bool<'ctx> {
    let difference = left.bvsub(right);
    let one = BV::from_u64(context, 1, 1);
    let sign_of = |value: &BV<'ctx>| value.extract(width - 1, width - 1)._eq(&one);
    let zero = left._eq(right);
    let sign = sign_of(&difference);
    let overflow = Bool::and(
        context,
        &[
            &sign_of(left)._eq(&sign_of(right)).not(),
            &sign_of(&difference)._eq(&sign_of(left)).not(),
        ],
    );
    let carry = left.bvult(right);
    let signed_less = sign._eq(&overflow).not();
    match suffix {
        "e" => zero,
        "ne" => zero.not(),
        "s" => sign,
        "ns" => sign.not(),
        "l" => signed_less,
        "ge" => signed_less.not(),
        "le" => Bool::or(context, &[&signed_less, &zero]),
        "g" => Bool::and(context, &[&signed_less.not(), &zero.not()]),
        "b" => carry.clone(),
        "ae" => carry.not(),
        "be" => Bool::or(context, &[&carry, &zero]),
        "a" => Bool::and(context, &[&carry.not(), &zero.not()]),
        other => panic!("unsupported condition suffix in reference: {other}"),
    }
}

/// Independent x86-spec condition reference for a `test` of width `width`:
/// the value is the bitwise AND, CF/OF are architecturally cleared, so only
/// the zero/sign conditions are meaningful here.
fn test_condition_reference<'ctx>(
    context: &'ctx Context,
    left: &BV<'ctx>,
    right: &BV<'ctx>,
    width: u32,
    suffix: &str,
) -> Bool<'ctx> {
    let value = left.bvand(right);
    let zero = value._eq(&BV::from_u64(context, 0, width));
    let sign = value
        .extract(width - 1, width - 1)
        ._eq(&BV::from_u64(context, 1, 1));
    match suffix {
        "e" => zero,
        "ne" => zero.not(),
        "s" => sign,
        "ns" => sign.not(),
        other => panic!("unsupported condition suffix in reference: {other}"),
    }
}

/// Prove one cmp/test → setcc chain end to end: the byte written into `%al`
/// is exactly the independent reference condition (upper bits of `%rax`
/// preserved), quantified over all inputs. `assembly_pair` is the two
/// instructions, e.g. `["cmpq %rsi, %rdi", "setl %al"]`.
fn prove_setcc_chain(assembly_pair: [&str; 2], width: u32, is_cmp: bool, context: &Context) {
    let suffix = assembly_pair[1]
        .strip_prefix("set")
        .and_then(|rest| rest.split_whitespace().next())
        .expect("setcc mnemonic");
    let suite = Suite::new(context, ReturnClass::I64);
    let instructions = instructions(&assembly_pair);
    let end = instructions.len() - 1;
    let mut probe = Probe::symbolic(end, context);
    let mut lifted = lift_inner(
        &instructions,
        instructions.len() as u64,
        &suite.model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    )
    .expect("setcc chain forms stay inside the lifter profile");
    assert_eq!(lifted.paths.len(), 1);
    let path = lifted.paths.pop().unwrap();
    assert!(path.path_conditions.is_empty());
    let state = probe.final_state.expect("setcc chain reaches retq");
    let initial = probe.symbolic_registers.expect("symbolic pilot seeds");
    let left = initial[7].extract(width - 1, 0);
    let right = initial[6].extract(width - 1, 0);
    let condition = if is_cmp {
        cmp_condition_reference(context, &left, &right, width, suffix)
    } else {
        test_condition_reference(context, &left, &right, width, suffix)
    };
    // `%al` is a byte write: upper 56 bits of `%rax` are preserved.
    let byte = condition.ite(&BV::from_u64(context, 1, 8), &BV::from_u64(context, 0, 8));
    let expected = initial[0].extract(63, 8).concat(&byte);
    assert_proved_equal(context, &state.registers[0], &expected, "setcc byte write");
}

macro_rules! setcc_chain_tests {
    ($(($name:ident, $pair:expr, $width:expr, $cmp:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the flag-consumption chain;
            /// scope and exclusion discipline match the producer proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                prove_setcc_chain($pair, $width, $cmp, &context);
            }
        )*
    };
}

setcc_chain_tests!(
    (
        cmpq_sete_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "sete %al"],
        64,
        true
    ),
    (
        cmpq_setne_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setne %al"],
        64,
        true
    ),
    (
        cmpq_sets_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "sets %al"],
        64,
        true
    ),
    (
        cmpq_setns_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setns %al"],
        64,
        true
    ),
    (
        cmpq_setl_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setl %al"],
        64,
        true
    ),
    (
        cmpq_setge_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setge %al"],
        64,
        true
    ),
    (
        cmpq_setle_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setle %al"],
        64,
        true
    ),
    (
        cmpq_setg_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setg %al"],
        64,
        true
    ),
    (
        cmpq_setb_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setb %al"],
        64,
        true
    ),
    (
        cmpq_setae_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setae %al"],
        64,
        true
    ),
    (
        cmpq_setbe_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "setbe %al"],
        64,
        true
    ),
    (
        cmpq_seta_chain_matches_independent_reference_semantics,
        ["cmpq %rsi, %rdi", "seta %al"],
        64,
        true
    ),
    (
        cmpl_setl_chain_matches_independent_reference_semantics,
        ["cmpl %esi, %edi", "setl %al"],
        32,
        true
    ),
    (
        cmpl_setle_chain_matches_independent_reference_semantics,
        ["cmpl %esi, %edi", "setle %al"],
        32,
        true
    ),
    (
        testq_sete_chain_matches_independent_reference_semantics,
        ["testq %rsi, %rdi", "sete %al"],
        64,
        false
    ),
    (
        testq_setne_chain_matches_independent_reference_semantics,
        ["testq %rsi, %rdi", "setne %al"],
        64,
        false
    ),
    (
        testq_sets_chain_matches_independent_reference_semantics,
        ["testq %rsi, %rdi", "sets %al"],
        64,
        false
    ),
    (
        testq_setns_chain_matches_independent_reference_semantics,
        ["testq %rsi, %rdi", "setns %al"],
        64,
        false
    ),
    (
        testl_sete_chain_matches_independent_reference_semantics,
        ["testl %esi, %edi", "sete %al"],
        32,
        false
    ),
);

/// Prove one arithmetic immediate form: same structure as the register
/// forms, with the right operand a constant written independently into the
/// reference. Small-magnitude immediates only — the imm32 sign-extension
/// boundary of the encoding is an explicit exclusion documented in
/// `MACHINE_TV_INDEPENDENT_SEMANTICS.md`.
fn prove_immediate_arithmetic_form(
    assembly: &str,
    width: u32,
    is_subtraction: bool,
    immediate: u64,
    context: &Context,
) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let left = initial[7].extract(width - 1, 0);
    let right = BV::from_u64(context, immediate, width);
    let (expected, expected_carry, expected_overflow) = if is_subtraction {
        subtraction_reference(context, &left, &right, width)
    } else {
        addition_reference(context, &left, &right, width)
    };
    let expected_register = if width == 64 {
        expected.clone()
    } else {
        expected.zero_ext(64 - width)
    };
    assert_proved_equal(
        context,
        &state.registers[7],
        &expected_register,
        "destination result",
    );
    let (value, carry, overflow) = arithmetic_flags(&state, width);
    assert_proved_equal(context, &value, &expected, "flag value");
    assert_proved_bool_equal(context, &carry, &expected_carry, "CF");
    assert_proved_bool_equal(context, &overflow, &expected_overflow, "OF");
}

/// Prove one logical immediate form against the independent bitwise
/// reference with a constant right operand.
fn prove_immediate_logical_form(
    assembly: &str,
    width: u32,
    operation: BitwiseReference,
    immediate: u64,
    context: &Context,
) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let left = initial[7].extract(width - 1, 0);
    let right = BV::from_u64(context, immediate, width);
    let expected = bitwise_reference(&left, &right, operation);
    let expected_register = if width == 64 {
        expected.clone()
    } else {
        expected.zero_ext(64 - width)
    };
    assert_proved_equal(
        context,
        &state.registers[7],
        &expected_register,
        "destination result",
    );
    let FlagState::Result {
        value,
        width: actual,
    } = &state.flags
    else {
        panic!("logical immediate form did not produce result flags");
    };
    assert_eq!(*actual, width, "unexpected logical flag width");
    assert_proved_equal(context, value, &expected, "flag value");
}

/// Prove one cmp immediate form: operand capture with a constant source,
/// no register writes.
fn prove_immediate_cmp_form(assembly: &str, width: u32, immediate: u64, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let FlagState::Compare {
        left,
        right,
        width: actual,
    } = &state.flags
    else {
        panic!("cmp immediate form did not produce compare flags");
    };
    assert_eq!(*actual, width, "unexpected cmp flag width");
    let reference_left = initial[7].extract(width - 1, 0);
    let reference_right = BV::from_u64(context, immediate, width);
    assert_proved_equal(context, left, &reference_left, "cmp left operand");
    assert_proved_equal(context, right, &reference_right, "cmp right operand");
    assert_proved_equal(
        context,
        &state.registers[7],
        &initial[7],
        "cmp must not write registers",
    );
}

/// Prove one test immediate form: flag value is the bitwise AND with a
/// constant source, no register writes.
fn prove_immediate_test_form(assembly: &str, width: u32, immediate: u64, context: &Context) {
    let (state, initial) = lift_symbolic_binary_form(assembly, context);
    let reference_left = initial[7].extract(width - 1, 0);
    let reference_right = BV::from_u64(context, immediate, width);
    let expected = reference_left.bvand(&reference_right);
    let FlagState::Result {
        value,
        width: actual,
    } = &state.flags
    else {
        panic!("test immediate form did not produce result flags");
    };
    assert_eq!(*actual, width, "unexpected test flag width");
    assert_proved_equal(context, value, &expected, "test flag value");
    assert_proved_equal(
        context,
        &state.registers[7],
        &initial[7],
        "test must not write registers",
    );
}

macro_rules! immediate_form_tests {
    ($(($name:ident, $assembly:expr, $width:expr, $kind:tt, $imm:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the immediate form; scope and
            /// exclusion discipline match the register-form proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                immediate_form_tests!(@prove $kind, $assembly, $width, $imm, &context);
            }
        )*
    };
    (@prove add, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_arithmetic_form($assembly, $width, false, $imm, $context)
    };
    (@prove sub, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_arithmetic_form($assembly, $width, true, $imm, $context)
    };
    (@prove and, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_logical_form($assembly, $width, BitwiseReference::And, $imm, $context)
    };
    (@prove or, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_logical_form($assembly, $width, BitwiseReference::Or, $imm, $context)
    };
    (@prove xor, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_logical_form($assembly, $width, BitwiseReference::Xor, $imm, $context)
    };
    (@prove cmp, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_cmp_form($assembly, $width, $imm, $context)
    };
    (@prove test, $assembly:expr, $width:expr, $imm:expr, $context:expr) => {
        prove_immediate_test_form($assembly, $width, $imm, $context)
    };
}

immediate_form_tests!(
    (
        addq_imm5_form_matches_independent_reference_semantics,
        "addq $5, %rdi",
        64,
        add,
        5
    ),
    (
        addq_imm_neg1_form_matches_independent_reference_semantics,
        "addq $-1, %rdi",
        64,
        add,
        u64::MAX
    ),
    (
        addq_imm_large_positive_form_matches_independent_reference_semantics,
        "addq $0x7fffffff, %rdi",
        64,
        add,
        0x7fffffff
    ),
    (
        subq_imm5_form_matches_independent_reference_semantics,
        "subq $5, %rdi",
        64,
        sub,
        5
    ),
    (
        subq_imm_neg1_form_matches_independent_reference_semantics,
        "subq $-1, %rdi",
        64,
        sub,
        u64::MAX
    ),
    (
        addl_imm5_form_matches_independent_reference_semantics,
        "addl $5, %edi",
        32,
        add,
        5
    ),
    (
        subl_imm_neg1_form_matches_independent_reference_semantics,
        "subl $-1, %edi",
        32,
        sub,
        0xffffffff
    ),
    (
        andq_imm_mask_form_matches_independent_reference_semantics,
        "andq $0xff, %rdi",
        64,
        and,
        0xff
    ),
    (
        orq_imm_neg1_form_matches_independent_reference_semantics,
        "orq $-1, %rdi",
        64,
        or,
        u64::MAX
    ),
    (
        xorl_imm_mask_form_matches_independent_reference_semantics,
        "xorl $0xff, %edi",
        32,
        xor,
        0xff
    ),
    (
        cmpq_imm5_form_matches_independent_reference_semantics,
        "cmpq $5, %rdi",
        64,
        cmp,
        5
    ),
    (
        cmpl_imm_neg1_form_matches_independent_reference_semantics,
        "cmpl $-1, %edi",
        32,
        cmp,
        0xffffffff
    ),
    (
        testq_imm_mask_form_matches_independent_reference_semantics,
        "testq $0xff, %rdi",
        64,
        test,
        0xff
    ),
    (
        testl_imm_neg1_form_matches_independent_reference_semantics,
        "testl $-1, %edi",
        32,
        test,
        0xffffffff
    ),
    // Regression pin for the imm32 sign-extension fix (mumei#1532): the
    // textual operand `$0x80000000` encodes as imm32 0x80000000, which the
    // CPU sign-extends — the reference constant is the sign-extended value.
    (
        addq_imm32_sign_extension_boundary_matches_independent_reference_semantics,
        "addq $0x80000000, %rdi",
        64,
        add,
        0xffffffff80000000
    ),
    (
        cmpq_imm32_sign_extension_boundary_matches_independent_reference_semantics,
        "cmpq $0x80000000, %rdi",
        64,
        cmp,
        0xffffffff80000000
    ),
);

/// Lift a multi-instruction symbolic sequence and return the final state
/// plus symbolic initial registers — shared by the memory-form proofs.
fn lift_symbolic_sequence<'ctx>(
    assembly: &[&str],
    context: &'ctx Context,
) -> (MachineState<'ctx>, Vec<BV<'ctx>>) {
    let suite = Suite::new(context, ReturnClass::I64);
    let instructions = instructions(assembly);
    let end = instructions.len() - 1;
    let mut probe = Probe::symbolic(end, context);
    let mut lifted = lift_inner(
        &instructions,
        instructions.len() as u64,
        &suite.model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    )
    .expect("memory forms stay inside the lifter profile");
    assert_eq!(lifted.paths.len(), 1);
    let path = lifted.paths.pop().unwrap();
    assert!(path.path_conditions.is_empty());
    let state = probe.final_state.expect("sequence reaches retq");
    let initial = probe.symbolic_registers.expect("symbolic pilot seeds");
    (state, initial)
}

/// Prove one store→load roundtrip: the independent reference is the
/// architectural roundtrip axiom — a load of the address just stored yields
/// the stored value — written without any of the lifter's array machinery.
/// `expected` selects which initial register the loaded value must equal
/// (7 = rdi, 6 = rsi); for 32-bit forms the reference is the zero-extended
/// low half, matching the `movl` write semantics.
fn prove_memory_roundtrip(
    assembly: &[&str],
    expected_source: usize,
    width: u32,
    context: &Context,
) {
    let (state, initial) = lift_symbolic_sequence(assembly, context);
    let reference = if width == 64 {
        initial[expected_source].clone()
    } else {
        initial[expected_source].extract(31, 0).zero_ext(32)
    };
    assert_proved_equal(
        context,
        &state.registers[0],
        &reference,
        "store→load roundtrip value",
    );
}

macro_rules! memory_roundtrip_tests {
    ($(($name:ident, $assembly:expr, $src:expr, $width:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the memory roundtrip form;
            /// scope and exclusion discipline match the arithmetic proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                prove_memory_roundtrip(&$assembly, $src, $width, &context);
            }
        )*
    };
}

memory_roundtrip_tests!(
    (
        movq_store_load_roundtrip_matches_independent_reference_semantics,
        ["movq %rdi, -8(%rsp)", "movq -8(%rsp), %rax"],
        7,
        64
    ),
    (
        movq_store_load_deeper_slot_matches_independent_reference_semantics,
        ["movq %rsi, -16(%rsp)", "movq -16(%rsp), %rax"],
        6,
        64
    ),
    (
        movq_distinct_slots_do_not_alias_matches_independent_reference_semantics,
        [
            "movq %rdi, -8(%rsp)",
            "movq %rsi, -16(%rsp)",
            "movq -8(%rsp), %rax"
        ],
        7,
        64
    ),
    (
        movq_last_write_wins_matches_independent_reference_semantics,
        [
            "movq %rdi, -8(%rsp)",
            "movq %rsi, -8(%rsp)",
            "movq -8(%rsp), %rax"
        ],
        6,
        64
    ),
);

/// Prove load-load coherence for one unwritten slot: two loads of the same
/// address yield the same value — the independent reference is the memory
/// coherence axiom (a memory cell has one value at a time), not any lifter
/// array detail. The loaded value itself is unconstrained (fresh frame
/// contents) and correctly remains so.
fn prove_load_load_coherence(assembly: &[&str], context: &Context) {
    let (state, _) = lift_symbolic_sequence(assembly, context);
    assert_proved_equal(
        context,
        &state.registers[0],
        &state.registers[2],
        "two loads of one address must agree",
    );
}

/// Prove a store→load chain: rdi stored to one slot, reloaded, stored to a
/// second slot and loaded again — the final value is rdi. The independent
/// reference is value preservation through memory copies.
fn prove_store_load_chain(assembly: &[&str], context: &Context) {
    let (state, initial) = lift_symbolic_sequence(assembly, context);
    assert_proved_equal(
        context,
        &state.registers[2],
        &initial[7],
        "store→load chain preserves the value",
    );
}

macro_rules! memory_semantics_tests {
    ($(($name:ident, $assembly:expr, $kind:tt)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the memory form; scope and
            /// exclusion discipline match the roundtrip proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                memory_semantics_tests!(@prove $kind, $assembly, &context);
            }
        )*
    };
    (@prove coherence, $assembly:expr, $context:expr) => {
        prove_load_load_coherence(&$assembly, $context)
    };
    (@prove chain, $assembly:expr, $context:expr) => {
        prove_store_load_chain(&$assembly, $context)
    };
    (@prove roundtrip64, $assembly:expr, $context:expr) => {
        prove_memory_roundtrip(&$assembly, 7, 64, $context)
    };
}

memory_semantics_tests!(
    (
        movq_offset24_roundtrip_matches_independent_reference_semantics,
        ["movq %rdi, -24(%rsp)", "movq -24(%rsp), %rax"],
        roundtrip64
    ),
    (
        movq_load_load_coherence_matches_independent_reference_semantics,
        ["movq -16(%rsp), %rax", "movq -16(%rsp), %rdx"],
        coherence
    ),
    (
        movq_store_load_chain_matches_independent_reference_semantics,
        [
            "movq %rdi, -8(%rsp)",
            "movq -8(%rsp), %rax",
            "movq %rax, -16(%rsp)",
            "movq -16(%rsp), %rdx"
        ],
        chain
    ),
);

/// Prove one cmp/test → jcc two-path chain end to end: the branch splits
/// into a taken and a not-taken path with distinguishable return values, and
/// each path's condition must be logically equivalent to the independent
/// architectural reference condition (taken) or its negation (not-taken).
/// This closes the chain through control flow — `condition_for_flags` is
/// the same formulation the setcc proofs validated, here exercised via the
/// branch-splitting machinery itself.
fn prove_jcc_two_path_form(
    producer: &str,
    suffix: &str,
    width: u32,
    is_cmp: bool,
    context: &Context,
) {
    let suite = Suite::new(context, ReturnClass::I64);
    let branch = format!("j{suffix} 2");
    let owned: Vec<&str> = vec![
        producer,
        branch.as_str(),
        "movq $0, %rax",
        "jmp 1",
        "movq $1, %rax",
    ];
    let instructions = instructions(&owned);
    // The reference must range over the SAME symbolic constants the lifter
    // seeds, so the probe is constructed manually with our own inputs. `end`
    // is set beyond the sequence so the probe never records a final state —
    // with two paths both reaching retq, the probe's single-final-state
    // assertion would otherwise fire. Index-1 observation happens before the
    // split, exactly once.
    let inputs: Vec<BV> = (0..16)
        .map(|index| BV::fresh_const(context, &format!("jcc_chain_input_{index}"), 64))
        .collect();
    let mut probe = Probe {
        input: Snapshot::default(),
        symbolic_registers: Some(inputs.clone()),
        initial_input_memory: None,
        end: usize::MAX,
        local_at: None,
        flags_before: None,
        final_state: None,
        local: None,
    };
    let lifted = lift_inner(
        &instructions,
        instructions.len() as u64,
        &suite.model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    )
    .expect("jcc chain forms stay inside the lifter profile");
    assert_eq!(lifted.paths.len(), 2, "jcc chain must split into two paths");
    let left = inputs[7].extract(width - 1, 0);
    let right = inputs[6].extract(width - 1, 0);
    let reference = if is_cmp {
        cmp_condition_reference(context, &left, &right, width, suffix)
    } else {
        test_condition_reference(context, &left, &right, width, suffix)
    };
    for path in &lifted.paths {
        assert_eq!(
            path.path_conditions.len(),
            1,
            "one branch condition per path"
        );
        let condition = &path.path_conditions[0];
        let return_value = &path.return_values[0];
        match return_value.as_u64() {
            Some(1) => assert_proved_bool_equal(
                context,
                condition,
                &reference,
                "taken path condition must be the reference condition",
            ),
            Some(0) => assert_proved_bool_equal(
                context,
                condition,
                &reference.not(),
                "not-taken path condition must be the negated reference",
            ),
            other => panic!("unexpected chain return value: {other:?}"),
        }
    }
}

macro_rules! jcc_chain_tests {
    ($(($name:ident, $producer:expr, $suffix:expr, $width:expr, $cmp:expr)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the jcc two-path chain; scope
            /// and exclusion discipline match the setcc chain proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                prove_jcc_two_path_form($producer, $suffix, $width, $cmp, &context);
            }
        )*
    };
}

jcc_chain_tests!(
    (
        cmpq_jl_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "l",
        64,
        true
    ),
    (
        cmpq_jle_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "le",
        64,
        true
    ),
    (
        cmpq_jg_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "g",
        64,
        true
    ),
    (
        cmpq_jge_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "ge",
        64,
        true
    ),
    (
        cmpq_je_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "e",
        64,
        true
    ),
    (
        cmpq_jne_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "ne",
        64,
        true
    ),
    (
        cmpq_jb_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "b",
        64,
        true
    ),
    (
        cmpq_ja_chain_matches_independent_reference_semantics,
        "cmpq %rsi, %rdi",
        "a",
        64,
        true
    ),
    (
        cmpl_jl_chain_matches_independent_reference_semantics,
        "cmpl %esi, %edi",
        "l",
        32,
        true
    ),
    (
        testq_je_chain_matches_independent_reference_semantics,
        "testq %rsi, %rdi",
        "e",
        64,
        false
    ),
    (
        testq_jne_chain_matches_independent_reference_semantics,
        "testq %rsi, %rdi",
        "ne",
        64,
        false
    ),
);

/// Prove one input-memory coherence form: two loads of the same pointer
/// address agree — the memory coherence axiom over read-only input memory.
fn prove_input_memory_coherence(assembly: &[&str], context: &Context) {
    let (state, _) = lift_symbolic_sequence(assembly, context);
    assert_proved_equal(
        context,
        &state.registers[0],
        &state.registers[2],
        "two loads of one input-memory address must agree",
    );
}

/// Prove distinct-offset non-interference: loading `8(%rdi)` does not
/// constrain what `(%rdi)` reads — the two cells are independent free
/// memory contents. The proof obligation is the negative one: asserting
/// the two loads are FORCED equal must be satisfiable-false, i.e. there
/// exist inputs where they differ (memory independence), formalized as the
/// equality of the loads NOT being a theorem. Plus each load is coherent
/// with itself through a repeated load.
fn prove_input_memory_independence(assembly: &[&str], context: &Context) {
    let (state, _) = lift_symbolic_sequence(assembly, context);
    // Positive: repeated load of the same address agrees (coherence).
    assert_proved_equal(
        context,
        &state.registers[0],
        &state.registers[3],
        "repeated load of one input-memory address must agree",
    );
    // Independence: the equality of the two distinct cells must NOT be a
    // theorem — if it were, the cells would be aliased.
    let solver = Solver::new(context);
    solver.assert(&state.registers[0]._eq(&state.registers[2]).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "distinct input-memory cells must be independent, but they are aliased"
    );
}

/// Prove the address wraparound semantics: `(%rdi)` and `8(%rdi)` coincide
/// exactly when base + 8 wraps to base, which never happens for
/// displacement 8 — instead prove the positive direction: a load at
/// `(%rdi)` and at `-8+8` arithmetic agree when the same effective address
/// is formed. Simpler honest form: loading `(%rdi)` after forming the same
/// address as `0(%rdi)` — identity of displacement zero.
fn prove_input_memory_zero_displacement(assembly: &[&str], context: &Context) {
    let (state, _) = lift_symbolic_sequence(assembly, context);
    assert_proved_equal(
        context,
        &state.registers[0],
        &state.registers[2],
        "zero-displacement and explicit-zero loads must agree",
    );
}

macro_rules! input_memory_tests {
    ($(($name:ident, $assembly:expr, $kind:tt)),* $(,)?) => {
        $(
            /// Independent-semantics proof for the input-memory form; scope
            /// and exclusion discipline match the frame-memory proofs.
            #[test]
            fn $name() {
                let context = Context::new(&Config::new());
                input_memory_tests!(@prove $kind, $assembly, &context);
            }
        )*
    };
    (@prove coherence, $assembly:expr, $context:expr) => {
        prove_input_memory_coherence(&$assembly, $context)
    };
    (@prove independence, $assembly:expr, $context:expr) => {
        prove_input_memory_independence(&$assembly, $context)
    };
    (@prove zerodisp, $assembly:expr, $context:expr) => {
        prove_input_memory_zero_displacement(&$assembly, $context)
    };
}

input_memory_tests!(
    (
        input_memory_load_coherence_matches_independent_reference_semantics,
        ["movq 8(%rdi), %rax", "movq 8(%rdi), %rdx"],
        coherence
    ),
    (
        input_memory_distinct_offsets_independent_matches_independent_reference_semantics,
        [
            "movq (%rdi), %rax",
            "movq 8(%rdi), %rdx",
            "movq (%rdi), %rbx"
        ],
        independence
    ),
    (
        input_memory_zero_displacement_matches_independent_reference_semantics,
        ["movq (%rdi), %rax", "movq 0(%rdi), %rdx"],
        zerodisp
    ),
);

/// Build the array-parameter fixture model: `parts` is the first parameter,
/// so SysV places the length in `rdi` and the data pointer in `rsi`; `n`
/// follows in `rdx`.
fn array_fixture_model<'ctx>(context: &'ctx Context) -> PureI64Body<'ctx> {
    encode_pure_i64_module(
        "atom fixture(parts: [i64], n: i64) -> i64 requires: len(parts) == n && n >= 4; ensures: true; body: { 0 };",
        context,
        true,
        RefinedAdmission::CompositeV26,
    )
    .unwrap()
    .pop()
    .unwrap()
}

fn lift_symbolic_array_sequence<'ctx>(
    assembly: &[&str],
    context: &'ctx Context,
) -> (MachineState<'ctx>, Array<'ctx>, Vec<BV<'ctx>>) {
    let (probe, store) = lift_symbolic_array_probe(assembly, context);
    let state = probe.final_state.expect("sequence reaches retq");
    let initial = probe.symbolic_registers.expect("symbolic pilot seeds");
    (state, store, initial)
}

fn lift_symbolic_array_probe<'ctx>(
    assembly: &[&str],
    context: &'ctx Context,
) -> (Probe<'ctx>, Array<'ctx>) {
    let model = array_fixture_model(context);
    let instructions = instructions(assembly);
    let end = instructions.len() - 1;
    let mut probe = Probe::symbolic(end, context);
    let mut lifted = lift_inner(
        &instructions,
        instructions.len() as u64,
        &model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    )
    .expect("constant-index array forms stay inside the lifter profile");
    assert_eq!(lifted.paths.len(), 1);
    let path = lifted.paths.pop().unwrap();
    assert!(path.path_conditions.is_empty());
    let (_, store) = model.array_params[0].as_ref().expect("array fixture");
    (probe, store.clone())
}

/// The byte-scaling proof the array-parameter binding depends on: a machine
/// load at byte displacement `8k` off the array pointer register reads
/// element `k` of the array store — the same term the IR encoding selects —
/// written here against an independent element-indexed reference with no
/// lifter machinery. If the scaling were wrong (a missing or doubled
/// division by 8) these equalities would not be theorems.
#[test]
fn array_parameter_load_scaling_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, store, _) = lift_symbolic_array_sequence(
        [
            "movq (%rsi), %rax",
            "movq 8(%rsi), %rdx",
            "movq 16(%rsi), %rbx",
        ]
        .as_slice(),
        &context,
    );
    for (register, index) in [(0usize, 0i64), (2, 1), (3, 2)] {
        let cell = store
            .select(&BV::from_i64(&context, index, 64))
            .as_bv()
            .expect("array cells are bit-vectors");
        assert_proved_equal(
            &context,
            &state.registers[register],
            &cell,
            "byte displacement 8k off the array pointer must read element k",
        );
    }
    let solver = Solver::new(&context);
    let one = store
        .select(&BV::from_i64(&context, 1, 64))
        .as_bv()
        .unwrap();
    let two = store
        .select(&BV::from_i64(&context, 2, 64))
        .as_bv()
        .unwrap();
    solver.assert(&one._eq(&two).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "array elements must be independent cells"
    );
}

/// Reads through a register that does not hold the array pointer must not
/// observe array contents: they fall back to the disconnected input-memory
/// array, so a dependency can only degrade the comparison to `Different` —
/// the safe direction. Prove the disconnect by showing the fallback value
/// is independent of the array cell at the same byte displacement.
#[test]
fn array_parameter_non_pointer_base_reads_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    let (state, store, _) =
        lift_symbolic_array_sequence(["movq 8(%rdx), %rax"].as_slice(), &context);
    let cell = store
        .select(&BV::from_i64(&context, 1, 64))
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "reads through non-pointer bases must be independent of array contents"
    );
}

/// Scaled-index (SIB) array forms: the independent reference is the
/// architectural effective-address composition — byte address = base +
/// index * scale + displacement in wrapping arithmetic — together with the
/// element geometry fact that scale 8 spans exactly one element per index
/// step, so the element index is `index + displacement/8`. Written here
/// with no lifter machinery; the quantification over the symbolic index
/// register covers every index value including the wrap-around region.
#[test]
fn array_parameter_sib_load_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq (%rsi,%rcx,8), %rax"].as_slice(), &context);
    let index = &initial[1]; // rcx
    let cell = store
        .select(index)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "scaled-index load at scale 8 must read the element at the index register",
    );
}

#[test]
fn array_parameter_sib_displacement_composition_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq 16(%rsi,%rcx,8), %rax"].as_slice(), &context);
    let index = &initial[1]; // rcx
    let element = index.bvadd(&BV::from_i64(&context, 2, 64));
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "byte displacement 16 at scale 8 must read element index + 2",
    );
}

/// `leaq`-composed array addresses: the independent reference is again the
/// architectural effective-address composition, but with the base register
/// itself holding a composed term `seed + index*8 + disp` produced by a
/// prior `leaq`. Element geometry is unchanged — every scale-8 step spans
/// exactly one element — so the element index is the sum of the composed
/// index terms and the constant byte displacements divided by 8. Written
/// with no lifter machinery; the symbolic index register quantifies over
/// every index value.
#[test]
fn array_parameter_leaq_composed_load_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        ["leaq 8(%rsi,%rcx,8), %rbx", "movq (%rbx), %rax"].as_slice(),
        &context,
    );
    let index = &initial[1]; // rcx
    let element = index.bvadd(&BV::from_i64(&context, 1, 64));
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "leaq-composed scale-8 base must read element index + displacement/8",
    );
}

#[test]
fn array_parameter_leaq_displacement_zero_and_sixteen_compose() {
    let context = Context::new(&Config::new());
    for (displacement, element_offset) in [(0i64, 0i64), (16, 2)] {
        let lea = format!("leaq {displacement}(%rsi,%rcx,8), %rbx");
        let (state, store, initial) =
            lift_symbolic_array_sequence([lea.as_str(), "movq (%rbx), %rax"].as_slice(), &context);
        let index = &initial[1]; // rcx
        let element = index.bvadd(&BV::from_i64(&context, element_offset, 64));
        let cell = store
            .select(&element)
            .as_bv()
            .expect("array cells are bit-vectors");
        assert_proved_equal(
            &context,
            &state.registers[0],
            &cell,
            "leaq composition must scale byte displacement into element units",
        );
    }
}

#[test]
fn array_parameter_leaq_composed_base_plus_load_index_composes_indices() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        ["leaq (%rsi,%rcx,8), %rbx", "movq (%rbx,%rdx,8), %rax"].as_slice(),
        &context,
    );
    let element = initial[1].bvadd(&initial[2]); // rcx + rdx
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "composed base index and load index must add in element units",
    );
}

#[test]
fn array_parameter_leaq_multi_instruction_composition_matches() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        [
            "leaq 8(%rsi,%rcx,8), %rbx",
            "leaq 8(%rbx), %r10",
            "movq (%r10), %rax",
        ]
        .as_slice(),
        &context,
    );
    let element = initial[1].bvadd(&BV::from_i64(&context, 2, 64)); // rcx + 2
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "chained leaq composition must accumulate byte displacements",
    );
}

#[test]
fn array_parameter_copy_plus_leaq_composition_matches() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        [
            "movq %rsi, %r10",
            "leaq 8(%r10,%rcx,8), %rbx",
            "movq (%rbx), %rax",
        ]
        .as_slice(),
        &context,
    );
    let element = initial[1].bvadd(&BV::from_i64(&context, 1, 64)); // rcx + 1
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "copy-propagated array seed composed through leaq must still bind",
    );
}

/// Mis-composition witnesses: forms the recognizer must reject fall back to
/// free input memory, so their values are independent of every array cell —
/// the comparison can only degrade to `Different`, never silently accept a
/// wrong element. Prove the disconnect with satisfiability.
#[test]
fn array_parameter_leaq_non_eight_scales_read_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    for scale in [1, 2, 4] {
        let lea = format!("leaq (%rsi,%rcx,{scale}), %rbx");
        let (state, store, initial) =
            lift_symbolic_array_sequence([lea.as_str(), "movq (%rbx), %rax"].as_slice(), &context);
        let cell = store
            .select(&initial[1])
            .as_bv()
            .expect("array cells are bit-vectors");
        let solver = Solver::new(&context);
        solver.assert(&state.registers[0]._eq(&cell).not());
        assert_eq!(
            solver.check(),
            z3::SatResult::Sat,
            "scale-{scale} leaq composition must stay disconnected from array contents"
        );
    }
}

#[test]
fn array_parameter_addq_composed_base_reads_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        ["movq %rsi, %rbx", "addq %rcx, %rbx", "movq (%rbx), %rax"].as_slice(),
        &context,
    );
    let cell = store
        .select(&initial[1])
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "addq byte-wise composition is not element addressing and must stay disconnected"
    );
}

#[test]
fn array_parameter_leaq_non_array_base_reads_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        ["leaq (%rdi,%rcx,8), %rbx", "movq (%rbx), %rax"].as_slice(),
        &context,
    );
    let cell = store
        .select(&initial[1])
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "composition off a non-array base must stay disconnected"
    );
}

#[test]
fn array_parameter_leaq_negative_displacement_reads_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        ["leaq -8(%rsi,%rcx,8), %rbx", "movq (%rbx), %rax"].as_slice(),
        &context,
    );
    // A negative byte displacement underflows the element index for small
    // indices; the binding must reject it and fall back, so the loaded value
    // is independent of the would-be element cell at index rcx - 1.
    let element = initial[1].bvadd(&BV::from_i64(&context, -1, 64));
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "negative displacement composition must stay disconnected"
    );
}

/// The arithmetic justification the element-index composition rests on:
/// byte address `base + index*8 + disp` equals `base + (index + disp/8)*8`
/// in wrapping 64-bit arithmetic — distributivity of multiplication over
/// addition in the modular ring, valid exactly because no division or
/// truncation is involved. Proved as a standalone theorem over fully
/// symbolic values so the lifter's composition rule is pinned independently
/// of any instruction form.
#[test]
fn scaled_index_element_composition_is_wrapping_ring_distributivity() {
    let context = Context::new(&Config::new());
    let base = BV::fresh_const(&context, "composition_base", 64);
    let index = BV::fresh_const(&context, "composition_index", 64);
    for disp in [0i64, 8, 16, 64] {
        let eight = BV::from_u64(&context, 8, 64);
        let byte_address = base
            .bvadd(&index.bvmul(&eight))
            .bvadd(&BV::from_i64(&context, disp, 64));
        let composed = base.bvadd(
            &index
                .bvadd(&BV::from_i64(&context, disp / 8, 64))
                .bvmul(&eight),
        );
        assert_proved_equal(
            &context,
            &byte_address,
            &composed,
            "element-index composition must match byte-address arithmetic in the modular ring",
        );
    }
}

#[test]
fn array_parameter_sib_non8_scale_reads_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq (%rsi,%rcx,4), %rax"].as_slice(), &context);
    let index = &initial[1]; // rcx
    let cell = store
        .select(index)
        .as_bv()
        .expect("array cells are bit-vectors");
    // Scale 4 is not element-aligned for every index value, so the load
    // falls back to the free input memory: equality with the array cell at
    // the same index must NOT be a theorem.
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "scale-4 indexed loads must be independent of array contents"
    );
}

#[test]
fn array_parameter_sib_and_constant_index_forms_agree() {
    let context = Context::new(&Config::new());
    // A materialized constant index through a register must read the same
    // element as the constant-displacement form — the two addressing paths
    // are interchangeable when the index value coincides.
    let (state, store, _) = lift_symbolic_array_sequence(
        [
            "movq $1, %rbx",
            "movq (%rsi,%rbx,8), %rax",
            "movq 8(%rsi), %rdx",
        ]
        .as_slice(),
        &context,
    );
    let cell = store
        .select(&BV::from_i64(&context, 1, 64))
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "register-indexed load of a materialized constant must read element 1",
    );
    assert_proved_equal(
        &context,
        &state.registers[0],
        &state.registers[2],
        "scaled-index and constant-displacement forms of the same element must agree",
    );
}

#[test]
fn array_parameter_sib_load_coherence_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, _, _) = lift_symbolic_array_sequence(
        ["movq (%rsi,%rcx,8), %rax", "movq (%rsi,%rcx,8), %rdx"].as_slice(),
        &context,
    );
    assert_proved_equal(
        &context,
        &state.registers[0],
        &state.registers[2],
        "two scaled-index loads of one address must agree",
    );
}

/// Run one array-fixture sequence expecting the lifter to reject it
/// fail-closed. Rejection pinning is the negative-control counterpart of
/// the positive semantics proofs: an admitted-form boundary that silently
/// widened would turn these into lifts, so the test fails loudly instead.
fn assert_array_sequence_outside_profile(assembly: &[&str], context: &Context, what: &str) {
    let model = array_fixture_model(context);
    let instructions = instructions(assembly);
    let end = instructions.len() - 1;
    let mut probe = Probe::symbolic(end, context);
    let result = lift_inner(
        &instructions,
        instructions.len() as u64,
        &model,
        &BTreeMap::new(),
        context,
        Some(&mut probe),
    );
    assert!(
        matches!(result, Err(FunctionOutcome::OutsideProfile(_))),
        "{what}: expected fail-closed outside-profile rejection, got {}",
        match &result {
            Err(outcome) => format!("unexpected outcome {outcome:?}"),
            Ok(_) => "a successful lift".to_string(),
        }
    );
}

/// Misaligned displacements cannot denote whole elements in a qword-array
/// model, so the lifter rejects them rather than truncate the index. This
/// is the central fail-closed property the scale-8 binding relies on: the
/// element-index composition `index + displacement/8` is exact precisely
/// because no misaligned displacement ever reaches it.
#[test]
fn sib_misaligned_displacement_is_fail_closed() {
    let context = Context::new(&Config::new());
    for assembly in [
        "movq 4(%rsi,%rcx,8), %rax",
        "movq 12(%rsi,%rcx,8), %rax",
        "movq 1(%rsi,%rcx,8), %rax",
        "movq 4(%rsi), %rax",
        "movq 7(%rsi), %rax",
    ] {
        assert_array_sequence_outside_profile(
            &[assembly, "retq"],
            &context,
            "misaligned displacement",
        );
    }
}

/// Negative displacements index before the array base. They are outside
/// what the caller contract can bound, so the lifter rejects them rather
/// than model an underflowing element index.
#[test]
fn sib_negative_displacement_is_fail_closed() {
    let context = Context::new(&Config::new());
    for assembly in [
        "movq -8(%rsi,%rcx,8), %rax",
        "movq -64(%rsi,%rcx,8), %rax",
        "movq -8(%rsi), %rax",
    ] {
        assert_array_sequence_outside_profile(
            &[assembly, "retq"],
            &context,
            "negative displacement",
        );
    }
}

/// The stack pointer is not a valid index register in the admitted forms
/// (its encoding means no-index in the hardware SIB byte, so admitting it
/// would misread the machine code), and scales other than 1/2/4/8 have no
/// encoding at all. Both stay fail-closed.
#[test]
fn sib_rsp_index_and_unencodable_scale_are_fail_closed() {
    let context = Context::new(&Config::new());
    for assembly in [
        "movq (%rsi,%rsp,8), %rax",
        "movq 8(%rsi,%rsp,8), %rax",
        "movq (%rsi,%rcx,3), %rax",
        "movq (%rsi,%rcx,16), %rax",
    ] {
        assert_array_sequence_outside_profile(
            &[assembly, "retq"],
            &context,
            "unencodable index register or scale",
        );
    }
}

/// Wrong-scale-interpretation control: the scale-8 read must NOT coincide
/// with the array cell at the byte-scaled index `index*8` — the
/// misreading a lifter would produce if it forgot that the byte address
/// divides back down to an element index. Satisfiability of the
/// inequality proves the two terms are genuinely different, so the
/// positive proofs are not vacuously equating everything.
#[test]
fn sib_byte_index_misread_as_element_index_is_refuted() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq (%rsi,%rcx,8), %rax"].as_slice(), &context);
    let index = &initial[1]; // rcx
    let byte_scaled = index.bvmul(&BV::from_i64(&context, 8, 64));
    let wrong_cell = store
        .select(&byte_scaled)
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&wrong_cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "the scale-8 read must be able to differ from the byte-scaled misreading"
    );
}

/// Companion control for the displacement division: at displacement 16
/// the element index is `index + 2`, not `index + 16` — the misreading a
/// lifter would produce if it added the byte displacement straight onto
/// the element index without dividing by the element size.
#[test]
fn sib_undivided_displacement_misread_is_refuted() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq 16(%rsi,%rcx,8), %rax"].as_slice(), &context);
    let index = &initial[1]; // rcx
    let wrong_index = index.bvadd(&BV::from_i64(&context, 16, 64));
    let wrong_cell = store
        .select(&wrong_index)
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&wrong_cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "the displaced read must be able to differ from the undivided-displacement misreading"
    );
}

/// Scales 1 and 2 join scale 4 in the fallback: none of them is
/// element-aligned for every index value, so reads through them must be
/// independent of array contents.
#[test]
fn sib_scale1_and_scale2_read_disconnected_input_memory() {
    let context = Context::new(&Config::new());
    for scale in [1u64, 2] {
        let assembly = format!("movq (%rsi,%rcx,{scale}), %rax");
        let (state, store, initial) =
            lift_symbolic_array_sequence([assembly.as_str()].as_slice(), &context);
        let index = &initial[1]; // rcx
        let cell = store
            .select(index)
            .as_bv()
            .expect("array cells are bit-vectors");
        let solver = Solver::new(&context);
        solver.assert(&state.registers[0]._eq(&cell).not());
        assert_eq!(
            solver.check(),
            z3::SatResult::Sat,
            "scale-{scale} indexed loads must be independent of array contents"
        );
    }
}

/// Byte-memory fallback confusion control: two fallback reads at
/// different byte addresses must not be aliased to each other. If the
/// fallback memory collapsed distinct addresses (or aliased the array
/// store), a wrong-value acceptance could pass unnoticed.
#[test]
fn sib_fallback_reads_at_distinct_addresses_are_independent() {
    let context = Context::new(&Config::new());
    let (state, _, _) = lift_symbolic_array_sequence(
        ["movq (%rsi,%rcx,4), %rax", "movq 8(%rsi,%rcx,4), %rdx"].as_slice(),
        &context,
    );
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&state.registers[2]).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "fallback reads at distinct byte addresses must be able to differ"
    );
}

#[test]
fn sib_fallback_reads_match_exact_wrapping_byte_addresses() {
    let context = Context::new(&Config::new());
    for (assembly, base, index, scale_shift, displacement, destination) in [
        ("movq (%rsi,%rcx,1), %rax", 6, 1, 0, 0, 0),
        ("movq 8(%rsi,%rcx,2), %rax", 6, 1, 1, 8, 0),
        ("movq 16(%rsi,%rcx,4), %rax", 6, 1, 2, 16, 0),
        ("movq 8(%r8,%rsi,1), %rax", 8, 6, 0, 8, 0),
        ("movq 8(%r8,%rsi,2), %rax", 8, 6, 1, 8, 0),
        ("movq 16(%r8,%rsi,4), %rax", 8, 6, 2, 16, 0),
        ("movq 2147483640(%r8,%rsi,8), %rax", 8, 6, 3, 2147483640, 0),
        ("movq 16(%r8,%r12,4), %r8", 8, 12, 2, 16, 8),
        ("movq 16(%r8,%rcx,8), %rcx", 8, 1, 3, 16, 1),
    ] {
        let (probe, _) = lift_symbolic_array_probe(&[assembly], &context);
        let state = probe.final_state.expect("fallback load reaches retq");
        assert!(state.used_input_memory, "{assembly}");
        let registers = probe.symbolic_registers.expect("symbolic pilot seeds");
        let memory = probe.initial_input_memory.expect("entry input memory");
        let scaled_index = registers[index].bvshl(&BV::from_u64(&context, scale_shift, 64));
        let address = BV::from_u64(&context, displacement, 64)
            .bvadd(&registers[base])
            .bvadd(&scaled_index);
        let expected = memory.select(&address).as_bv().expect("qword cell");
        assert_proved_equal(&context, &state.registers[destination], &expected, assembly);
    }
}

#[test]
fn sib_fallback_wrong_byte_addresses_have_counterexamples() {
    let context = Context::new(&Config::new());
    for (scale, scale_shift, displacement) in [(1, 0, 8), (2, 1, 8), (4, 2, 16), (8, 3, 2147483640)]
    {
        let assembly = format!("movq {displacement}(%r8,%rsi,{scale}), %rax");
        let (probe, _) = lift_symbolic_array_probe(&[&assembly], &context);
        let state = probe.final_state.expect("fallback load reaches retq");
        let registers = probe.symbolic_registers.expect("symbolic pilot seeds");
        let memory = probe.initial_input_memory.expect("entry input memory");
        let base = &registers[8];
        let index = &registers[6];
        let displacement = BV::from_u64(&context, displacement, 64);
        let shift = BV::from_u64(&context, scale_shift, 64);
        let scaled_index = index.bvshl(&shift);
        let swapped = index.bvadd(&base.bvshl(&shift)).bvadd(&displacement);
        let unscaled = base.bvadd(index).bvadd(&displacement);
        let mut wrong_addresses = vec![
            ("index ignored", base.bvadd(&displacement)),
            ("displacement ignored", base.bvadd(&scaled_index)),
        ];
        if scale == 1 {
            assert_proved_equal(
                &context,
                &unscaled,
                &swapped,
                "scale-1 swap is indistinguishable",
            );
        } else {
            wrong_addresses.extend([
                ("scale ignored", unscaled),
                ("base and index swapped", swapped),
            ]);
        }
        for (mistake, address) in wrong_addresses {
            let wrong_value = memory.select(&address).as_bv().expect("qword cell");
            let solver = Solver::new(&context);
            solver.assert(&state.registers[0]._eq(&wrong_value).not());
            assert_eq!(solver.check(), SatResult::Sat, "{assembly}: {mistake}");
        }
    }
}

#[test]
fn sib_fallback_outside_profile_shapes_still_reject() {
    let context = Context::new(&Config::new());
    let model = array_fixture_model(&context);
    let mut rejected = Vec::new();
    for (base, index) in [("%rsi", "%rcx"), ("%r8", "%rsi")] {
        for scale in [1, 2, 4, 8] {
            rejected.extend([
                format!("movq 4({base},{index},{scale}), %rax"),
                format!("movq -8({base},{index},{scale}), %rax"),
                format!("movq 8({base},%rsp,{scale}), %rax"),
            ]);
        }
        for scale in [0, 3, 16] {
            rejected.push(format!("movq 8({base},{index},{scale}), %rax"));
        }
    }
    rejected.extend(
        [
            "movq 8(,%rcx,4), %rax",
            "movq 8(%esi,%ecx,4), %rax",
            "movq 8(%rsi,%rcx,4), %rsp",
            "movq %rax, 8(%rsi,%rcx,4)",
            "movl 8(%rsi,%rcx,4), %eax",
            "movb 8(%r8,%rsi,8), %al",
            "addq 8(%r8,%rsi,8), %rax",
        ]
        .map(str::to_owned),
    );
    for assembly in rejected {
        let instructions = instructions(&[&assembly]);
        let failure = lift(
            &instructions,
            instructions.len() as u64,
            &model,
            &BTreeMap::new(),
            &context,
        )
        .err();
        assert_eq!(
            failure,
            Some(FunctionOutcome::OutsideProfile("unsupported_instruction")),
            "{assembly}",
        );
    }
}

/// Base-confusion control: the array pointer register appearing in the
/// *index* position does not bind the read to the array — the base
/// register is what carries the pointer. `%rcx` is not the array base, so
/// this read must be independent of array contents even though `%rsi`
/// sits in the index slot.
#[test]
fn sib_array_pointer_in_index_position_does_not_bind_the_array() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq (%rcx,%rsi,8), %rax"].as_slice(), &context);
    let index = &initial[6]; // rsi, in the index position here
    let cell = store
        .select(index)
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "a non-pointer base must not bind the array even with the pointer in the index slot"
    );
}

/// The base binding is by value identity of the pointer term: copying the
/// pointer into another register copies the same bit-vector term, so a
/// read through the copy binds the array exactly as a read through the
/// original register does. That is sound — term identity implies value
/// equality in every model — and this test pins it positively: a copied
/// pointer reads the same element. (A merely value-equal but differently
/// constructed term does not bind; the binding is deliberately
/// syntactic, and widening it would need aliasing analysis.)
#[test]
fn sib_pointer_copy_base_reads_the_same_array_element() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        ["movq %rsi, %rbx", "movq (%rbx,%rcx,8), %rax"].as_slice(),
        &context,
    );
    let index = &initial[1]; // rcx
    let cell = store
        .select(index)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "a copied pointer must read the same array element as the original register",
    );
    // Companion control: reads through the copy and the original agree.
    let (state2, _, _) = lift_symbolic_array_sequence(
        [
            "movq %rsi, %rbx",
            "movq (%rbx,%rcx,8), %rax",
            "movq (%rsi,%rcx,8), %rdx",
        ]
        .as_slice(),
        &context,
    );
    assert_proved_equal(
        &context,
        &state2.registers[0],
        &state2.registers[2],
        "copied-pointer and original-pointer reads of one index must agree",
    );
}

/// Array element writes are outside the bounded profile in both
/// directions: the contract language admits array *parameters* as
/// read-only, and the machine side has no input-memory store path at
/// all. These tests pin the machine half — a store through the array
/// pointer register must reject fail-closed, never silently drop. The
/// machine half matters because nothing in the object file distinguishes
/// a mumei-compiled function from a hand-written one: the lifter cannot
/// rely on the IR side never producing such stores.
#[test]
fn array_element_store_is_fail_closed() {
    let context = Context::new(&Config::new());
    for assembly in [
        "movq %rax, (%rsi)",
        "movq %rax, 8(%rsi)",
        "movq %rax, 16(%rsi)",
        "movq %rax, (%rsi,%rcx,8)",
        "movq %rax, 64(%rsi,%rcx,8)",
        "movq $7, (%rsi)",
        "movq $0, 8(%rsi,%rcx,8)",
    ] {
        assert_array_sequence_outside_profile(&[assembly, "retq"], &context, "array element store");
    }
}

/// Stores through input-memory base registers that are not the array
/// pointer reject identically — there is no input-memory store path for
/// any base, so a write can never be silently dropped while the
/// corresponding read still binds.
#[test]
fn input_memory_store_through_any_base_is_fail_closed() {
    let context = Context::new(&Config::new());
    for assembly in [
        "movq %rax, (%rcx)",
        "movq %rax, 8(%rdx)",
        "movq %rax, (%rbx,%rcx,8)",
        "movq %rbx, 16(%rdi)",
    ] {
        assert_array_sequence_outside_profile(&[assembly, "retq"], &context, "input memory store");
    }
}

/// Write-then-read control: if a store were silently dropped rather than
/// rejected, the subsequent read would still lift and the comparison
/// could accept a function whose machine code mutates memory the IR does
/// not. The whole sequence must reject at the store.
#[test]
fn array_write_then_read_sequence_is_fail_closed() {
    let context = Context::new(&Config::new());
    for sequence in [
        ["movq %rax, (%rsi,%rcx,8)", "movq (%rsi,%rcx,8), %rdx"].as_slice(),
        ["movq $1, 8(%rsi)", "movq 8(%rsi), %rax"].as_slice(),
    ] {
        let mut full = sequence.to_vec();
        full.push("retq");
        assert_array_sequence_outside_profile(&full, &context, "write-then-read sequence");
    }
}

/// Read-only admission does not extend to width-variant forms: byte and
/// dword memory accesses through input memory are byte-granular in ways
/// the aligned-qword array model cannot represent, so they stay outside
/// the profile rather than mis-modeling aliasing.
#[test]
fn input_memory_width_variant_accesses_are_fail_closed() {
    let context = Context::new(&Config::new());
    for assembly in [
        "movl (%rsi), %eax",
        "movl (%rsi,%rcx,4), %eax",
        "movb (%rsi), %al",
        "movzbl (%rsi,%rcx,1), %eax",
    ] {
        assert_array_sequence_outside_profile(
            &[assembly, "retq"],
            &context,
            "width-variant input memory access",
        );
    }
}

/// Base-binding precision control: a register that is merely value-equal
/// to the array pointer — computed by an add/sub roundtrip rather than
/// copied — must NOT bind the array. The binding is syntactic on the
/// pointer term, which is sound (term identity implies value equality)
/// but deliberately incomplete; pinning the incompleteness matters
/// because silently widening the binding without aliasing analysis would
/// be unsound.
#[test]
fn sib_value_equal_non_identical_base_does_not_bind_the_array() {
    let context = Context::new(&Config::new());
    let (state, store, initial) = lift_symbolic_array_sequence(
        [
            "movq %rsi, %rbx",
            "addq $8, %rbx",
            "subq $8, %rbx",
            "movq (%rbx,%rcx,8), %rax",
        ]
        .as_slice(),
        &context,
    );
    let index = &initial[1]; // rcx
    let cell = store
        .select(index)
        .as_bv()
        .expect("array cells are bit-vectors");
    let solver = Solver::new(&context);
    solver.assert(&state.registers[0]._eq(&cell).not());
    assert_eq!(
        solver.check(),
        z3::SatResult::Sat,
        "a value-equal but non-identical base term must not bind the array"
    );
}

/// Positive coverage extension: a larger displacement composes end to
/// end, quantified over the symbolic index — displacement 64 is element
/// offset 8.
#[test]
fn sib_large_displacement_composition_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, store, initial) =
        lift_symbolic_array_sequence(["movq 64(%rsi,%rcx,8), %rax"].as_slice(), &context);
    let index = &initial[1]; // rcx
    let element = index.bvadd(&BV::from_i64(&context, 8, 64));
    let cell = store
        .select(&element)
        .as_bv()
        .expect("array cells are bit-vectors");
    assert_proved_equal(
        &context,
        &state.registers[0],
        &cell,
        "byte displacement 64 at scale 8 must read element index + 8",
    );
}

/// Shift-form pilots: the independent reference is the architectural count
/// masking rule — the x86-64 shift count is masked to 6 bits (64-bit forms)
/// or 5 bits (32-bit forms) before the shift — written without any lifter
/// machinery. A missing or wrong mask in the lifter breaks these equalities
/// for the wrap-around counts. CF/OF for shifts are unmodeled by the lifter
/// and honestly excluded; the proved flag item is the ZeroFlagResult value.
#[test]
fn shlq_immediate_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    // Wrap-around counts: 65 & 63 = 1 and 3 unmasked — if the lifter dropped
    // the mask the two results would differ.
    for (assembly, effective) in [("shlq $3, %rdi", 3u64), ("shlq $65, %rdi", 1)] {
        let (state, initial) = lift_symbolic_sequence(&[assembly], &context);
        let left = &initial[7]; // rdi
        let expected = left.bvshl(&BV::from_u64(&context, effective, 64));
        assert_proved_equal(
            &context,
            &state.registers[7],
            &expected,
            "shlq destination result",
        );
        let FlagState::ZeroFlagResult { value, width: 64 } = &state.flags else {
            panic!("shlq with nonzero count must produce zero-flag result state");
        };
        assert_proved_equal(&context, value, &expected, "shlq zero-flag result value");
    }
}

#[test]
fn shrq_sarq_immediate_forms_match_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    // 70 & 63 = 6 exercises the mask on both right-shift directions.
    let (logical_state, initial) = lift_symbolic_sequence(&["shrq $70, %rdi"], &context);
    let left = &initial[7];
    let expected_logical = left.bvlshr(&BV::from_u64(&context, 6, 64));
    assert_proved_equal(
        &context,
        &logical_state.registers[7],
        &expected_logical,
        "shrq destination result",
    );
    let (arith_state, initial2) = lift_symbolic_sequence(&["sarq $70, %rdi"], &context);
    let left2 = &initial2[7];
    let expected_arith = left2.bvashr(&BV::from_u64(&context, 6, 64));
    assert_proved_equal(
        &context,
        &arith_state.registers[7],
        &expected_arith,
        "sarq destination result",
    );
    // The arithmetic right shift reference is genuinely independent content:
    // sign bits replicate, so a negative input never becomes small positive.
    let solver = Solver::new(&context);
    let one = BV::from_u64(&context, 1, 1);
    solver.assert(&left2.extract(63, 63)._eq(&one));
    solver.assert(&expected_arith.extract(63, 63)._eq(&one).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "sarq must replicate the sign bit (independent architectural content)"
    );
}

#[test]
fn shll_immediate_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    // 32-bit forms mask to 5 bits: 33 & 31 = 1. The write zero-extends into
    // the 64-bit register, matching the x86-64 write semantics.
    let (state, initial) = lift_symbolic_sequence(&["shll $33, %edi"], &context);
    let left = initial[7].extract(31, 0);
    let expected = left.bvshl(&BV::from_u64(&context, 1, 32)).zero_ext(32);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "shll destination result (zero-extended 32-bit write)",
    );
}

#[test]
fn shift_count_mask_zero_preserves_value_and_flags_shape() {
    let context = Context::new(&Config::new());
    // 64 & 63 = 0: the hardware executes no shift and leaves flags untouched.
    let (state, initial) = lift_symbolic_sequence(&["shlq $64, %rdi"], &context);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &initial[7],
        "shlq with count masked to zero must leave the destination unchanged",
    );
    assert!(
        !matches!(state.flags, FlagState::ZeroFlagResult { .. }),
        "a zero masked count must not overwrite the flag state"
    );
}

#[test]
fn shlq_variable_count_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    // `%cl` count: the lifter reads rcx[7:0] and masks to 6 bits. The
    // independent reference writes the same architectural rule from scratch:
    // count = (rcx & 0xff) & 63, then shift by exactly that amount. rcx is
    // fully symbolic, so the masking equality is quantified over every
    // possible count including the 64..=255 wrap-around region.
    let (state, initial) = lift_symbolic_sequence(&["shlq %cl, %rdi"], &context);
    let left = &initial[7]; // rdi
    let rcx = &initial[1]; // rcx
    let count = rcx
        .extract(7, 0)
        .bvand(&BV::from_u64(&context, 0x3f, 8))
        .zero_ext(56);
    let expected = left.bvshl(&count);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "shlq %cl destination result under the architectural count mask",
    );
}

#[test]
fn negq_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["negq %rdi"], &context);
    let operand = &initial[7];
    let zero = BV::from_u64(&context, 0, 64);
    let expected = zero.bvsub(operand);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "negq destination result",
    );
    // Independent overflow content: neg overflows exactly on the most
    // negative input (two's complement INT_MIN has no positive).
    let FlagState::Arithmetic {
        carry: _,
        overflow,
        value,
        width: 64,
    } = &state.flags
    else {
        panic!("negq did not produce arithmetic flags");
    };
    assert_proved_equal(&context, value, &expected, "negq flag value");
    let int_min = BV::from_u64(&context, 1u64 << 63, 64);
    let expected_overflow = operand._eq(&int_min);
    assert_proved_bool_equal(&context, overflow, &expected_overflow, "negq overflow flag");
}

#[test]
fn notq_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["notq %rdi"], &context);
    // Independent reference: bitwise complement — every result bit is the
    // negation of the input bit. Written as subtraction from all-ones, an
    // arithmetic formulation disjoint from any lifter bitwise machinery.
    let all_ones = BV::from_u64(&context, u64::MAX, 64);
    let expected = all_ones.bvsub(&initial[7]);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "notq destination result (complement via all-ones subtraction)",
    );
}

/// Width-conversion pilots: the independent reference is the architectural
/// extension rule written directly against the source byte slice —
/// zero-extension replicates no bits, sign-extension replicates bit 7 into
/// every higher position.
#[test]
fn movzbq_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["movzbq %dil, %rax"], &context);
    let byte = initial[7].extract(7, 0);
    let expected = byte.zero_ext(56);
    assert_proved_equal(
        &context,
        &state.registers[0],
        &expected,
        "movzbq destination result (zero-extended byte)",
    );
    // Independent content: bits 8..63 of the result are always zero —
    // quantified over every input byte.
    let solver = Solver::new(&context);
    solver.assert(
        &state.registers[0]
            .extract(63, 8)
            ._eq(&BV::from_u64(&context, 0, 56))
            .not(),
    );
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "movzbq upper bits must always be zero (independent architectural content)"
    );
}

#[test]
fn movsbq_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["movsbq %dil, %rax"], &context);
    let byte = initial[7].extract(7, 0);
    let expected = byte.sign_ext(56);
    assert_proved_equal(
        &context,
        &state.registers[0],
        &expected,
        "movsbq destination result (sign-extended byte)",
    );
    // Independent content: result bit 8 always equals source bit 7 — the
    // defining property of sign extension, written without lifter machinery.
    let solver = Solver::new(&context);
    solver.assert(
        &state.registers[0]
            .extract(8, 8)
            ._eq(&initial[7].extract(7, 7))
            .not(),
    );
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "movsbq bit 8 must replicate source bit 7 (independent architectural content)"
    );
}

/// imul result pilot. The lifter deliberately leaves multiplication flags
/// unmodeled (`FlagState::Unknown` — x86 CF/OF for imul depend on the
/// upper half of the full product, which the lifter does not represent), so
/// flags are honestly excluded here. The proved content is the destination
/// wiring: the low-width truncated product written back, with the 32-bit
/// form zero-extended into the 64-bit register.
#[test]
fn imulq_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["imulq %rsi, %rdi"], &context);
    let expected = initial[7].bvmul(&initial[6]);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "imulq destination result (truncated product)",
    );
    assert!(
        matches!(state.flags, FlagState::Unknown),
        "imulq flags are documented as unmodeled — this test must be revisited if they ever become modeled"
    );
}

#[test]
fn imull_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["imull %esi, %edi"], &context);
    let expected = initial[7]
        .extract(31, 0)
        .bvmul(&initial[6].extract(31, 0))
        .zero_ext(32);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &expected,
        "imull destination result (32-bit product zero-extended into 64 bits)",
    );
}

#[test]
fn scalar_pilot_carry_and_borrow_forms_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (producer, compare) in [("cmpq %r8, %r9", true), ("addq %r8, %r9", false)] {
        for (assembly, immediate, subtract) in [
            ("adcq %rsi, %rdi", None, false),
            ("sbbq %rsi, %rdi", None, true),
            ("adcq $-1, %rdi", Some(-1), false),
            ("sbbq $-1, %rdi", Some(-1), true),
        ] {
            let (state, initial) = lift_symbolic_sequence(&[producer, assembly], &context);
            let incoming = if compare {
                initial[9].bvult(&initial[8])
            } else {
                addition_reference(&context, &initial[9], &initial[8], 64).1
            };
            let left = &initial[7];
            let right =
                immediate.map_or_else(|| initial[6].clone(), |n| BV::from_i64(&context, n, 64));
            let one = BV::from_u64(&context, 1, 1);
            let bit = incoming.ite(&one, &BV::from_u64(&context, 0, 1));
            let zero = BV::from_u64(&context, 0, 64);
            let lhs = left.zero_ext(1);
            let rhs = right.zero_ext(1).bvadd(&bit.zero_ext(64));
            let wide = if subtract {
                lhs.bvsub(&rhs)
            } else {
                lhs.bvadd(&rhs)
            };
            let expected = wide.extract(63, 0);
            let left_sign = left.extract(63, 63);
            let same_input_sign = left_sign._eq(&right.extract(63, 63));
            let overflow = Bool::and(
                &context,
                &[
                    &if subtract {
                        same_input_sign.not()
                    } else {
                        same_input_sign
                    },
                    &left_sign._eq(&expected.extract(63, 63)).not(),
                ],
            );
            let (value, carry, actual_overflow) = arithmetic_flags(&state, 64);
            assert_proved_equal(&context, &state.registers[7], &expected, assembly);
            assert_proved_equal(&context, &value, &expected, assembly);
            assert_proved_bool_equal(&context, &carry, &wide.extract(64, 64)._eq(&one), assembly);
            assert_proved_bool_equal(&context, &actual_overflow, &overflow, assembly);

            let without_carry = if subtract {
                left.bvsub(&right)
            } else {
                left.bvadd(&right)
            };
            let solver = Solver::new(&context);
            solver.assert(&incoming);
            solver.assert(&left._eq(&zero));
            solver.assert(&state.registers[7]._eq(&without_carry).not());
            assert_eq!(
                solver.check(),
                SatResult::Sat,
                "{assembly}: ignored carry/borrow"
            );
        }
    }
}

#[test]
fn scalar_pilot_negl_and_notl_zero_extend_and_respect_flags() {
    let context = Context::new(&Config::new());
    let (state, initial) = lift_symbolic_sequence(&["negl %edi"], &context);
    let operand = initial[7].extract(31, 0);
    let zero = BV::from_u64(&context, 0, 32);
    let ones = BV::from_u64(&context, u64::from(u32::MAX), 32);
    let twos_complement = operand.bvxor(&ones).bvadd(&BV::from_u64(&context, 1, 32));
    let (value, carry, overflow) = arithmetic_flags(&state, 32);
    assert_proved_equal(
        &context,
        &state.registers[7],
        &twos_complement.zero_ext(32),
        "negl write",
    );
    assert_proved_equal(&context, &value, &twos_complement, "negl flag result");
    assert_proved_bool_equal(&context, &carry, &operand._eq(&zero).not(), "negl CF");
    assert_proved_bool_equal(
        &context,
        &overflow,
        &operand._eq(&BV::from_u64(&context, 1 << 31, 32)),
        "negl OF",
    );

    let (state, initial) = lift_symbolic_sequence(&["notl %edi", "setb %al"], &context);
    let expected = ones.bvsub(&initial[7].extract(31, 0)).zero_ext(32);
    assert_proved_equal(&context, &state.registers[7], &expected, "notl write");
    // The sequence helper seeds flags with cmpq %rdi, %rcx.
    let carry = initial[1].bvult(&initial[7]);
    let byte = carry.ite(&BV::from_u64(&context, 1, 8), &BV::from_u64(&context, 0, 8));
    assert_proved_equal(
        &context,
        &state.registers[0],
        &initial[0].extract(63, 8).concat(&byte),
        "notl preserves CF",
    );
}

#[test]
fn scalar_pilot_byte_comparisons_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (assembly, is_cmp, immediate) in [
        ("cmpb %sil, %dil", true, false),
        ("testb %sil, %dil", false, false),
        ("cmpb $-1, %dil", true, true),
        ("testb $-1, %dil", false, true),
    ] {
        let (state, initial) = lift_symbolic_sequence(&[assembly], &context);
        // CMP/TEST must leave both operands untouched.
        for register in [6, 7] {
            assert_proved_equal(
                &context,
                &state.registers[register],
                &initial[register],
                assembly,
            );
        }
        let suffixes: &[_] = if is_cmp {
            &[
                "e", "ne", "s", "ns", "l", "ge", "le", "g", "b", "ae", "be", "a",
            ]
        } else {
            &["e", "ne", "s", "ns"]
        };
        for suffix in suffixes {
            let setcc = format!("set{suffix} %al");
            let (state, initial) = lift_symbolic_sequence(&[assembly, &setcc], &context);
            let left = initial[7].extract(7, 0);
            let right = if immediate {
                BV::from_u64(&context, 255, 8)
            } else {
                initial[6].extract(7, 0)
            };
            let expected = if is_cmp {
                cmp_condition_reference(&context, &left, &right, 8, suffix)
            } else {
                test_condition_reference(&context, &left, &right, 8, suffix)
            };
            let byte = expected.ite(&BV::from_u64(&context, 1, 8), &BV::from_u64(&context, 0, 8));
            assert_proved_equal(
                &context,
                &state.registers[0],
                &initial[0].extract(63, 8).concat(&byte),
                &format!("{assembly}; {setcc}"),
            );
        }
    }
}

#[test]
fn scalar_pilot_conditional_moves_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (producer, suffix, assembly, width) in [
        ("cmpq %rsi, %rdi", "b", "cmovbq %r8, %rax", 64),
        ("cmpl %esi, %edi", "l", "cmovll %r8d, %eax", 32),
    ] {
        let (state, initial) = lift_symbolic_sequence(&[producer, assembly], &context);
        let left = initial[7].extract(width - 1, 0);
        let right = initial[6].extract(width - 1, 0);
        let condition = cmp_condition_reference(&context, &left, &right, width, suffix);
        let from = initial[8].extract(width - 1, 0).zero_ext(64 - width);
        let old = initial[0].extract(width - 1, 0).zero_ext(64 - width);
        assert_proved_equal(
            &context,
            &state.registers[0],
            &condition.ite(&from, &old),
            assembly,
        );
    }
}

#[test]
fn scalar_pilot_register_multiply_forms_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (assembly, signed) in [("imulq %rsi", true), ("mulq %rsi", false)] {
        let (state, initial) = lift_symbolic_sequence(&[assembly], &context);
        let lhs = if signed {
            initial[0].sign_ext(64)
        } else {
            initial[0].zero_ext(64)
        };
        let rhs = if signed {
            initial[6].sign_ext(64)
        } else {
            initial[6].zero_ext(64)
        };
        assert_proved_equal(
            &context,
            &state.registers[2].concat(&state.registers[0]),
            &lhs.bvmul(&rhs),
            assembly,
        );
        assert!(matches!(state.flags, FlagState::Unknown), "{assembly}");
    }
    for (assembly, register) in [("imulq $-3, %rdi, %rdi", 7), ("imulq $-3, %rsi, %rdi", 6)] {
        let (state, initial) = lift_symbolic_sequence(&[assembly], &context);
        let operand = &initial[register];
        let triple = operand.bvadd(operand).bvadd(operand);
        assert_proved_equal(&context, &state.registers[7], &triple.bvneg(), assembly);
        assert!(matches!(state.flags, FlagState::Unknown), "{assembly}");
    }
}

#[test]
fn scalar_pilot_width_conversions_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (assembly, signed) in [("movzbl %dil, %eax", false), ("movsbl %dil, %eax", true)] {
        let (state, initial) = lift_symbolic_sequence(&[assembly], &context);
        let byte = initial[7].extract(7, 0);
        let expected = if signed {
            byte.sign_ext(24)
        } else {
            byte.zero_ext(24)
        }
        .zero_ext(32);
        assert_proved_equal(&context, &state.registers[0], &expected, assembly);
        let solver = Solver::new(&context);
        let incorrect = if signed {
            byte.sign_ext(56)
        } else {
            initial[0].extract(63, 32).concat(&expected.extract(31, 0))
        };
        solver.assert(&state.registers[0]._eq(&incorrect).not());
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "{assembly}: incorrect upper bits"
        );
    }
    for (assembly, width) in [("cltd", 32), ("cqto", 64)] {
        let (state, initial) = lift_symbolic_sequence(&[assembly], &context);
        let accumulator = initial[0].extract(width - 1, 0);
        let high = accumulator.sign_ext(width).extract(2 * width - 1, width);
        assert_proved_equal(
            &context,
            &state.registers[2],
            &high.zero_ext(64 - width),
            assembly,
        );
        assert_proved_equal(
            &context,
            &state.registers[0],
            &initial[0],
            "sign conversion preserves RAX",
        );
    }
}

#[test]
fn scalar_pilot_single_shifts_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (mnemonic, destination, width) in [
        ("shll", "%edi", 32),
        ("shrl", "%edi", 32),
        ("sarl", "%edi", 32),
        ("shlq", "%rdi", 64),
        ("shrq", "%rdi", 64),
        ("sarq", "%rdi", 64),
    ] {
        for (operands, known_count) in [
            (destination.to_string(), Some(1)),
            (format!("${}, {destination}", width + 3), Some(3)),
            (format!("${width}, {destination}"), Some(0)),
            (format!("%cl, {destination}"), None),
        ] {
            let assembly = format!("{mnemonic} {operands}");
            let (state, initial) = lift_symbolic_sequence(&[&assembly], &context);
            let masked_bits = if width == 64 { 6 } else { 5 };
            let count = known_count.map_or_else(
                || {
                    initial[1]
                        .extract(masked_bits - 1, 0)
                        .zero_ext(width - masked_bits)
                },
                |n| BV::from_u64(&context, n, width),
            );
            let operand = initial[7].extract(width - 1, 0);
            let shift = |count| {
                if mnemonic.starts_with("shl") {
                    operand.bvshl(count)
                } else if mnemonic.starts_with("sar") {
                    operand.bvashr(count)
                } else {
                    operand.bvlshr(count)
                }
            };
            let shifted = shift(&count);
            assert_proved_equal(
                &context,
                &state.registers[7],
                &shifted.zero_ext(64 - width),
                &assembly,
            );
            match known_count {
                None => assert!(
                    matches!(state.flags, FlagState::Unknown),
                    "{assembly}: mixed zero/nonzero counts"
                ),
                Some(0) => {
                    let carry = condition_for_flags(&state.flags, "b", &context)
                        .expect("masked-zero shift preserves CF");
                    assert_proved_bool_equal(
                        &context,
                        &carry,
                        &initial[1].bvult(&initial[7]),
                        &assembly,
                    );
                }
                Some(_) => {
                    let zero = condition_for_flags(&state.flags, "e", &context)
                        .expect("nonzero shift models ZF");
                    assert_proved_bool_equal(
                        &context,
                        &zero,
                        &shifted._eq(&BV::from_u64(&context, 0, width)),
                        &assembly,
                    );
                }
            }
            if known_count.is_none() {
                let wrong_count = initial[1].extract(7, 0).zero_ext(width - 8);
                let unmasked = shift(&wrong_count);
                let solver = Solver::new(&context);
                solver.assert(&initial[1].extract(7, 0)._eq(&BV::from_u64(
                    &context,
                    u64::from(width) + 1,
                    8,
                )));
                solver.assert(&state.registers[7]._eq(&unmasked.zero_ext(64 - width)).not());
                assert_eq!(solver.check(), SatResult::Sat, "{assembly}: unmasked count");
            }
        }
    }
}

#[test]
fn scalar_pilot_double_shifts_match_independent_reference() {
    let context = Context::new(&Config::new());
    for (mnemonic, left) in [
        ("shldq", true),
        ("shld", true),
        ("shrdq", false),
        ("shrd", false),
    ] {
        for (count, known_count) in [("$64", Some(0)), ("$65", Some(1)), ("%cl", None)] {
            let assembly = format!("{mnemonic} {count}, %rsi, %rdi");
            let (state, initial) = lift_symbolic_sequence(&[&assembly], &context);
            let count = known_count.map_or_else(
                || initial[1].extract(5, 0).zero_ext(58),
                |n| BV::from_u64(&context, n, 64),
            );
            let complement = BV::from_u64(&context, 64, 64).bvsub(&count);
            let (shifted, fill) = if left {
                (initial[7].bvshl(&count), initial[6].bvlshr(&complement))
            } else {
                (initial[7].bvlshr(&count), initial[6].bvshl(&complement))
            };
            let expected = shifted.bvor(&fill);
            assert_proved_equal(&context, &state.registers[7], &expected, &assembly);
            assert_proved_equal(
                &context,
                &state.registers[6],
                &initial[6],
                "double shift preserves source",
            );
        }
    }
}

#[test]
fn scalar_pilot_rejects_unmodeled_forms_and_flag_consumers() {
    let context = Context::new(&Config::new());
    let suite = Suite::new(&context, ReturnClass::I64);
    for (assembly, why) in [
        (&["sbbq %esi, %rdi"][..], "unsupported_instruction"),
        (&["shrl %dl, %edi"][..], "unsupported_instruction"),
        (&["shrdl %cl, %esi, %edi"][..], "unsupported_instruction"),
        (&["imull $-3, %esi, %edi"][..], "unsupported_instruction"),
        (&["imull $-3, %edi, %edi"][..], "unsupported_instruction"),
        (&["movsbl %dil, %rax"][..], "unsupported_instruction"),
        (&["cltd %eax"][..], "unsupported_instruction"),
        (&["cmpb %sil, %dil", "setp %al"][..], "unsupported_flags"),
        (&["shrl $1, %edi", "setb %al"][..], "unsupported_flags"),
        (&["sarl %cl, %edi", "sete %al"][..], "unsupported_flags"),
        (&["incl %edi", "adcq %rsi, %rdi"][..], "unsupported_flags"),
        (
            &["imulq %rsi, %rdi", "sbbq %rsi, %rdi"][..],
            "unsupported_flags",
        ),
    ] {
        let instructions = instructions(assembly);
        let mut probe = Probe::symbolic(instructions.len() - 1, &context);
        let result = lift_inner(
            &instructions,
            instructions.len() as u64,
            &suite.model,
            &BTreeMap::new(),
            &context,
            Some(&mut probe),
        );
        assert!(
            matches!(result, Err(FunctionOutcome::OutsideProfile(reason)) if reason == why),
            "{assembly:?}: expected OutsideProfile({why}), got {:?}",
            result.err()
        );
    }
}

/// Formal pilot for one instruction against a separately written reference
/// transition. Unlike the CPU differential tests above, this quantifies over
/// every 64-bit input bit-vector in Z3 instead of sampling a CPU run.
///
/// Reference scope for `addq %rsi, %rdi`: the 64-bit destination result, CF
/// and OF. AF, PF, memory effects, control flow, instruction bytes and all
/// other registers/flags are outside this pilot and are not treated as proved.
#[test]
fn addq_register_form_matches_independent_reference_semantics() {
    let context = Context::new(&Config::new());
    let suite = Suite::new(&context, ReturnClass::I64);
    let instructions = instructions(&["addq %rsi, %rdi"]);
    let end = instructions.len() - 1;
    let mut probe = Probe::symbolic(end, &context);
    let mut lifted = lift_inner(
        &instructions,
        instructions.len() as u64,
        &suite.model,
        &BTreeMap::new(),
        &context,
        Some(&mut probe),
    )
    .expect("the narrow addq pilot stays inside the lifter profile");
    assert_eq!(lifted.paths.len(), 1);
    let path = lifted.paths.pop().unwrap();
    assert!(path.path_conditions.is_empty());
    let state = probe.final_state.expect("addq reaches retq");
    let initial = probe.symbolic_registers.expect("symbolic pilot seeds");
    let left = &initial[7]; // rdi
    let right = &initial[6]; // rsi
    let expected = left.bvadd(right);

    let solver = Solver::new(&context);
    solver.assert(&state.registers[7]._eq(&expected).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "destination result differs from the independent addq reference"
    );

    let FlagState::Arithmetic {
        value,
        carry,
        overflow,
        width: 64,
    } = &state.flags
    else {
        panic!("addq did not produce arithmetic flags");
    };

    let solver = Solver::new(&context);
    solver.assert(&value._eq(&expected).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "flag value differs from the independent addq reference"
    );

    // Independent reference: unsigned addition carried exactly when the
    // wrapped result is below the original destination operand.
    let expected_carry = expected.bvult(left);
    let solver = Solver::new(&context);
    solver.assert(&carry._eq(&expected_carry).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "CF differs from the independent addq reference"
    );

    let one = BV::from_u64(&context, 1, 1);
    let left_sign = left.extract(63, 63)._eq(&one);
    let right_sign = right.extract(63, 63)._eq(&one);
    let result_sign = expected.extract(63, 63)._eq(&one);
    let same_sign = left_sign._eq(&right_sign);
    let result_sign_changed = result_sign._eq(&left_sign).not();
    let expected_overflow = Bool::and(&context, &[&same_sign, &result_sign_changed]);
    let solver = Solver::new(&context);
    solver.assert(&overflow._eq(&expected_overflow).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "OF differs from the independent addq reference"
    );
}
