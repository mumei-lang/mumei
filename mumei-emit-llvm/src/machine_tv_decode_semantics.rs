use super::{
    addition_reference, arithmetic_flags, array_fixture_model, cmp_condition_reference,
    decode_replay_sections, disassemble, lift_inner, subtraction_reference, Array, Ast, Bool,
    Context, FlagState, Instruction, MachineState, Probe, ReturnClass, Suite, BV,
};
use std::collections::BTreeMap;
use z3::{Config, SatResult, Solver};

#[derive(Clone, Copy)]
enum Family {
    Alu,
    Flags,
    Width,
    Shift,
    Sib,
    Return,
}

fn opcode(instruction: &Instruction) -> (&str, u32, Family) {
    use Family::{Alu, Flags, Return, Shift, Sib, Width};
    let mnemonic = instruction.mnemonic.as_str();
    match mnemonic {
        "cltd" => (mnemonic, 32, Width),
        "cqto" => (mnemonic, 64, Width),
        "retq" => (mnemonic, 64, Return),
        "je" => (mnemonic, 64, Flags),
        _ if mnemonic.starts_with("set") => (mnemonic, 8, Flags),
        _ => {
            let (op, width) = match mnemonic.split_at(mnemonic.len() - 1) {
                (op, "b") => (op, 8),
                (op, "l") => (op, 32),
                (op, "q") => (op, 64),
                _ => panic!("unmodeled replay instruction: {instruction:?}"),
            };
            let family = match op {
                "add" | "sub" | "adc" | "sbb" | "and" | "or" | "xor" | "inc" | "dec" | "neg"
                | "not" | "imul" | "mul" => Alu,
                "cmp" | "test" | "cmovl" | "cmovb" => Flags,
                "movzb" | "movsb" => Width,
                "shl" | "shr" | "sar" | "shld" | "shrd" => Shift,
                "mov" => Sib,
                _ => panic!("unmodeled replay instruction: {instruction:?}"),
            };
            (op, width, family)
        }
    }
}

fn register(name: &str) -> (usize, u32) {
    match name {
        "%rax" => (0, 64),
        "%eax" => (0, 32),
        "%al" => (0, 8),
        "%rcx" => (1, 64),
        "%cl" => (1, 8),
        "%rsi" => (6, 64),
        "%esi" => (6, 32),
        "%sil" => (6, 8),
        "%rdi" => (7, 64),
        "%edi" => (7, 32),
        "%dil" => (7, 8),
        "%r8" => (8, 64),
        "%r8d" => (8, 32),
        "%r9" => (9, 64),
        "%r12" => (12, 64),
        _ => panic!("unmodeled replay register: {name}"),
    }
}

struct Reference<'inputs, 'ctx> {
    context: &'ctx Context,
    entry: &'inputs [BV<'ctx>],
}

impl<'ctx> Reference<'_, 'ctx> {
    fn word(&self, value: u64, width: u32) -> BV<'ctx> {
        BV::from_u64(self.context, value, width)
    }

    fn read(&self, operand: &str, width: u32) -> BV<'ctx> {
        if let Some(immediate) = operand.strip_prefix('$') {
            return BV::from_i64(self.context, immediate.parse().unwrap(), width);
        }
        let (index, actual_width) = register(operand);
        assert_eq!(actual_width, width, "{operand}");
        self.entry[index].extract(width - 1, 0)
    }

    fn compare(&self, instruction: &Instruction, condition: &str) -> Bool<'ctx> {
        let ("cmp", width, _) = opcode(instruction) else {
            panic!("expected a decoded CMP producer: {instruction:?}");
        };
        let (source, destination) = instruction.operands.split_once(", ").unwrap();
        cmp_condition_reference(
            self.context,
            &self.read(destination, width),
            &self.read(source, width),
            width,
            condition,
        )
    }

    fn sib(
        &self,
        address: &str,
        memory: &Array<'ctx>,
        elements: Option<&Array<'ctx>>,
    ) -> (BV<'ctx>, BV<'ctx>) {
        let (displacement, fields) = address.split_once('(').unwrap();
        let displacement = if displacement.is_empty() {
            0
        } else {
            displacement.parse::<u64>().unwrap()
        };
        let fields = fields
            .strip_suffix(')')
            .unwrap()
            .split(',')
            .collect::<Vec<_>>();
        let (base, index, scale) = match fields.as_slice() {
            [base, index] => (*base, *index, 1u64),
            [base, index, scale] => (*base, *index, scale.parse().unwrap()),
            _ => panic!("expected an indexed load: {address}"),
        };
        assert!(matches!(scale, 1 | 2 | 4 | 8));
        let index = self.read(index, 64);
        let (store, origin, offset) = match elements {
            Some(elements) if base == "%rsi" && scale == 8 => {
                (elements, self.word(displacement / 8, 64), index)
            }
            _ => (
                memory,
                self.read(base, 64).bvadd(&self.word(displacement, 64)),
                index.bvshl(&self.word(u64::from(scale.trailing_zeros()), 64)),
            ),
        };
        let read = |address| store.select(address).as_bv().unwrap();
        (read(&origin.bvadd(&offset)), read(&origin))
    }

    fn shift(
        &self,
        op: &str,
        value: &BV<'ctx>,
        fill: Option<BV<'ctx>>,
        count: &BV<'ctx>,
    ) -> BV<'ctx> {
        match op {
            "shl" => value.bvshl(count),
            "shr" => value.bvlshr(count),
            "sar" => value.bvashr(count),
            "shld" | "shrd" => {
                let fill = fill.unwrap();
                let complement = self.word(64, 64).bvsub(count);
                if op == "shld" {
                    value.bvshl(count).bvor(&fill.bvlshr(&complement))
                } else {
                    value.bvlshr(count).bvor(&fill.bvshl(&complement))
                }
            }
            _ => unreachable!(),
        }
    }
}

fn assert_checks(context: &Context, equalities: &[Bool], wrong: &Bool, label: &str) {
    let solver = Solver::new(context);
    solver.assert(&Bool::and(context, &equalities.iter().collect::<Vec<_>>()).not());
    assert_eq!(solver.check(), SatResult::Unsat, "{label}: reference");
    solver.reset();
    solver.assert(&wrong.not());
    assert_eq!(solver.check(), SatResult::Sat, "{label}: wrong reference");
}

fn check_state<'ctx>(
    reference: &Reference<'_, 'ctx>,
    instruction: &Instruction,
    prefix: Option<&Instruction>,
    state: &MachineState<'ctx>,
    memory: &Array<'ctx>,
    elements: Option<&Array<'ctx>>,
) -> (Vec<Bool<'ctx>>, Bool<'ctx>) {
    let (op, width, family) = opcode(instruction);
    let (r, context) = (reference, reference.context);
    let mut expected = r.entry.to_vec();
    let mut flags = Vec::new();
    let wrong = if matches!(family, Family::Sib) {
        let (address, destination) = instruction.operands.rsplit_once(", ").unwrap();
        let (index, 64) = register(destination) else {
            panic!("expected a qword destination: {instruction:?}");
        };
        let (value, wrong) = r.sib(address, memory, elements);
        expected[index] = value;
        assert!(state.used_input_memory);
        flags.push(state.input_memory._eq(memory));
        state.registers[index]._eq(&wrong)
    } else {
        let operands = instruction.operands.split(", ").collect::<Vec<_>>();
        let zero = r.word(0, width);
        let one = r.word(1, width);
        match (op, operands.as_slice()) {
            ("cltd" | "cqto", [""]) => {
                expected[2] = r.entry[0]
                    .extract(width - 1, width - 1)
                    .sign_ext(width - 1)
                    .zero_ext(64 - width);
                state.registers[2]._eq(&r.word(0, 64))
            }
            ("imul" | "mul", [source]) if width == 64 => {
                let extend = |value: &BV<'ctx>| {
                    if op == "imul" {
                        value.sign_ext(64)
                    } else {
                        value.zero_ext(64)
                    }
                };
                let product = extend(&r.entry[0]).bvmul(&extend(&r.read(source, 64)));
                expected[0] = product.extract(63, 0);
                expected[2] = product.extract(127, 64);
                state.registers[0]._eq(&r.entry[0])
            }
            ("cmp", [source, destination]) => {
                let FlagState::Compare {
                    left,
                    right,
                    width: actual_width,
                } = &state.flags
                else {
                    panic!("expected CMP operand capture: {instruction:?}");
                };
                assert_eq!(*actual_width, width);
                let (lhs, rhs) = (r.read(destination, width), r.read(source, width));
                flags.extend([left._eq(&lhs), right._eq(&rhs)]);
                left._eq(&rhs)
            }
            ("test", [source, destination]) => {
                let (lhs, rhs) = (r.read(destination, width), r.read(source, width));
                let FlagState::Result {
                    value,
                    width: actual_width,
                } = &state.flags
                else {
                    panic!("expected TEST flags: {instruction:?}");
                };
                assert_eq!(*actual_width, width);
                flags.push(value._eq(&lhs.bvand(&rhs)));
                value._eq(&lhs.bvor(&rhs))
            }
            _ => {
                let (destination, sources) = operands.split_last().unwrap();
                let (index, actual_width) = register(destination);
                assert_eq!(actual_width, width, "{instruction:?}");
                let previous = r.read(destination, width);
                let (value, mutated) = match (op, sources) {
                    ("add" | "sub" | "neg" | "adc" | "sbb", _) => {
                        let (lhs, rhs) = if op == "neg" {
                            assert!(sources.is_empty());
                            (zero.clone(), previous.clone())
                        } else {
                            let [source] = sources else {
                                panic!("{instruction:?}")
                            };
                            (previous.clone(), r.read(source, width))
                        };
                        let subtract = matches!(op, "sub" | "sbb" | "neg");
                        let spec = if subtract {
                            subtraction_reference
                        } else {
                            addition_reference
                        };
                        let (value, carry, overflow) = if matches!(op, "adc" | "sbb") {
                            let incoming = r.compare(prefix.unwrap(), "b");
                            let wide_lhs = lhs.zero_ext(1);
                            let wide_rhs = rhs
                                .zero_ext(1)
                                .bvadd(&incoming.ite(&r.word(1, width + 1), &r.word(0, width + 1)));
                            let wide = if subtract {
                                wide_lhs.bvsub(&wide_rhs)
                            } else {
                                wide_lhs.bvadd(&wide_rhs)
                            };
                            let value = wide.extract(width - 1, 0);
                            let sign = |term: &BV<'ctx>| term.extract(width - 1, width - 1);
                            let equal_signs = sign(&lhs)._eq(&sign(&rhs));
                            let overflow = Bool::and(
                                context,
                                &[
                                    &if subtract {
                                        equal_signs.not()
                                    } else {
                                        equal_signs
                                    },
                                    &sign(&lhs)._eq(&sign(&value)).not(),
                                ],
                            );
                            (
                                value,
                                wide.extract(width, width)._eq(&r.word(1, 1)),
                                overflow,
                            )
                        } else {
                            spec(context, &lhs, &rhs, width)
                        };
                        let (actual_value, actual_carry, actual_overflow) =
                            arithmetic_flags(state, width);
                        flags.extend([
                            actual_value._eq(&value),
                            actual_carry._eq(&carry),
                            actual_overflow._eq(&overflow),
                        ]);
                        (
                            value,
                            if matches!(op, "adc" | "sbb") {
                                spec(context, &lhs, &rhs, width).0
                            } else {
                                previous
                            },
                        )
                    }
                    ("and" | "or" | "xor", [source]) => {
                        let rhs = r.read(source, width);
                        let expected = match op {
                            "and" => previous.bvand(&rhs),
                            "or" => previous.bvor(&rhs),
                            _ => previous.bvxor(&rhs),
                        };
                        let FlagState::Result {
                            value,
                            width: actual_width,
                        } = &state.flags
                        else {
                            panic!("{instruction:?}")
                        };
                        assert_eq!(*actual_width, width);
                        flags.push(value._eq(&expected));
                        (expected, previous)
                    }
                    ("inc" | "dec", []) => {
                        let (value, _, overflow) = if op == "inc" {
                            addition_reference(context, &previous, &one, width)
                        } else {
                            subtraction_reference(context, &previous, &one, width)
                        };
                        let FlagState::IncDecResult {
                            value: actual,
                            overflow: actual_overflow,
                            width: actual_width,
                        } = &state.flags
                        else {
                            panic!("{instruction:?}")
                        };
                        assert_eq!(*actual_width, width);
                        flags.extend([actual._eq(&value), actual_overflow._eq(&overflow)]);
                        (value, previous)
                    }
                    ("not", []) => (previous.bvnot(), previous),
                    ("imul", [source]) => (previous.bvmul(&r.read(source, width)), previous),
                    ("imul", [immediate, source]) => (
                        r.read(source, width).bvmul(&r.read(immediate, width)),
                        previous,
                    ),
                    ("movzb" | "movsb", [source]) => {
                        let source = r.read(source, 8);
                        if op == "movsb" {
                            (source.sign_ext(width - 8), source.zero_ext(width - 8))
                        } else {
                            (source.zero_ext(width - 8), source.sign_ext(width - 8))
                        }
                    }
                    ("cmovl" | "cmovb", [source]) => {
                        let predicate = r.compare(prefix.unwrap(), &op[4..]);
                        let source = r.read(source, width);
                        (
                            predicate.ite(&source, &previous),
                            predicate.ite(&previous, &source),
                        )
                    }
                    (set, []) if set.starts_with("set") => {
                        let predicate = r.compare(prefix.unwrap(), &set[3..]);
                        (predicate.ite(&one, &zero), predicate.ite(&zero, &one))
                    }
                    ("shl" | "shr" | "sar" | "shld" | "shrd", _) => {
                        let (count, fill) = match sources {
                            [] => ("$1", None),
                            [count] => (*count, None),
                            [count, source] => (*count, Some(r.read(source, width))),
                            _ => panic!("{instruction:?}"),
                        };
                        let bits = if width == 64 { 6 } else { 5 };
                        let raw = r.read(count, 8);
                        let masked = raw.extract(bits - 1, 0).zero_ext(width - bits);
                        let value = r.shift(op, &previous, fill.clone(), &masked);
                        if count == "%cl" {
                            assert!(matches!(state.flags, FlagState::Unknown));
                        } else if masked.simplify().as_u64() == Some(0) {
                            let FlagState::Compare {
                                left,
                                right,
                                width: 64,
                            } = &state.flags
                            else {
                                panic!("{instruction:?}")
                            };
                            let (source, destination) =
                                prefix.unwrap().operands.split_once(", ").unwrap();
                            flags.extend([
                                left._eq(&r.read(destination, 64)),
                                right._eq(&r.read(source, 64)),
                            ]);
                        } else {
                            let FlagState::ZeroFlagResult {
                                value: actual,
                                width: actual_width,
                            } = &state.flags
                            else {
                                panic!("{instruction:?}")
                            };
                            assert_eq!(*actual_width, width);
                            flags.push(actual._eq(&value));
                        }
                        // Change the effective count by one to exercise the oracle even
                        // for an encoding whose architectural count is zero.
                        let wrong = r.shift(op, &previous, fill, &masked.bvxor(&one));
                        (value, wrong)
                    }
                    _ => panic!("unmodeled replay operands: {instruction:?}"),
                };
                let widen = |n: BV<'ctx>| {
                    if width == 8 {
                        r.entry[index].extract(63, 8).concat(&n)
                    } else {
                        n.zero_ext(64 - width)
                    }
                };
                expected[index] = widen(value);
                state.registers[index]._eq(&widen(mutated))
            }
        }
    };
    flags.extend(
        state
            .registers
            .iter()
            .zip(expected)
            .map(|(actual, expected)| actual._eq(&expected)),
    );
    (flags, wrong)
}

#[test]
fn real_byte_decode_replay_proves_independent_semantics() {
    let context = Context::new(&Config::new());
    let suite = Suite::new(&context, ReturnClass::I64);
    let array_model = array_fixture_model(&context);
    let mut counts = [0; 6];
    for (section, bytes) in decode_replay_sections().into_iter().enumerate() {
        let decoded = disassemble(&bytes, 0x1000).expect("decode LLVM 17 replay bytes");
        let ret = decoded.last().expect("nonempty replay section");
        assert_eq!(ret.mnemonic, "retq");
        for (index, instruction) in decoded.iter().enumerate() {
            let (op, _, family) = opcode(instruction);
            counts[family as usize] += 1;
            let label = format!(
                "section {section} at {:#x}: {} {}",
                instruction.offset, instruction.mnemonic, instruction.operands
            );
            let find_prefix = |mnemonic, operands| {
                decoded
                    .iter()
                    .find(|candidate| {
                        candidate.mnemonic == mnemonic && candidate.operands == operands
                    })
                    .expect("decoded flag producer")
            };
            let prefix = match (op, family) {
                ("adc" | "sbb", _) => Some(find_prefix("cmpq", "%r8, %r9")),
                ("cmovl", _) => Some(find_prefix("cmpl", "%esi, %edi")),
                ("cmovb" | "je", _) | (_, Family::Shift) => Some(find_prefix("cmpq", "%rsi, %rdi")),
                (set, _) if set.starts_with("set") => Some(find_prefix("cmpq", "%rsi, %rdi")),
                _ => None,
            };
            let mut window = prefix.into_iter().cloned().collect::<Vec<_>>();
            window.push(instruction.clone());
            if op == "je" {
                // Both paths reach the same decoded successor (rel8 = 0).
                // Keep that successor's byte offset to resolve the branch.
                assert_eq!(instruction.operands, "0");
                window.push(decoded[index + 1].clone());
            }
            if !matches!(family, Family::Return) {
                window.push(ret.clone());
            }
            // The module-assembly SIB rows include the array-parameter ABI;
            // the generated functions take an ordinary pointer in RDI.
            let array = section == 0 && matches!(family, Family::Sib);
            let model = if array { &array_model } else { &suite.model };
            let mut probe = Probe::symbolic(
                if op == "je" {
                    usize::MAX
                } else {
                    window.len() - 1
                },
                &context,
            );
            let lifted = lift_inner(
                &window,
                bytes.len() as u64,
                model,
                &BTreeMap::new(),
                &context,
                Some(&mut probe),
            )
            .unwrap_or_else(|error| panic!("{label}: {error:?}"));
            let mut entry = probe.symbolic_registers.unwrap();
            let elements = if array {
                let (length, elements) = array_model.array_params[0].as_ref().unwrap();
                entry[7] = length.clone();
                Some(elements)
            } else {
                None
            };
            let reference = Reference {
                context: &context,
                entry: &entry,
            };
            let (equalities, wrong) = if op == "je" {
                let take = reference.compare(prefix.unwrap(), "e");
                let [fallthrough, taken] = lifted.paths.as_slice() else {
                    panic!("{label}: expected two paths")
                };
                let ([fallthrough], [taken]) = (
                    fallthrough.path_conditions.as_slice(),
                    taken.path_conditions.as_slice(),
                ) else {
                    panic!("{label}: expected one guard per path")
                };
                (
                    vec![fallthrough._eq(&take.not()), taken._eq(&take)],
                    taken._eq(&take.not()),
                )
            } else {
                let [path] = lifted.paths.as_slice() else {
                    panic!("{label}: expected one path")
                };
                assert!(path.path_conditions.is_empty(), "{label}");
                if matches!(family, Family::Return) {
                    let [returned] = path.return_values.as_slice() else {
                        panic!("{label}: expected one result")
                    };
                    (vec![returned._eq(&entry[0])], returned._eq(&entry[2]))
                } else {
                    check_state(
                        &reference,
                        instruction,
                        prefix,
                        &probe.final_state.unwrap(),
                        &probe.initial_input_memory.unwrap(),
                        elements,
                    )
                }
            };
            assert_checks(&context, &equalities, &wrong, &label);
        }
    }
    assert_eq!(
        counts,
        [30, 25, 6, 30, 13, 3],
        "ALU, flags, width, shifts, SIB, RET"
    );
}
