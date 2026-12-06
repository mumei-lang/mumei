use super::{
    assert_path_assumptions, check_function, disassemble, input_substitutions, lift, Ast, BTreeMap,
    Bool, Context, FunctionOutcome, SatResult, Solver, BV,
};
use mumei_core::semantic_contract::{encode_pure_i64_module, RefinedAdmission};
use z3::Config;

const CAP: usize = 4;
const SOURCE_LAST_COUNT: u64 = 3;
const SOURCE: &str = "
atom prefix(n: i64, seed: i64, first: i64, step: i64) -> i64
requires: n >= 0;
ensures: true;
body: {
    let i = 0;
    let acc = seed;
    let term = first;
    while i < n invariant: i >= 0 && i <= n decreases: n - i {
        acc = acc + term;
        term = term + step;
        i = i + 1;
    };
    acc
};";

const LOOP_BYTES: [u8; 23] = [
    0x48, 0x89, 0xf0, // movq %rsi, %rax
    0x45, 0x31, 0xc0, // xorl %r8d, %r8d
    0x49, 0x39, 0xf8, // cmpq %rdi, %r8
    0x7d, 0x0b, // jge exit
    0x48, 0x01, 0xd0, // addq %rdx, %rax
    0x48, 0x01, 0xca, // addq %rcx, %rdx
    0x49, 0xff, 0xc0, // incq %r8
    0xeb, 0xf0, // jmp cmp
    0xc3, // retq
];

fn finite_prefix(count: i64, seed: u64, words: &[u64]) -> Option<(u64, i128)> {
    let count = usize::try_from(count).ok()?;
    if count > CAP {
        return None;
    }
    let words = words.get(..count)?;
    let mut modular = seed;
    let mut signed = i128::from(seed as i64);
    for &word in words {
        modular = modular.wrapping_add(word);
        signed += i128::from(word as i64);
    }
    Some((modular, signed))
}

fn progression_sum<'ctx>(seed: &BV<'ctx>, first: &BV<'ctx>, step: &BV<'ctx>, k: u64) -> BV<'ctx> {
    let context = seed.get_ctx();
    let word = |n| BV::from_u64(context, n, 64);
    let triangle = k * k.saturating_sub(1) / 2;
    seed.bvadd(&first.bvmul(&word(k)))
        .bvadd(&step.bvmul(&word(triangle)))
}

#[test]
fn finite_fold_checks_empty_full_rejected_and_signed_wrapping_cases() {
    assert_eq!(finite_prefix(0, 17, &[]), Some((17, 17)));
    assert_eq!(finite_prefix(4, 10, &[1, 2, 3, 4]), Some((20, 20)));
    assert_eq!(
        finite_prefix(2, 0, &[i64::MAX as u64, 1]),
        Some((i64::MIN as u64, 1_i128 << 63))
    );
    assert_eq!(finite_prefix(2, u64::MAX, &[2, u64::MAX]), Some((0, 0)));
    assert_eq!(finite_prefix(1, 0, &[u64::MAX]), Some((u64::MAX, -1)));
    for count in [i64::MIN, -1, 5, i64::MAX] {
        assert_eq!(finite_prefix(count, 0, &[1; 5]), None);
    }
    assert_eq!(finite_prefix(4, 0, &[1; 3]), None);

    let context = Context::new(&Config::new());
    let word = |bits| BV::from_u64(&context, bits, 64);
    for (seed, first, step) in [
        (17_u64, 5_u64, 3_u64),
        (0, i64::MAX as u64, 1),
        (u64::MAX, u64::MAX - 1, 3),
        (i64::MIN as u64, 5, u64::MAX),
    ] {
        let words: [u64; CAP] =
            std::array::from_fn(|j| first.wrapping_add(step.wrapping_mul(j as u64)));
        for k in 0..=CAP {
            let (expected, _) = finite_prefix(k as i64, seed, &words).unwrap();
            let formula = progression_sum(&word(seed), &word(first), &word(step), k as u64);
            assert_eq!(formula.simplify().as_u64(), Some(expected), "k={k}");
        }
    }
}

#[test]
fn real_byte_scalar_loop_and_source_match_the_independent_bounded_sum() {
    let context = Context::new(&Config::new());
    let model = encode_pure_i64_module(SOURCE, &context, true, RefinedAdmission::Reject)
        .unwrap()
        .pop()
        .unwrap();
    let code = disassemble(&LOOP_BYTES, 0).unwrap();
    let lifted = lift(
        &code,
        LOOP_BYTES.len() as u64,
        &model,
        &BTreeMap::new(),
        &context,
    )
    .unwrap();
    assert!(!lifted.frame_memory_use.input);
    assert!(model.loop_bound_exits.is_some());
    let args = &lifted.arguments;
    let [count, seed, first, step] = args.as_slice() else {
        panic!("expected signed count and three word arguments");
    };
    let substitutions = input_substitutions(&model, args);
    let source = model.value.substitute(&substitutions);
    for k in 0..=SOURCE_LAST_COUNT {
        let count_is_k = count._eq(&BV::from_u64(&context, k, 64));
        let reference = progression_sum(seed, first, step, k);
        let mut guards = Vec::new();
        let mut feasible = 0;
        for path in &lifted.paths {
            let solver = Solver::new(&context);
            solver.assert(&count_is_k);
            assert_path_assumptions(&solver, &model, args, path);
            match solver.check() {
                SatResult::Unsat => continue,
                SatResult::Sat => feasible += 1,
                SatResult::Unknown => panic!("unknown path feasibility at k={k}"),
            }
            let conditions: Vec<_> = path
                .path_conditions
                .iter()
                .map(|condition| condition.substitute(&substitutions))
                .collect();
            guards.push(Bool::and(&context, &conditions.iter().collect::<Vec<_>>()));
            for result in [&source, &path.return_values[0].substitute(&substitutions)] {
                solver.push();
                solver.assert(&result._eq(&reference).not());
                assert_eq!(
                    solver.check(),
                    SatResult::Unsat,
                    "reference mismatch at k={k}"
                );
                solver.pop(1);
            }
        }
        assert!(feasible > 0, "vacuous pre-state at k={k}");
        let coverage = Solver::new(&context);
        coverage.assert(&count_is_k);
        coverage.assert(&Bool::or(&context, &guards.iter().collect::<Vec<_>>()).not());
        assert_eq!(coverage.check(), SatResult::Unsat, "uncovered k={k}");
    }

    let exit_domain = model.loop_bound_exits.as_ref().unwrap();
    let solver = Solver::new(&context);
    solver.assert(&exit_domain.substitute(&substitutions));
    solver.assert(&count.bvsgt(&BV::from_u64(&context, SOURCE_LAST_COUNT, 64)));
    assert_eq!(solver.check(), SatResult::Unsat, "over-cap source domain");
    assert_eq!(
        check_function(&LOOP_BYTES, 0, &model, &BTreeMap::new(), &context),
        FunctionOutcome::Equivalent
    );
    let mut too_many_iterations = LOOP_BYTES;
    too_many_iterations[9..11].copy_from_slice(&[0x90, 0x90]); // Never take the exit.
    assert_eq!(
        check_function(&too_many_iterations, 0, &model, &BTreeMap::new(), &context),
        FunctionOutcome::OutsideProfile("loop_bound")
    );
}

#[test]
fn wrong_folds_and_widened_signed_results_have_counterexamples() {
    let context = Context::new(&Config::new());
    let seed = BV::fresh_const(&context, "sum_seed", 64);
    let first = BV::fresh_const(&context, "sum_first", 64);
    let step = BV::fresh_const(&context, "sum_step", 64);
    let expected = progression_sum(&seed, &first, &step, CAP as u64);
    for wrong in [
        progression_sum(&seed, &first, &step, (CAP - 1) as u64),
        seed.bvadd(&first.bvmul(&BV::from_u64(&context, CAP as u64, 64))),
        progression_sum(&BV::from_u64(&context, 0, 64), &first, &step, CAP as u64),
    ] {
        let solver = Solver::new(&context);
        solver.assert(&expected._eq(&wrong).not());
        assert_eq!(solver.check(), SatResult::Sat);
    }

    let solver = Solver::new(&context);
    solver.assert(&seed._eq(&BV::from_i64(&context, i64::MAX, 64)));
    solver.assert(&first._eq(&BV::from_u64(&context, 1, 64)));
    let exact = seed.sign_ext(1).bvadd(&first.sign_ext(1));
    let wrapped = progression_sum(&seed, &first, &step, 1);
    solver.assert(&exact.extract(63, 0)._eq(&wrapped));
    solver.assert(&exact._eq(&wrapped.sign_ext(1)).not());
    assert_eq!(solver.check(), SatResult::Sat, "exact signed vs wrapping");
}
