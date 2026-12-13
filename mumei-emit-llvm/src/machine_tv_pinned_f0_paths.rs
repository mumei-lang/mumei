use super::{
    compare, expected_trace, initial_bytes, pinned, qword, replay_stores, transfer_bytes, CASES,
    CONFIG_SHA, OBJECT_SHA, OBJECT_SIZE, RET_END, TAIL,
};
use crate::machine_tv::disassemble;
use crate::translation_validation::{encode_ir_function_for_comparison, IrFunctionEncoding};
use mumei_core::semantic_contract::{encode_pure_i64_module, RefinedAdmission};
use std::collections::BTreeSet;
use z3::{
    ast::{Ast, Bool, BV},
    Config, Context, SatResult, Solver,
};

const IR_SHA: &str = "3ece18b0813b921155e1a1da55a6fb5ea12de6304ee55590c09a3669e9408824";
const RESULT_REGS: [usize; 4] = [7, 6, 2, 1];

#[path = "machine_tv_pinned_f0_adapter_contract.rs"]
mod adapter_contract;

#[derive(Clone)]
struct State<'ctx> {
    pc: usize,
    visited: BTreeSet<usize>,
    guard: Bool<'ctx>,
    regs: [Option<BV<'ctx>>; 11],
    zero: Option<Bool<'ctx>>,
    less: Option<Bool<'ctx>>,
}

#[derive(Clone)]
struct Exit<'ctx> {
    guard: Bool<'ctx>,
    pointer: BV<'ctx>,
    leaves: [BV<'ctx>; 4],
    stores: Vec<(usize, u8, BV<'ctx>)>,
}

fn feasible<'ctx>(solver: &Solver<'ctx>, condition: &Bool<'ctx>) -> Result<bool, &'static str> {
    solver.push();
    solver.assert(condition);
    let result = solver.check();
    solver.pop(1);
    match result {
        SatResult::Sat => Ok(true),
        SatResult::Unsat => Ok(false),
        SatResult::Unknown => Err("unknown path or equivalence query"),
    }
}

fn enumerate<'ctx>(
    code: &[u8],
    inputs: &[BV<'ctx>; 6],
    base: &BV<'ctx>,
    solver: &Solver<'ctx>,
) -> Result<Vec<Exit<'ctx>>, &'static str> {
    let ctx = base.get_ctx();
    let boundaries: BTreeSet<_> = disassemble(code, 0)
        .map_err(|_| "invalid instruction boundaries")?
        .into_iter()
        .map(|instruction| instruction.offset as usize)
        .collect();
    let word = |value| BV::from_i64(ctx, value, 64);
    let mut entry = State {
        pc: 0,
        visited: BTreeSet::new(),
        guard: Bool::from_bool(ctx, true),
        regs: std::array::from_fn(|_| None),
        zero: None,
        less: None,
    };
    entry.regs[7] = Some(base.clone());
    for (register, input) in [6, 2, 1, 8, 9].into_iter().zip(inputs) {
        entry.regs[register] = Some(input.clone());
    }
    let mut pending = vec![entry];
    let mut exits = Vec::new();
    while let Some(mut state) = pending.pop() {
        loop {
            let pc = state.pc;
            if !boundaries.contains(&pc) || !state.visited.insert(pc) {
                return Err("cycle or invalid branch target");
            }
            let read = |register: usize| state.regs[register].clone().ok_or("unseeded register");
            if pc == TAIL {
                exits.push(store_exit(code, state)?);
                break;
            }
            let size = match &code[pc..] {
                [0x48, 0x89, 0xf8, ..] => {
                    state.regs[0] = Some(read(7)?);
                    3
                }
                [0x48, 0x8b, 0x7c, 0x24, 0x08, ..] => {
                    state.regs[7] = Some(inputs[5].clone());
                    5
                }
                [0x48, 0x85, 0xff, ..] | [0x4d, 0x85, 0xc0 | 0xc9 | 0xd2, ..] => {
                    let register = match code[pc + 2] {
                        0xff => 7,
                        0xc0 => 8,
                        0xc9 => 9,
                        _ => 10,
                    };
                    let value = read(register)?;
                    state.zero = Some(value._eq(&word(0)));
                    state.less = Some(value.bvslt(&word(0)));
                    3
                }
                [0x45, 0x84, 0xc0, ..] => {
                    let low = read(8)?.extract(7, 0);
                    let zero = BV::from_u64(ctx, 0, 8);
                    state.zero = Some(low._eq(&zero));
                    state.less = Some(low.bvslt(&zero));
                    3
                }
                [0x45, 0x31, 0xc0 | 0xd2, ..] | [0x31, 0xff, ..] => {
                    let (register, size) = match code[pc] {
                        0x31 => (7, 2),
                        _ if code[pc + 2] == 0xc0 => (8, 3),
                        _ => (10, 3),
                    };
                    state.regs[register] = Some(word(0));
                    state.zero = Some(Bool::from_bool(ctx, true));
                    state.less = Some(Bool::from_bool(ctx, false));
                    size
                }
                [0x41, op @ (0xb8 | 0xba), bytes @ ..] if bytes.len() >= 4 => {
                    let immediate = u32::from_le_bytes(bytes[..4].try_into().unwrap());
                    state.regs[usize::from(*op - 0xb0)] = Some(word(i64::from(immediate)));
                    6
                }
                [0xbf, imm @ ..] if imm.len() >= 4 => {
                    state.regs[7] = Some(word(i64::from(u32::from_le_bytes(
                        imm[..4].try_into().unwrap(),
                    ))));
                    5
                }
                [0x41, 0xb0, imm, ..] => {
                    state.regs[8] = Some(read(8)?.extract(63, 8).concat(&BV::from_u64(
                        ctx,
                        u64::from(*imm),
                        8,
                    )));
                    3
                }
                [0x41, 0x0f, 0x95, 0xc0, ..] => {
                    let value = state
                        .zero
                        .as_ref()
                        .ok_or("unknown ZF")?
                        .ite(&BV::from_u64(ctx, 0, 8), &BV::from_u64(ctx, 1, 8));
                    state.regs[8] = Some(read(8)?.extract(63, 8).concat(&value));
                    4
                }
                [0x4c, 0x8d, 0x47, disp, ..] => {
                    state.regs[8] = Some(read(7)?.bvadd(&word(i64::from(*disp as i8))));
                    4
                }
                [0x4c, 0x39, 0xc6, ..] => {
                    state.zero = Some(read(6)?._eq(&read(8)?));
                    state.less = Some(read(6)?.bvslt(&read(8)?));
                    3
                }
                [0x48, 0x29, 0xfe, ..] => {
                    state.regs[6] = Some(read(6)?.bvsub(&read(7)?));
                    state.zero = None;
                    state.less = None;
                    3
                }
                [0x48, 0x01, 0xfa, ..] => {
                    state.regs[2] = Some(read(2)?.bvadd(&read(7)?));
                    state.zero = None;
                    state.less = None;
                    3
                }
                [0x48, 0x83, dest @ (0xc6 | 0xc1), imm, ..] => {
                    let reg = usize::from(*dest & 7);
                    state.regs[reg] = Some(read(reg)?.bvadd(&word(i64::from(*imm as i8))));
                    state.zero = None;
                    state.less = None;
                    4
                }
                [op @ (0x74 | 0x75 | 0x7c | 0x7e | 0xeb), rel, ..] => {
                    let next = pc + 2;
                    let target = next
                        .checked_add_signed(isize::from(*rel as i8))
                        .ok_or("branch underflow")?;
                    if *op == 0xeb {
                        state.pc = target;
                        continue;
                    }
                    let flag = |f: &Option<Bool<'ctx>>| f.clone().ok_or("unknown branch flags");
                    let taken = match op {
                        0x74 => flag(&state.zero)?,
                        0x75 => flag(&state.zero)?.not(),
                        0x7c => flag(&state.less)?,
                        _ => Bool::or(ctx, &[&flag(&state.less)?, &flag(&state.zero)?]),
                    };
                    let mut branch = state.clone();
                    branch.pc = target;
                    branch.guard = Bool::and(ctx, &[&state.guard, &taken]);
                    if feasible(solver, &branch.guard)? {
                        pending.push(branch);
                    }
                    state.guard = Bool::and(ctx, &[&state.guard, &taken.not()]);
                    if !feasible(solver, &state.guard)? {
                        break;
                    }
                    2
                }
                _ => return Err("unsupported reachable prefix instruction"),
            };
            state.pc += size;
        }
    }
    Ok(exits)
}

fn store_exit<'ctx>(code: &[u8], state: State<'ctx>) -> Result<Exit<'ctx>, &'static str> {
    let mut tail = code.get(TAIL..RET_END).ok_or("missing store block")?;
    let mut stores = Vec::new();
    let mut pc = TAIL;
    while tail != [0xc3] {
        let [0x48, 0x89, mode, rest @ ..] = tail else {
            return Err("unsupported store");
        };
        if mode & 7 != 0 {
            return Err("store is not RAX-relative");
        }
        let (disp, next) = match (mode >> 6, rest) {
            (0, _) => (0, rest),
            (1, [disp, next @ ..]) if *disp <= OBJECT_SIZE - 8 => (*disp, next),
            _ => return Err("store outside result object"),
        };
        let value = state.regs[usize::from((mode >> 3) & 7)]
            .clone()
            .ok_or("unseeded store value")?;
        stores.push((pc, disp, value));
        pc += tail.len() - next.len();
        tail = next;
    }
    let leaves = RESULT_REGS.map(|reg| state.regs[reg].clone().ok_or("unseeded live-in"));
    let [a, b, c, d] = leaves;
    Ok(Exit {
        guard: state.guard,
        pointer: state.regs[0].clone().ok_or("unseeded return pointer")?,
        leaves: [a?, b?, c?, d?],
        stores,
    })
}

fn domain<'ctx>(inputs: &[BV<'ctx>; 6], solver: &Solver<'ctx>) -> [Bool<'ctx>; 5] {
    let [src, dst, house, exists, distinct, amount] = inputs;
    let ctx = src.get_ctx();
    let word = |value| BV::from_i64(ctx, value, 64);
    let and = |args: &[&Bool<'ctx>]| Bool::and(ctx, args);
    let fits = |wide: &BV<'ctx>| wide._eq(&wide.extract(63, 0).sign_ext(64));
    let fee = word(25).sign_ext(64);
    let total = amount.sign_ext(64).bvadd(&fee);
    let positive = amount.bvsgt(&word(0));
    let exists = exists._eq(&word(1));
    let distinct = distinct._eq(&word(1));
    let eligible = and(&[&positive, &exists, &distinct]);
    let enough = src.sign_ext(64).bvsge(&total);
    let success = and(&[&eligible, &enough]);
    solver.assert(&src.bvsge(&word(0)));
    for carrier in [&inputs[3], &inputs[4]] {
        solver.assert(&carrier.bvule(&word(1)));
    }
    solver.assert(&eligible.implies(&fits(&total)));
    solver.assert(&success.implies(&and(&[
        &fits(&dst.sign_ext(64).bvadd(&amount.sign_ext(64))),
        &fits(&house.sign_ext(64).bvadd(&fee)),
    ])));
    [
        positive.not(),
        and(&[&positive, &exists.not()]),
        and(&[&positive, &exists, &distinct.not()]),
        and(&[&eligible, &enough.not()]),
        success,
    ]
}

fn check_partition<'ctx>(
    exits: &[Exit<'ctx>],
    cases: &[Bool<'ctx>],
    solver: &Solver<'ctx>,
) -> Result<(), &'static str> {
    let mut seen = BTreeSet::new();
    for exit in exits {
        if !feasible(solver, &exit.guard)? {
            return Err("spurious infeasible path");
        }
        let mut matched = None;
        for (index, case) in cases.iter().enumerate() {
            if !feasible(solver, &exit.guard.iff(case).not())? {
                matched = Some(index);
                break;
            }
        }
        if !seen.insert(matched.ok_or("unexpected feasible path guard")?) {
            return Err("duplicate feasible path");
        }
    }
    if seen.len() != cases.len() {
        return Err("missing feasible path");
    }
    let ctx = solver.get_context();
    let guards = exits.iter().map(|exit| &exit.guard).collect::<Vec<_>>();
    if feasible(solver, &Bool::or(ctx, &guards).not())? {
        return Err("uncovered inputs");
    }
    for (index, guard) in guards.iter().enumerate() {
        for other in &guards[..index] {
            if feasible(solver, &Bool::and(ctx, &[guard, other]))? {
                return Err("overlapping feasible paths");
            }
        }
    }
    Ok(())
}

fn compare_exit<'ctx>(
    exit: &Exit<'ctx>,
    base: &BV<'ctx>,
    source: &BV<'ctx>,
    ir: &IrFunctionEncoding<'ctx>,
    solver: &Solver<'ctx>,
) -> Result<(), &'static str> {
    let ctx = base.get_ctx();
    if exit
        .stores
        .iter()
        .map(|(pc, disp, _)| (*pc, *disp))
        .collect::<Vec<_>>()
        != [(0x5b, 0), (0x5e, 8), (0x62, 16), (0x66, 24)]
    {
        return Err("incorrect ordered write trace");
    }
    let wrong =
        |condition: &Bool<'ctx>| feasible(solver, &Bool::and(ctx, &[&exit.guard, condition]));
    if wrong(&exit.pointer._eq(base).not())? {
        return Err("wrong returned pointer");
    }
    let stores = exit.stores.iter().map(|(_, _, word)| word);
    for (index, (live_in, stored)) in exit.leaves.iter().zip(stores.clone()).enumerate() {
        let high = 255 - 64 * index as u32;
        if wrong(&live_in._eq(&source.extract(high, high - 63)).not())? {
            return Err("source live-in mismatch");
        }
        if wrong(&live_in._eq(stored).not())? {
            return Err("stored word mismatch");
        }
    }
    let words: Vec<_> = stores.collect();
    let post = words[0].concat(words[1]).concat(words[2]).concat(words[3]);
    let (returns, defined) = ir;
    for (guard, obligation) in defined {
        if wrong(&Bool::and(ctx, &[guard, &obligation.not()]))? {
            return Err("undefined IR path");
        }
    }
    if wrong(
        &Bool::or(
            ctx,
            &returns.iter().map(|(guard, _)| guard).collect::<Vec<_>>(),
        )
        .not(),
    )? {
        return Err("uncovered IR return");
    }
    for (guard, value) in returns {
        if wrong(&Bool::and(ctx, &[guard, &post._eq(value).not()]))? {
            return Err("IR post-state mismatch");
        }
    }
    Ok(())
}

#[test]
fn pinned_f0_all_feasible_paths_match_source_ir_and_captured_post_state() {
    let mut config = Config::new();
    config.set_timeout_msec(10_000);
    let ctx = Context::new(&config);
    for (case, source_hash, result_hashes) in CASES {
        let source = pinned(case, "case.mm", source_hash);
        let mut models = encode_pure_i64_module(
            std::str::from_utf8(&source).unwrap(),
            &ctx,
            true,
            RefinedAdmission::CompositeV29,
        )
        .unwrap();
        let source = models.swap_remove(
            models
                .iter()
                .position(|model| model.function_name == "transfer")
                .unwrap(),
        );
        let inputs: &[BV<'_>; 6] = source.inputs.as_slice().try_into().unwrap();
        assert_eq!(source.value.get_size(), 256);
        let ir = pinned(case, "program.ll", IR_SHA);
        // The pinned program.ll is parsed and signature-checked by the IR encoder.
        let ir =
            unsafe { encode_ir_function_for_comparison(&ir, "transfer", &source, false, &ctx) }
                .unwrap();
        let object = pinned(case, "program.o", OBJECT_SHA);
        let code = transfer_bytes(&object);
        let base = BV::fresh_const(&ctx, "result_address", 64);
        let solver = Solver::new(&ctx);
        let word = |value| BV::from_u64(&ctx, value, 64);
        solver.assert(&base.bvand(&word(7))._eq(&word(0)));
        solver.assert(&base.bvuge(&word(32)));
        solver.assert(&base.bvule(&word(u64::MAX - 64)));
        let cases = domain(inputs, &solver);
        for condition in source
            .requires_domain
            .iter()
            .chain(&source.param_domain)
            .chain(&source.definedness)
        {
            assert!(
                !feasible(&solver, &condition.not()).unwrap(),
                "source domain excludes this slice"
            );
        }
        let paths = enumerate(code, inputs, &base, &solver).unwrap();
        check_partition(&paths, &cases, &solver).unwrap();
        for path in &paths {
            compare_exit(path, &base, &source.value, &ir, &solver).unwrap();
        }
        check_captures(case, result_hashes, code, inputs, &base, &paths, &solver);
        adapter_contract::check_adapter(case, result_hashes, code, inputs, &base, &paths, &solver);

        if case == "py03-d01" {
            let mut bad = paths.clone();
            bad.pop();
            assert_eq!(
                check_partition(&bad, &cases, &solver),
                Err("missing feasible path")
            );
            bad = paths.clone();
            bad.push(paths[0].clone());
            assert_eq!(
                check_partition(&bad, &cases, &solver),
                Err("duplicate feasible path")
            );
            bad.last_mut().unwrap().guard = Bool::from_bool(&ctx, false);
            assert_eq!(
                check_partition(&bad, &cases, &solver),
                Err("spurious infeasible path")
            );
            bad = paths.clone();
            bad[0].leaves[0] = bad[0].leaves[0].bvxor(&BV::from_u64(&ctx, 1, 64));
            assert_eq!(
                compare_exit(&bad[0], &base, &source.value, &ir, &solver),
                Err("source live-in mismatch")
            );
            bad = paths.clone();
            bad[0].stores.swap(1, 2);
            assert_eq!(
                compare_exit(&bad[0], &base, &source.value, &ir, &solver),
                Err("incorrect ordered write trace")
            );
            bad = paths.clone();
            bad[0].stores[1].2 = bad[0].stores[1].2.bvxor(&word(1));
            assert_eq!(
                compare_exit(&bad[0], &base, &source.value, &ir, &solver),
                Err("stored word mismatch")
            );
            let mut bad_ir = ir.clone();
            for (_, value) in &mut bad_ir.0 {
                *value = value.bvxor(&BV::from_u64(&ctx, 1, 256));
            }
            assert_eq!(
                compare_exit(&paths[0], &base, &source.value, &bad_ir, &solver),
                Err("IR post-state mismatch")
            );
            let mut bad_bytes = code.to_vec();
            bad_bytes[0xb] = 0x74; // jle -> je
            let bad = enumerate(&bad_bytes, inputs, &base, &solver).unwrap();
            assert_eq!(
                check_partition(&bad, &cases, &solver),
                Err("unexpected feasible path guard")
            );

            let mut bad_bytes = code.to_vec();
            bad_bytes[0x7c] = 0xe8; // addq $-25, %rsi -> addq $-24, %rsi
            let bad = enumerate(&bad_bytes, inputs, &base, &solver).unwrap();
            check_partition(&bad, &cases, &solver).unwrap();
            assert_eq!(
                bad.iter()
                    .filter_map(|path| compare_exit(path, &base, &source.value, &ir, &solver).err())
                    .collect::<Vec<_>>(),
                ["source live-in mismatch"]
            );

            let mut bad_bytes = code.to_vec();
            let (first, second) = bad_bytes[0x5e..0x66].split_at_mut(4);
            first.swap_with_slice(second);
            let bad = enumerate(&bad_bytes, inputs, &base, &solver).unwrap();
            check_partition(&bad, &cases, &solver).unwrap();
            for path in &bad {
                assert_eq!(
                    compare_exit(path, &base, &source.value, &ir, &solver),
                    Err("incorrect ordered write trace")
                );
            }

            let mut bad_bytes = code.to_vec();
            bad_bytes[0] = 0x90;
            assert!(matches!(
                enumerate(&bad_bytes, inputs, &base, &solver),
                Err("unsupported reachable prefix instruction")
            ));
            for displacement in [0xf3, 0xf4] {
                let mut bad_bytes = code.to_vec();
                bad_bytes[0xc] = displacement;
                assert!(matches!(
                    enumerate(&bad_bytes, inputs, &base, &solver),
                    Err("cycle or invalid branch target")
                ));
            }
        }
    }
}

fn check_captures<'ctx>(
    case: &str,
    result_hashes: [&str; 4],
    code: &[u8],
    inputs: &[BV<'ctx>; 6],
    base: &BV<'ctx>,
    paths: &[Exit<'ctx>],
    solver: &Solver<'ctx>,
) {
    let ctx = base.get_ctx();
    for (index, (config_hash, result_hash)) in CONFIG_SHA.into_iter().zip(result_hashes).enumerate()
    {
        let config = pinned(
            case,
            &format!("{case}-positive-{index}-config.bin"),
            config_hash,
        );
        let result = pinned(
            case,
            &format!("{case}-positive-{index}-result.bin"),
            result_hash,
        );
        let address = qword(&result, 32);
        solver.push();
        solver.assert(&base._eq(&BV::from_u64(ctx, address, 64)));
        for (parameter, offset) in inputs.iter().zip([96, 104, 112, 120, 128, 136]) {
            solver.assert(&parameter._eq(&BV::from_u64(ctx, qword(&config, offset), 64)));
        }
        let matching = paths
            .iter()
            .filter(|path| feasible(solver, &path.guard).unwrap())
            .collect::<Vec<_>>();
        let [path] = matching.as_slice() else {
            panic!("capture must select exactly one path");
        };
        solver.assert(&path.guard);
        assert_eq!(solver.check(), SatResult::Sat);
        let model = solver.get_model().unwrap();
        let registers = RESULT_REGS
            .into_iter()
            .zip(&path.leaves)
            .map(|(register, value)| {
                (
                    register as u8,
                    model.eval(value, false).unwrap().as_u64().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        let returned = model.eval(&path.pointer, false).unwrap().as_u64().unwrap();
        assert_eq!(returned, qword(&result, 40));
        let before = &result[96..128];
        assert_eq!(before, [u8::try_from(qword(&config, 72)).unwrap(); 32]);
        let initial = initial_bytes(address, before, u8::try_from(qword(&config, 64)).unwrap());
        let (trace, post) = replay_stores(
            &code[TAIL..RET_END],
            TAIL,
            &[(0, returned)],
            &registers,
            initial,
        )
        .unwrap();
        assert_eq!(
            compare(
                &trace,
                &expected_trace(address),
                &(address..address + u64::from(OBJECT_SIZE)),
                &(0..0)
            ),
            Ok(())
        );
        let captured = (address - 32..address + 64)
            .zip(
                result[160..192]
                    .iter()
                    .chain(&result[128..160])
                    .chain(&result[192..224])
                    .copied(),
            )
            .collect();
        assert_eq!(post, captured, "{case} capture {index}");
        solver.pop(1);
    }
}
