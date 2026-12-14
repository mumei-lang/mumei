use super::{
    assert_path_assumptions, check_function, disassemble, input_substitutions, lift, Ast, BTreeMap,
    Bool, Context, FunctionOutcome, LiftedFunction, SatResult, Solver, BV,
};
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
use crate::codegen::compile_to_module;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
use mumei_core::hir::lower_atom_to_hir_with_env;
use mumei_core::native_bundle::{prepare_module_source, sha256};
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
use mumei_core::parser::{parse_module_checked, Item};
use mumei_core::semantic_contract::{
    encode_pure_i64_module, extract_pure_i64_module_contracts, RefinedAdmission,
    SemanticContractError,
};
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
use mumei_core::verification::ModuleEnv;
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

const OVERTIME_MODEL: &str = "
atom overtime_probe(daily: [i64], n: i64, threshold: i64) -> i64
requires: true;
ensures: true;
body: { 0 };";

const PY02_D05_FIXED: &str = "atom overtime_minutes(daily: [i64], n: i64, threshold: i64) -> i64
    requires: len(daily) == n && n >= 1;
    ensures: result >= 0 && result == sum(k, 0, n, if daily[k] > threshold { daily[k] - threshold } else { 0 });
    body: {
        let extra = 0;
        let i = 0;
        while i < n
        invariant: i >= 0 && i <= n && extra >= 0 && extra == sum(k, 0, i, if daily[k] > threshold { daily[k] - threshold } else { 0 })
        decreases: n - i
        {
            extra = extra + (if daily[i] > threshold { daily[i] - threshold } else { 0 });
            i = i + 1;
        };
        extra
    }
";

const PY02_D05_POST_SUM: &str =
    " && result == sum(k, 0, n, if daily[k] > threshold { daily[k] - threshold } else { 0 })";

fn py02_d05_ports() -> [(&'static str, String); 2] {
    [
        (
            "d83fd5793643ee30dd29d0e3b2d126dd8d1b490d434c2c959e1071efb8203ab0",
            PY02_D05_FIXED.to_owned(),
        ),
        (
            "2f19fcb1879485e8db1128bd19b44561220a2c5d314952331116e6bcf0e0450f",
            PY02_D05_FIXED
                .replace("let i = 0;", "let i = 1;")
                .replace("invariant: i >= 0", "invariant: i >= 1")
                .replace("sum(k, 0, i,", "sum(k, 1, i,"),
        ),
    ]
}

const OVERTIME_BYTES: &[u8] = &[
    0x31, 0xc0, // xorl %eax, %eax
    0x48, 0x83, 0xfa, 0x04, // cmpq $4, %rdx
    0x77, 0x24, // ja retq (unsigned cap, including negative counts)
    0x45, 0x31, 0xc0, // xorl %r8d, %r8d
    0x45, 0x31, 0xd2, // xorl %r10d, %r10d
    0x49, 0x39, 0xd0, // loop: cmpq %rdx, %r8
    0x7d, 0x19, // jge retq
    0x4e, 0x8b, 0x0c, 0xc6, // movq (%rsi,%r8,8), %r9
    0x4d, 0x89, 0xcb, // movq %r9, %r11
    0x49, 0x29, 0xcb, // subq %rcx, %r11
    0x49, 0x39, 0xc9, // cmpq %rcx, %r9
    0x4d, 0x0f, 0x4e, 0xda, // cmovleq %r10, %r11
    0x4c, 0x01, 0xd8, // addq %r11, %rax
    0x49, 0xff, 0xc0, // incq %r8
    0xeb, 0xe2, // jmp loop
    0xc3, // retq
];

fn overtime_reference(count: i64, threshold: i64, daily: &[i64]) -> Option<(u64, i128)> {
    let length = usize::try_from(count).ok()?;
    if length > CAP {
        return None;
    }
    let terms = daily
        .get(..length)?
        .iter()
        .map(|&minutes| (i128::from(minutes) - i128::from(threshold)).max(0));
    let exact: i128 = terms.sum();
    Some((exact as u64, exact))
}

const OVERTIME_OVERFLOW: [(&[i64], i64, u64, i128); 4] = [
    (&[i64::MAX], -1, 1 << 63, 1 << 63),
    (&[i64::MAX, 1], 0, 1 << 63, 1 << 63),
    (&[i64::MAX, i64::MAX, 2], 0, 0, 1 << 64),
    (&[i64::MAX], i64::MIN, u64::MAX, u64::MAX as i128),
];

#[test]
fn overtime_finite_sum_distinguishes_bounds_and_integer_overflow() {
    for (daily, count, threshold, expected) in [
        (&[][..], 0, 480, (0, 0)),
        (&[600, 100][..], 2, 480, (120, 120)),
        (&[480, -1, 480, 600][..], 3, 480, (0, 0)),
        (&[480, -1, 480, 600][..], 4, 480, (120, 120)),
    ] {
        assert_eq!(overtime_reference(count, threshold, daily), Some(expected));
    }
    for (daily, threshold, word, exact) in OVERTIME_OVERFLOW {
        assert_eq!(
            overtime_reference(daily.len() as i64, threshold, daily),
            Some((word, exact))
        );
        assert_ne!(i128::from(word as i64), exact);
    }
    for count in [i64::MIN, -1, 5, i64::MAX] {
        assert_eq!(overtime_reference(count, 0, &[1; 5]), None);
    }
    assert_eq!(overtime_reference(4, 0, &[1; 3]), None);
    let daily = [600, 100];
    assert_eq!(overtime_reference(1, 480, &daily[1..]), Some((0, 0)));
    assert_eq!(overtime_reference(2, 480, &daily), Some((120, 120)));
}

#[test]
fn caller_memory_overtime_loop_matches_finite_sum_modulo_word_size() {
    assert_eq!(
        sha256(OVERTIME_BYTES),
        "873244d72f6e49ce254d4ad3b6b1c91984e50af7e891756d9e75489c5c25e8c4"
    );
    let context = Context::new(&Config::new());
    let model = encode_pure_i64_module(
        OVERTIME_MODEL,
        &context,
        true,
        RefinedAdmission::CompositeV26,
    )
    .unwrap()
    .pop()
    .unwrap();
    let lift_bytes = |bytes: &[u8]| {
        let code = disassemble(bytes, 0).unwrap();
        lift(
            &code,
            bytes.len() as u64,
            &model,
            &BTreeMap::new(),
            &context,
        )
        .unwrap()
    };
    let lifted = lift_bytes(OVERTIME_BYTES);
    assert!(lifted.frame_memory_use.input);
    let arguments = &lifted.arguments;
    let [count, threshold] = arguments.as_slice() else {
        panic!("expected the count and threshold scalar arguments");
    };
    let (length, array) = model.array_params[0].as_ref().unwrap();
    let word = |bits| BV::from_u64(&context, bits, 64);
    let zero = word(0);
    let cells: Vec<_> = (0..CAP)
        .map(|i| array.select(&word(i as u64)).as_bv().unwrap())
        .collect();
    let wide_zero = BV::from_u64(&context, 0, 128);
    let wide_threshold = threshold.sign_ext(64);
    for k in 0..=CAP {
        let bound = word(k as u64);
        let exact_sum = cells[..k]
            .iter()
            .rev()
            .fold(wide_zero.clone(), |sum, daily| {
                let difference = daily.sign_ext(64).bvsub(&wide_threshold);
                let contribution = difference.bvsgt(&wide_zero).ite(&difference, &wide_zero);
                contribution.bvadd(&sum)
            });
        let expected = exact_sum.extract(63, 0);
        let solver = Solver::new(&context);
        solver.assert(&count._eq(&bound));
        solver.assert(&length._eq(&bound));
        check_overtime_paths(&context, &solver, &lifted, |path_solver, actual| {
            for (daily, t, bits, exact) in OVERTIME_OVERFLOW
                .into_iter()
                .filter(|case| case.0.len() == k)
            {
                path_solver.push();
                path_solver.assert(&threshold._eq(&word(t as u64)));
                for (cell, &minutes) in cells.iter().zip(daily) {
                    path_solver.assert(&cell._eq(&word(minutes as u64)));
                }
                assert_eq!(
                    path_solver.check(),
                    SatResult::Sat,
                    "missing overflow witness"
                );
                let expected_exact = BV::from_str(&context, 128, &exact.to_string()).unwrap();
                let correct = Bool::and(
                    &context,
                    &[&actual._eq(&word(bits)), &exact_sum._eq(&expected_exact)],
                );
                path_solver.assert(&correct.not());
                assert_eq!(
                    path_solver.check(),
                    SatResult::Unsat,
                    "wrong overflow result"
                );
                path_solver.pop(1);
            }
            path_solver.assert(&actual._eq(&expected).not());
            assert_eq!(
                path_solver.check(),
                SatResult::Unsat,
                "caller-memory mismatch at k={k}"
            );
        });
    }

    let solver = Solver::new(&context);
    solver.assert(&count.bvugt(&word(CAP as u64)));
    check_overtime_paths(&context, &solver, &lifted, |path_solver, actual| {
        path_solver.assert(&actual._eq(&zero).not());
        assert_eq!(
            path_solver.check(),
            SatResult::Unsat,
            "bad out-of-cap sentinel"
        );
    });

    let mut skip_first = OVERTIME_BYTES.to_vec();
    skip_first.splice(8..11, [0x41, 0xb8, 1, 0, 0, 0]); // movl $1, %r8d
    skip_first[7] += 3; // keep the cap branch targeting retq
    let buggy = lift_bytes(&skip_first);
    let [buggy_count, buggy_threshold] = buggy.arguments.as_slice() else {
        panic!("expected the count and threshold scalar arguments");
    };
    let solver = Solver::new(&context);
    solver.assert(&buggy_count._eq(&word(2)));
    solver.assert(&length._eq(&word(2)));
    solver.assert(&buggy_threshold._eq(&word(480)));
    solver.assert(&cells[0]._eq(&word(600)));
    solver.assert(&cells[1]._eq(&word(100)));
    let (expected, _) = overtime_reference(2, 480, &[600, 100]).unwrap();
    check_overtime_paths(&context, &solver, &buggy, |path_solver, actual| {
        path_solver.assert(&actual._eq(&word(expected)).not());
        assert_eq!(
            path_solver.check(),
            SatResult::Sat,
            "missed skip-first counterexample"
        );
        path_solver.assert(&actual._eq(&zero).not());
        assert_eq!(
            path_solver.check(),
            SatResult::Unsat,
            "wrong skip-first return"
        );
    });
}

fn check_overtime_paths<'ctx>(
    context: &'ctx Context,
    solver: &Solver<'ctx>,
    lifted: &LiftedFunction<'ctx>,
    check: impl Fn(&Solver<'ctx>, &BV<'ctx>),
) {
    let mut guards = Vec::new();
    for path in &lifted.paths {
        let guard = Bool::and(context, &path.path_conditions.iter().collect::<Vec<_>>());
        solver.push();
        solver.assert(&guard);
        match solver.check() {
            SatResult::Unsat => {
                solver.pop(1);
                continue;
            }
            SatResult::Sat => (),
            SatResult::Unknown => panic!("unknown caller-memory path"),
        }
        guards.push(guard);
        let [actual] = path.return_values.as_slice() else {
            panic!("expected one return value");
        };
        check(solver, actual);
        solver.pop(1);
    }
    assert!(!guards.is_empty(), "vacuous caller-memory slice");
    solver.assert(&Bool::or(context, &guards.iter().collect::<Vec<_>>()).not());
    assert_eq!(
        solver.check(),
        SatResult::Unsat,
        "uncovered caller-memory slice"
    );
}

#[test]
fn py02_d05_sum_postcondition_stays_outside_native_source_admission() {
    let profile = RefinedAdmission::CompositeV29;
    for (digest, source) in py02_d05_ports() {
        assert_eq!(sha256(source.as_bytes()), digest);
        assert!(matches!(
            prepare_module_source(&source, profile),
            Err(error) if error.0 == "unsupported or invalid module source"
        ));
        assert!(matches!(
            extract_pure_i64_module_contracts(&source, "case.mm", None, profile),
            Err(SemanticContractError::Unsupported(
                "call target outside module"
            ))
        ));
        let without_post_sum = source.replace(PY02_D05_POST_SUM, "");
        assert!(
            extract_pure_i64_module_contracts(&without_post_sum, "case.mm", None, profile).is_ok()
        );
        assert!(matches!(
            prepare_module_source(&without_post_sum, profile),
            Err(error) if error.0 == "profile requires exactly one main atom"
        ));
        let with_main =
            format!("{source}\natom main() -> i64 requires: true; ensures: true; body: {{ 0 }};");
        assert!(matches!(
            extract_pure_i64_module_contracts(&with_main, "case.mm", None, profile),
            Err(SemanticContractError::Unsupported(
                "call target outside module"
            ))
        ));
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn assert_query(solver: &Solver<'_>, predicate: &Bool<'_>, expected: SatResult, label: &str) {
    solver.push();
    solver.assert(predicate);
    assert_eq!(solver.check(), expected, "{label}");
    solver.pop(1);
}

#[test]
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn py02_d05_compiled_ports_match_bounded_body_and_check_original_sum() {
    let mut config = Config::new();
    config.set_timeout_msec(5_000);
    let context = Context::new(&config);
    let word = |n| BV::from_i64(&context, n, 64);
    let zero = word(0);
    let wide_zero = zero.sign_ext(64);
    let signed_max = word(i64::MAX).sign_ext(64);
    let profile = RefinedAdmission::CompositeV29;
    for (start, (digest, source)) in py02_d05_ports().into_iter().enumerate() {
        assert_eq!(sha256(source.as_bytes()), digest);
        assert_eq!(source.matches(PY02_D05_POST_SUM).count(), 1);
        let model_source = source.replace(PY02_D05_POST_SUM, "");
        let items = parse_module_checked(&source).unwrap();
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("expected exactly one pinned atom");
        };
        let model_items = parse_module_checked(&model_source).unwrap();
        let [Item::Atom(model_atom)] = model_items.as_slice() else {
            panic!("expected exactly one model atom");
        };
        assert_eq!(atom.body_expr, model_atom.body_expr);
        assert_eq!(atom.requires, model_atom.requires);
        let env = ModuleEnv::new();
        let hir = lower_atom_to_hir_with_env(atom, Some(&env));
        let ir = compile_to_module(&hir.emit_view(), &env, &[]).unwrap();
        let mut models = encode_pure_i64_module(&model_source, &context, true, profile).unwrap();
        let model = models.pop().unwrap();
        assert!(models.is_empty());
        let [count, threshold] = model.inputs.as_slice() else {
            panic!("expected exactly two scalar inputs");
        };
        let (length, cells) = model.array_params[0].as_ref().unwrap();
        let source_exit = model.loop_bound_exits.as_ref().unwrap();
        if start == 0 {
            let solver = Solver::new(&context);
            solver.assert(&count._eq(&word(CAP as i64)));
            solver.assert(&length._eq(count));
            assert_query(
                &solver,
                source_exit,
                SatResult::Unsat,
                "fixed body does not record its fourth-iteration exit",
            );
        }
        for k in 1..=SOURCE_LAST_COUNT {
            let solver = Solver::new(&context);
            solver.assert(&count._eq(&word(k as i64)));
            solver.assert(&length._eq(count));
            assert_eq!(solver.check(), SatResult::Sat);
            for obligation in model
                .requires_domain
                .iter()
                .chain(&model.array_len_domain)
                .chain(&model.definedness)
                .chain(&model.perform_definedness)
                .chain(std::iter::once(source_exit))
            {
                assert_query(
                    &solver,
                    &obligation.not(),
                    SatResult::Unsat,
                    "source precondition, definedness or bounded exit",
                );
            }
            let terms: Vec<_> = (0..k)
                .map(|i| {
                    let cell = cells.select(&word(i as i64)).as_bv().unwrap();
                    let difference = cell.sign_ext(64).bvsub(&threshold.sign_ext(64));
                    cell.bvsgt(threshold).ite(&difference, &wide_zero)
                })
                .collect();
            let expected = terms[start..]
                .iter()
                .fold(wide_zero.clone(), |a, b| a.bvadd(b));
            let contract = if start == 0 {
                expected.clone()
            } else {
                expected.bvadd(&terms[0])
            };
            let projected = expected.extract(63, 0);
            assert_query(
                &solver,
                &model.value._eq(&projected).not(),
                SatResult::Unsat,
                "source body vs finite fold",
            );
            let fits = contract.bvsle(&signed_max);
            assert_query(
                &solver,
                &fits,
                SatResult::Sat,
                "nonempty Int/BV64 agreement domain",
            );
            assert_query(
                &solver,
                &fits.not(),
                SatResult::Sat,
                "overflow must remain excluded",
            );
            assert_query(
                &solver,
                &Bool::and(
                    &context,
                    &[&fits, &projected.sign_ext(64)._eq(&expected).not()],
                ),
                SatResult::Unsat,
                "Int/BV64 bridge",
            );
            assert_query(
                &solver,
                &Bool::and(&context, &[&fits, &expected._eq(&contract).not()]),
                if start == 0 {
                    SatResult::Unsat
                } else {
                    SatResult::Sat
                },
                "original sum postcondition",
            );
            if start == 1 && k == 1 {
                let cell = cells.select(&zero).as_bv().unwrap();
                solver.assert(&cell._eq(&word(1)));
                solver.assert(&threshold._eq(&zero));
                assert_eq!(solver.check(), SatResult::Sat);
                assert_query(
                    &solver,
                    &Bool::and(
                        &context,
                        &[
                            &model.value._eq(&zero),
                            &contract._eq(&word(1).sign_ext(64)),
                        ],
                    )
                    .not(),
                    SatResult::Unsat,
                    "concrete skip-first witness also exercised by the compiled harness",
                );
            }
        }
        check_compiled_py02_d05_cases(&ir, &atom.name, start);
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn check_compiled_py02_d05_cases(ir: &str, atom: &str, start: usize) {
    use std::{fmt::Write as _, fs, path::Path, process::Command};

    let values = [-1, 0, 1];
    let mut cases = Vec::new();
    for count in 1..=SOURCE_LAST_COUNT as usize {
        for encoded in 0..values.len().pow(count as u32) {
            let daily: Vec<_> = (0..count)
                .map(|i| values[encoded / values.len().pow(i as u32) % values.len()])
                .collect();
            for threshold in values {
                cases.push((daily.clone(), threshold));
            }
        }
    }
    cases.extend(OVERTIME_OVERFLOW.map(|(daily, threshold, _, _)| (daily.to_vec(), threshold)));
    let declaration = format!(
        "declare i64 @{}()",
        crate::translation_validation::CANCEL_POLL_INTRINSIC
    );
    assert_eq!(ir.matches(&declaration).count(), 1);
    let poll = declaration.replacen("declare", "define", 1) + " { ret i64 0 }";
    let mut harness = ir.replace(&declaration, &poll);
    for (i, (daily, _)) in cases.iter().enumerate() {
        let fields = daily.iter().map(|v| format!("i64 {v}")).collect::<Vec<_>>();
        writeln!(
            harness,
            "@a{i} = private constant [{} x i64] [{}], align 8",
            daily.len(),
            fields.join(", ")
        )
        .unwrap();
    }
    writeln!(harness, "define i32 @main() {{").unwrap();
    for (i, (daily, threshold)) in cases.iter().enumerate() {
        let count = daily.len();
        let suffix = &daily[start..];
        let (bits, _) = overtime_reference(suffix.len() as i64, *threshold, suffix).unwrap();
        writeln!(harness,
            "case{i}:\n  %got{i} = call i64 @{atom}({{ i64, ptr }} {{ i64 {count}, ptr @a{i} }}, i64 {count}, i64 {threshold})\n  %ok{i} = icmp eq i64 %got{i}, {}\n  br i1 %ok{i}, label %case{}, label %fail{i}\nfail{i}:\n  ret i32 {}",
            bits as i64, i + 1, i + 1).unwrap();
    }
    assert!(cases.len() < 256, "failure index must fit an exit code");
    writeln!(harness, "case{}:\n  ret i32 0\n}}", cases.len()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let ir_path = dir.path().join("comparison.ll");
    let object = dir.path().join("comparison.o");
    let executable = dir.path().join("comparison");
    fs::write(&ir_path, harness).unwrap();
    crate::codegen::compile_llvm_ir_to_object_recorded(&ir_path, &object).unwrap();
    let llvm = option_env!("LLVM_SYS_170_PREFIX").unwrap_or("/usr/lib/llvm-17");
    let lli = Path::new(llvm).join("bin/lli");
    check_process(
        Command::new(lli).arg("--force-interpreter").arg(&ir_path),
        "LLVM interpreter",
    );
    check_process(
        Command::new("cc").arg(&object).arg("-o").arg(&executable),
        "object link",
    );
    check_process(&mut Command::new(executable), "machine execution");
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn check_process(command: &mut std::process::Command, label: &str) {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{label}: {}\n{}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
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

#[test]
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn py02_d05_symbolic_all_path_llvm_ir_and_machine_comparison() {
    use super::check_function_with_frame_memory;
    use crate::translation_validation::{validate_single_atom_ir, Options, Outcome};

    let options = Options {
        timeout_ms: 10_000,
        resource_limit: 20_000_000,
    };
    let ports = py02_d05_ports();
    let mut compiled_irs = Vec::new();
    for (digest, source) in &ports {
        assert_eq!(sha256(source.as_bytes()), *digest);
        // Default CompositeV29 stays fail-closed on the original sum postcondition.
        let items = parse_module_checked(source).unwrap();
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("expected single pinned PY02-D05 atom");
        };
        let env = ModuleEnv::new();
        let hir = lower_atom_to_hir_with_env(atom, Some(&env));
        let ir = compile_to_module(&hir.emit_view(), &env, &[]).unwrap();
        assert!(
            validate_single_atom_ir(source, &ir, options, RefinedAdmission::CompositeV29).is_err(),
            "default CompositeV29 must still reject PY02-D05 sum postcondition"
        );
        // Opt-in CompositeV30 symbolically compares ALL LLVM IR paths within LOOP_BOUND.
        let ir_outcome =
            validate_single_atom_ir(source, &ir, options, RefinedAdmission::CompositeV30)
                .expect("CompositeV30 all-path LLVM IR comparison must not hit MAX_STATES");
        assert_eq!(
            ir_outcome,
            Outcome::EquivalentWithinProfile,
            "compiled LLVM IR must match source body across all paths within LOOP_BOUND"
        );
        compiled_irs.push((atom.name.clone(), ir));
    }

    // Cross-comparing fixed source against buggy LLVM IR must detect divergence.
    let cross_outcome = validate_single_atom_ir(
        &ports[0].1,
        &compiled_irs[1].1,
        options,
        RefinedAdmission::CompositeV30,
    )
    .expect("cross-comparison must complete within MAX_STATES");
    assert_eq!(
        cross_outcome,
        Outcome::Different,
        "fixed PY02-D05 source vs buggy LLVM IR must report Different"
    );

    // x86_64 machine-code symbolic all-path lifting succeeds without hitting
    // `OutsideProfile` or a path-expansion limit; direct source->object TV
    // stays fail-closed (`Equivalent` or solver-budget `Unknown`, never
    // silently downgraded to concrete-input checks).
    let mut config = Config::new();
    config.set_timeout_msec(30_000);
    let context = Context::new(&config);
    for (index, ((_, source), (atom_name, ir))) in ports.iter().zip(&compiled_irs).enumerate() {
        let mut models =
            encode_pure_i64_module(source, &context, true, RefinedAdmission::CompositeV30).unwrap();
        let model = models.pop().unwrap();
        let (address, bytes, targets) = super::tests::compiled_function_with_targets(ir, atom_name);
        let instructions = disassemble(&bytes, address).unwrap();
        let lifted = lift(
            &instructions,
            bytes.len() as u64,
            &model,
            &targets,
            &context,
        )
        .expect("x86_64 machine-TV lifter must lift all PY02-D05 paths within LOOP_BOUND");
        assert!(
            !lifted.paths.is_empty(),
            "PY02-D05 port {index} must lift at least one return path"
        );
        let (ir_returns, _) = unsafe {
            crate::translation_validation::encode_ir_function_for_comparison(
                ir.as_bytes(),
                atom_name,
                &model,
                false,
                &context,
            )
            .expect("LLVM IR comparison encoding must stay within MAX_STATES on bounded loops")
        };
        assert!(
            !ir_returns.is_empty(),
            "PY02-D05 port {index} must encode at least one LLVM IR return path"
        );
        let (machine_outcome, _, _) =
            check_function_with_frame_memory(&bytes, address, &model, &targets, &context);
        assert!(
            matches!(
                machine_outcome,
                FunctionOutcome::Equivalent | FunctionOutcome::Unknown
            ),
            "compiled x86_64 machine TV for PY02-D05 port {index} must be Equivalent or fail-closed Unknown, got {machine_outcome:?}"
        );
    }
}
