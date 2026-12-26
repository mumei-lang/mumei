use super::*;
use crate::machine_tv::check_function;
use crate::machine_tv::tests::compiled_function_with_targets;

fn scalar_source(parameters: usize) -> String {
    let parameters = (0..parameters)
        .map(|index| format!("p{index}: i64"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("atom helper({parameters}) -> i64 requires: true; ensures: true; body: {{ 0 }};")
}

fn source_model<'ctx>(source: &str, context: &'ctx Context) -> Option<PureI64Body<'ctx>> {
    encode_pure_i64_module(source, context, true, RefinedAdmission::CompositeV26)
        .ok()?
        .into_iter()
        .find(|model| model.function_name == "helper")
}

fn scalar_model<'ctx>(context: &'ctx Context, parameters: usize) -> PureI64Body<'ctx> {
    source_model(&scalar_source(parameters), context).unwrap()
}

/// Double-check `helper` with the Stage 3 boundary input built from
/// `source` (re-encoded in the boundary checker's own context).
fn check_with_boundary(
    bytes: &[u8],
    address: u64,
    source: &str,
    call_targets: &BTreeMap<u64, CallTarget>,
    tampers: Tampers<'_>,
) -> IndependentSemanticsReport {
    let context = Context::new(&Config::new());
    let model = source_model(source, &context).unwrap();
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let input = IndependentBoundaryInput {
        call_targets,
        model: &boundary_model,
    };
    let instructions = disassemble(bytes, address).unwrap();
    double_check_decoded(
        &instructions,
        bytes.len() as u64,
        Layout::of(&model),
        Some(&input),
        tampers,
    )
}

fn compiled(ir: &str) -> (u64, Vec<u8>) {
    let (address, bytes, _) = compiled_function_with_targets(ir, "helper");
    (address, bytes)
}

fn decoded(bytes: &[u8], address: u64) -> Vec<String> {
    disassemble(bytes, address)
        .unwrap()
        .into_iter()
        .map(|instruction| format!("{} {}", instruction.mnemonic, instruction.operands))
        .collect()
}

fn families(report: &IndependentSemanticsReport) -> BTreeSet<IndependentSemanticsFamily> {
    report
        .checked
        .iter()
        .map(|checked| checked.family)
        .collect()
}

const SCALAR: Layout = Layout {
    array: ArrayLayout::None,
    return_shape: ReturnShape::ScalarI64,
};

fn synthetic(assembly: &[&str]) -> (Vec<Instruction>, u64) {
    let instructions = assembly
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let (mnemonic, operands) = text.split_once(' ').unwrap_or((text, ""));
            Instruction {
                offset: 4 * index as u64,
                mnemonic: mnemonic.to_owned(),
                operands: operands.to_owned(),
            }
        })
        .collect::<Vec<_>>();
    let size = 4 * instructions.len() as u64;
    (instructions, size)
}

const COVERED_IR: [&str; 5] = [
    // Integer ALU, flags (cmp + cmov) and return.
    r#"
define i64 @helper(i64 %a, i64 %b, i64 %c) {
entry:
  %d = sub i64 %a, %b
  %x = xor i64 %d, %c
  %lt = icmp slt i64 %x, %c
  %r = select i1 %lt, i64 %x, i64 %b
  ret i64 %r
}
"#,
    // Shifts, including a variable count through %cl.
    r#"
define i64 @helper(i64 %a, i64 %b, i64 %c) {
entry:
  %s = shl i64 %a, 5
  %t = ashr i64 %s, %b
  %u = lshr i64 %t, 7
  ret i64 %u
}
"#,
    // Width conversion: truncate/extend and setcc.
    r#"
define i64 @helper(i64 %a, i64 %b) {
entry:
  %t = trunc i64 %a to i8
  %e = sext i8 %t to i64
  %lt = icmp ult i64 %e, %b
  %z = zext i1 %lt to i64
  ret i64 %z
}
"#,
    // Read-only SIB load.
    r#"
define i64 @helper(ptr %p, i64 %i) {
entry:
  %slot = getelementptr inbounds i64, ptr %p, i64 %i
  %v = load i64, ptr %slot, align 8
  ret i64 %v
}
"#,
    // Forward conditional branch on a test.
    r#"
define i64 @helper(i64 %a, i64 %b) {
entry:
  %z = icmp eq i64 %a, 0
  br i1 %z, label %zero, label %other
zero:
  ret i64 %b
other:
  %n = sub i64 %b, %a
  ret i64 %n
}
"#,
];

#[test]
fn array_backed_f64_window_model_supports_return_check() {
    let context = Context::new(&Config::new());
    let layout = Layout {
        array: ArrayLayout::Indexed { preceding: 1 },
        return_shape: ReturnShape::ScalarF64,
    };
    assert!(window_model(layout, &context).is_some());

    let source = "atom helper(x: f64) -> f64 requires: true; ensures: true; body: { x };";
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let (instructions, size) = synthetic(&["retq"]);
    let report = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "retq"),
        "{report:?}"
    );
}

#[test]
fn required_double_check_passes_on_llvm17_objects_for_covered_families() {
    let context = Context::new(&Config::new());
    let mut seen = BTreeSet::new();
    let source = scalar_source(3);
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    for ir in COVERED_IR {
        let (address, bytes) = compiled(ir);
        let model = scalar_model(&context, 3);
        let report =
            double_check_independent_semantics(&bytes, address, Some(&model), Some(&boundary));
        let listing = decoded(&bytes, address);
        assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
        assert!(report.unchecked.is_empty(), "{listing:?}: {report:?}");
        assert_eq!(report.status(), "checked_all", "{listing:?}");
        assert_eq!(report.checked.len(), listing.len(), "{listing:?}");
        assert_eq!(
            report.rejection(IndependentSemanticsMode::Required),
            None,
            "{listing:?}"
        );
        let (outcome, attached) = apply_independent_semantics(
            IndependentSemanticsMode::Required,
            FunctionOutcome::Equivalent,
            &bytes,
            address,
            Some(&model),
            Some(&boundary),
        );
        assert_eq!(outcome, FunctionOutcome::Equivalent, "{listing:?}");
        assert_eq!(attached.as_ref(), Some(&report));
        seen.extend(families(&report));
    }
    assert_eq!(
        seen,
        BTreeSet::from([
            IndependentSemanticsFamily::IntegerAlu,
            IndependentSemanticsFamily::Flags,
            IndependentSemanticsFamily::WidthConversion,
            IndependentSemanticsFamily::Shift,
            IndependentSemanticsFamily::ReadOnlySib,
            IndependentSemanticsFamily::Return,
        ])
    );
}

#[cfg(target_arch = "x86_64")]
#[test]
fn double_check_covers_every_stage1_replay_family_without_mismatch() {
    let layouts = [
        Layout {
            array: ArrayLayout::Indexed { preceding: 0 },
            return_shape: ReturnShape::ScalarI64,
        },
        SCALAR,
        SCALAR,
    ];
    let mut seen = BTreeSet::new();
    let mut checked = 0;
    for ((instructions, size), layout) in
        crate::machine_tv::cpu_differential::decode_semantics::decode_sections()
            .into_iter()
            .zip(layouts)
    {
        let report = double_check_decoded(&instructions, size, layout, None, Tampers::default());
        assert!(report.mismatches.is_empty(), "{:?}", report.mismatches);
        for unchecked in &report.unchecked {
            assert!(
                matches!(
                    unchecked.reason,
                    "flag_producer_outside_reference"
                        | "outside_covered_families"
                        | "boundary_model_unavailable"
                ),
                "{unchecked:?}"
            );
        }
        checked += report.checked.len();
        seen.extend(families(&report));
    }
    // Returns are Stage 3 boundary forms: without the real function model
    // they stay explicitly unchecked here and are checked by the object tests.
    assert_eq!(
        seen,
        BTreeSet::from([
            IndependentSemanticsFamily::IntegerAlu,
            IndependentSemanticsFamily::Flags,
            IndependentSemanticsFamily::WidthConversion,
            IndependentSemanticsFamily::Shift,
            IndependentSemanticsFamily::ReadOnlySib,
        ]),
    );
    assert!(checked >= 90, "checked {checked} of 107 replay records");
}

#[test]
fn tampered_lifted_register_is_rejected_as_mismatch_in_every_enabled_mode() {
    let (address, bytes) = compiled(COVERED_IR[0]);
    let instructions = disassemble(&bytes, address).unwrap();
    let target = instructions
        .iter()
        .find(|instruction| instruction.mnemonic == "xorq")
        .expect("xorq in the ALU fixture")
        .offset;
    let tamper = move |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.offset == target {
            let register = &mut state.registers[0];
            *register = register.bvxor(&BV::from_u64(register.get_ctx(), 1, 64));
            for register in state.registers.iter_mut().skip(1) {
                *register = register.bvxor(&BV::from_u64(register.get_ctx(), 1, 64));
            }
        }
    };
    let report = double_check_decoded(
        &instructions,
        bytes.len() as u64,
        SCALAR,
        None,
        Tampers {
            window: Some(&tamper),
            boundary: None,
            boundary_before: None,
        },
    );
    let [mismatch] = report.mismatches.as_slice() else {
        panic!("expected one mismatch: {report:?}");
    };
    assert_eq!(mismatch.offset, target);
    assert_eq!(mismatch.family, IndependentSemanticsFamily::IntegerAlu);
    assert!(
        mismatch
            .observables
            .iter()
            .any(|observable| observable.starts_with("register %")),
        "{mismatch:?}"
    );
    assert_eq!(report.status(), "mismatch_rejected");
    for mode in [
        IndependentSemanticsMode::Advisory,
        IndependentSemanticsMode::Required,
    ] {
        assert_eq!(report.rejection(mode), Some(INDEPENDENT_SEMANTICS_MISMATCH));
    }
    assert_eq!(report.rejection(IndependentSemanticsMode::Disabled), None);
}

#[test]
fn tampered_lifted_flags_and_branch_conditions_are_rejected() {
    let (address, bytes) = compiled(COVERED_IR[0]);
    let instructions = disassemble(&bytes, address).unwrap();
    let flip_flags = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic.starts_with("cmp") {
            if let FlagState::Compare { left, right, .. } = &mut state.flags {
                std::mem::swap(left, right);
            }
        }
    };
    let report = double_check_decoded(
        &instructions,
        bytes.len() as u64,
        SCALAR,
        None,
        Tampers {
            window: Some(&flip_flags),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic.starts_with("cmp")
                && mismatch.observables == ["flags"]),
        "{report:?}"
    );

    let (address, bytes) = compiled(COVERED_IR[4]);
    let instructions = disassemble(&bytes, address).unwrap();
    let invert = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic.starts_with('j') {
            for condition in &mut state.path_conditions {
                *condition = condition.not();
            }
        }
    };
    let report = double_check_decoded(
        &instructions,
        bytes.len() as u64,
        SCALAR,
        None,
        Tampers {
            window: Some(&invert),
            boundary: None,
            boundary_before: None,
        },
    );
    let [mismatch] = report.mismatches.as_slice() else {
        panic!("expected one branch mismatch: {report:?}");
    };
    assert_eq!(mismatch.family, IndependentSemanticsFamily::Flags);
    assert!(mismatch.mnemonic.starts_with('j'), "{mismatch:?}");
    assert!(
        mismatch
            .observables
            .iter()
            .all(|observable| observable.starts_with("path_condition")),
        "{mismatch:?}"
    );
}

#[test]
fn unchecked_instructions_fail_closed_only_in_required_mode() {
    let (address, bytes, targets) = compiled_function_with_targets(
        r#"
define i64 @helper(i64 %a, i64 %b) {
entry:
  %s = add i64 %a, %b
  %q = udiv i64 %s, %b
  ret i64 %q
}
"#,
        "helper",
    );
    let source = scalar_source(2);
    let context = Context::new(&Config::new());
    let model = scalar_model(&context, 2);
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let boundary = IndependentBoundaryInput {
        call_targets: &targets,
        model: &boundary_model,
    };
    let report = double_check_independent_semantics(&bytes, address, Some(&model), Some(&boundary));
    let listing = decoded(&bytes, address);
    assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "divq"
                && unchecked.reason == "lifter_rejected_function"),
        "{listing:?}: {report:?}"
    );
    // Machine-TV's lifter rejects the division because the unconstrained
    // divisor cannot be proved nonzero, so the return boundary cannot be
    // re-derived and is reported rather than skipped.
    assert!(
        report.unchecked.iter().all(|unchecked| matches!(
            unchecked.reason,
            "outside_covered_families"
                | "flag_producer_outside_reference"
                | "lifter_rejected_function"
        )),
        "{listing:?}: {report:?}"
    );
    assert_eq!(report.status(), "checked_partial");
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        Some(INDEPENDENT_SEMANTICS_UNCHECKED)
    );
    assert_eq!(report.rejection(IndependentSemanticsMode::Advisory), None);
    let required = apply_independent_semantics(
        IndependentSemanticsMode::Required,
        FunctionOutcome::Equivalent,
        &bytes,
        address,
        Some(&model),
        Some(&boundary),
    );
    assert_eq!(
        required.0,
        FunctionOutcome::OutsideProfile(INDEPENDENT_SEMANTICS_UNCHECKED)
    );
    let advisory = apply_independent_semantics(
        IndependentSemanticsMode::Advisory,
        FunctionOutcome::Equivalent,
        &bytes,
        address,
        Some(&model),
        Some(&boundary),
    );
    assert_eq!(advisory.0, FunctionOutcome::Equivalent);
    assert_eq!(advisory.1.unwrap().unchecked, report.unchecked);
}

#[test]
fn boundary_forms_without_a_boundary_input_fail_closed_in_required_mode() {
    let (source, ir) = STAGE3_IR[1];
    let (address, bytes, _) = compiled_function_with_targets(ir, "helper");
    let context = Context::new(&Config::new());
    let model = source_model(source, &context).unwrap();
    let report = double_check_independent_semantics(&bytes, address, Some(&model), None);
    let listing = decoded(&bytes, address);
    let unchecked = report
        .unchecked
        .iter()
        .map(|unchecked| (unchecked.mnemonic.as_str(), unchecked.reason))
        .collect::<Vec<_>>();
    assert_eq!(
        unchecked,
        [
            ("pushq", "boundary_model_unavailable"),
            ("callq", "boundary_model_unavailable"),
            ("popq", "boundary_model_unavailable"),
            ("retq", "boundary_model_unavailable"),
        ],
        "{listing:?}"
    );
    assert!(report.mismatches.is_empty());
    assert_eq!(
        apply_independent_semantics(
            IndependentSemanticsMode::Required,
            FunctionOutcome::Equivalent,
            &bytes,
            address,
            Some(&model),
            None,
        )
        .0,
        FunctionOutcome::OutsideProfile(INDEPENDENT_SEMANTICS_UNCHECKED)
    );
}

#[test]
fn store_frame_and_uncovered_forms_report_explicit_reasons() {
    let (instructions, size) = synthetic(&[
        "movq %rax, (%rdi)",
        "addq %rax, 8(%rdi)",
        "movl %eax, (%rdi)",
        "movq %rax, -8(%rbp)",
        "movq 8(%rsp,%rdi,8), %rax",
        "movl 8(%rsp), %eax",
        "movl %eax, -8(%rsp)",
        "addq 8(%rsp), %rax",
        "movl (%rdi), %eax",
        "movslq 8(%rdi), %rax",
        "movzbl (%rdi,%rsi), %eax",
        "movq -8(%rdi), %rax",
        "movq 4(%rdi), %rax",
        "leal (%rdi,%rsi), %eax",
        "leaq (%rdi,%rsi,3), %rax",
        "callq *%rax",
        "pushq 8(%rsp)",
        "pushq %eax",
        "addq %rax, %rsp",
        "sete %al",
        "addw %si, %di",
        "jmpq *%rax",
        "leaq 16(%rdi,%rsi,8), %rax",
        "retq",
    ]);
    let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
    let reasons = report
        .unchecked
        .iter()
        .map(|unchecked| (unchecked.mnemonic.as_str(), unchecked.reason))
        .collect::<Vec<_>>();
    assert_eq!(
        reasons,
        [
            ("movq", "store_lift_prohibited"),
            ("addq", "store_lift_prohibited"),
            ("movl", "store_lift_prohibited"),
            ("movq", "frame_memory_outside_reference"),
            ("movq", "indexed_frame_outside_reference"),
            ("movl", "frame_load_width_outside_reference"),
            ("movl", "frame_store_width_outside_reference"),
            ("addq", "frame_memory_operand_outside_reference"),
            ("movl", "mixed_width_load_outside_reference"),
            ("movslq", "mixed_width_load_outside_reference"),
            ("movzbl", "mixed_width_load_outside_reference"),
            ("movq", "negative_displacement_outside_reference"),
            ("movq", "misaligned_displacement_outside_reference"),
            ("leal", "operand_width_outside_reference"),
            ("leaq", "unsupported_operand"),
            ("callq", "indirect_call_outside_reference"),
            ("pushq", "frame_memory_outside_reference"),
            ("pushq", "operand_width_outside_reference"),
            ("addq", "stack_pointer_outside_reference"),
            ("sete", "flag_producer_outside_reference"),
            ("addw", "outside_covered_families"),
            ("jmpq", "indirect_jump_outside_reference"),
            ("retq", "boundary_model_unavailable"),
        ]
    );
    let [checked] = report.checked.as_slice() else {
        panic!("expected only the SIB address to check: {report:?}");
    };
    assert_eq!(checked.family, IndependentSemanticsFamily::SibAddress);
    let without_scalar_return = double_check_decoded(
        &instructions[23..],
        size,
        Layout {
            array: ArrayLayout::None,
            return_shape: ReturnShape::Unsupported,
        },
        None,
        Tampers::default(),
    );
    assert_eq!(
        without_scalar_return.unchecked[0].reason,
        "return_shape_outside_reference"
    );
    assert_eq!(
        without_scalar_return.rejection(IndependentSemanticsMode::Required),
        Some(INDEPENDENT_SEMANTICS_UNCHECKED)
    );
}

#[test]
fn flag_consumers_after_a_join_or_non_reference_producer_are_unchecked() {
    let (instructions, size) = synthetic(&[
        "cmpq %rsi, %rdi",
        "je 4",
        "movq %rdi, %rax",
        "setl %al",
        "addq %rsi, %rdi",
        "setb %cl",
        "retq",
    ]);
    let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
    let unchecked = report
        .unchecked
        .iter()
        .map(|unchecked| (unchecked.mnemonic.as_str(), unchecked.reason))
        .collect::<Vec<_>>();
    assert_eq!(
        unchecked,
        [
            ("setl", "flag_producer_outside_reference"),
            ("retq", "boundary_model_unavailable"),
        ]
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "setb"),
        "add must now be a reference flag producer: {report:?}"
    );
}

#[test]
fn disabled_mode_returns_every_outcome_unchanged_without_running() {
    let (address, bytes) = compiled(COVERED_IR[0]);
    for outcome in [
        FunctionOutcome::Equivalent,
        FunctionOutcome::Different,
        FunctionOutcome::Unknown,
        FunctionOutcome::OutsideProfile("unsupported_instruction"),
    ] {
        assert_eq!(
            apply_independent_semantics(
                IndependentSemanticsMode::Disabled,
                outcome,
                &bytes,
                address,
                None,
                None,
            ),
            (outcome, None)
        );
    }
    // A boundary input does not make the disabled mode run anything.
    let (source, ir) = STAGE3_IR[1];
    let (call_address, call_bytes, targets) = compiled_function_with_targets(ir, "helper");
    let context = Context::new(&Config::new());
    let model = source_model(source, &context).unwrap();
    let boundary_model = independent_boundary_model(|_| -> Option<PureI64Body<'_>> {
        panic!("the disabled mode must not lift the function")
    });
    let boundary = IndependentBoundaryInput {
        call_targets: &targets,
        model: &boundary_model,
    };
    assert_eq!(
        apply_independent_semantics(
            IndependentSemanticsMode::Disabled,
            FunctionOutcome::Equivalent,
            &call_bytes,
            call_address,
            Some(&model),
            Some(&boundary),
        ),
        (FunctionOutcome::Equivalent, None)
    );
    assert_eq!(
        IndependentSemanticsMode::default(),
        IndependentSemanticsMode::Disabled
    );
    // Enabled modes never upgrade or soften a non-equivalent verdict.
    for outcome in [
        FunctionOutcome::Different,
        FunctionOutcome::Unknown,
        FunctionOutcome::OutsideProfile("unsupported_instruction"),
    ] {
        let (after, report) = apply_independent_semantics(
            IndependentSemanticsMode::Required,
            outcome,
            &bytes,
            address,
            None,
            None,
        );
        assert_eq!(after, outcome);
        assert!(report.is_some());
    }
}

const CALL_SOURCE: &str = "atom callee(x: i64) -> i64 requires: true; ensures: true; body: { x };\natom helper(a: i64, b: i64) -> i64 requires: true; ensures: true; body: { callee(a) + b };";
const CALL_ONE_SOURCE: &str = "atom callee(x: i64) -> i64 requires: true; ensures: true; body: { x };\natom helper(a: i64) -> i64 requires: true; ensures: true; body: { callee(a) + 1 };";
const ARRAY_SOURCE: &str = "atom helper(k: i64, parts: [i64], i: i64) -> i64 requires: len(parts) >= 4 && 0 <= i && i < len(parts); ensures: true; body: { parts[i] };";
const STACK_ARGUMENT_SOURCE: &str = "atom seven(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64) -> i64 requires: true; ensures: true; body: { a + b + c + d + e + f + g };\natom helper(a: i64) -> i64 requires: true; ensures: true; body: { seven(a, 2, 3, 4, 5, 6, 7) };";
const CALL_THEN_SLOT_SOURCE: &str = "atom callee(x: i64) -> i64 requires: true; ensures: true; body: { x };\natom helper(a: i64, b: i64) -> i64 requires: true; ensures: true; body: { callee(a); b };";

const STAGE3_IR: [(&str, &str); 7] = [
    (
        "atom helper(a: i64) -> i64 requires: true; ensures: true; body: { a };",
        r#"
define i64 @helper(i64 %a) {
entry:
  %p = alloca i64, align 8
  store volatile i64 %a, ptr %p, align 8
  %v = load volatile i64, ptr %p, align 8
  ret i64 %v
}
"#,
    ),
    (
        CALL_SOURCE,
        r#"
declare i64 @callee(i64)
define i64 @helper(i64 %a, i64 %b) {
entry:
  %r = call i64 @callee(i64 %a)
  %s = add i64 %r, %b
  ret i64 %s
}
"#,
    ),
    (
        CALL_ONE_SOURCE,
        r#"
declare i64 @callee(i64)
define i64 @helper(i64 %a) {
entry:
  %r = call i64 @callee(i64 %a)
  %s = add i64 %r, 1
  ret i64 %s
}
"#,
    ),
    (
        CALL_THEN_SLOT_SOURCE,
        r#"
declare i64 @callee(i64)
define i64 @helper(i64 %a, i64 %b) {
entry:
  %buf = alloca [4 x i64], align 16
  %p1 = getelementptr inbounds [4 x i64], ptr %buf, i64 0, i64 1
  store volatile i64 %b, ptr %p1, align 8
  %r = call i64 @callee(i64 %a)
  %v = load volatile i64, ptr %p1, align 8
  ret i64 %v
}
"#,
    ),
    (
        ARRAY_SOURCE,
        r#"
define i64 @helper(i64 %k, i64 %n, ptr %p, i64 %i) {
entry:
  %slot = getelementptr inbounds i64, ptr %p, i64 %i
  %v = load i64, ptr %slot, align 8
  ret i64 %v
}
"#,
    ),
    (
        "atom helper(a: i64, b: i64) -> i64 requires: true; ensures: true; body: { a + b * 8 + 24 };",
        r#"
define i64 @helper(i64 %a, i64 %b) {
entry:
  %s = shl i64 %b, 3
  %t = add i64 %a, %s
  %u = add i64 %t, 24
  ret i64 %u
}
"#,
    ),
    (
        STACK_ARGUMENT_SOURCE,
        r#"
declare i64 @seven(i64, i64, i64, i64, i64, i64, i64)
define i64 @helper(i64 %a) {
entry:
  %r = call i64 @seven(i64 %a, i64 2, i64 3, i64 4, i64 5, i64 6, i64 7)
  ret i64 %r
}
"#,
    ),
];

/// Pins a tamper closure to the single-context signature the boundary
/// checker passes it.
fn boundary_tamper<F>(tamper: F) -> F
where
    F: for<'ctx> Fn(&Instruction, &MachineState<'ctx>, &mut MachineState<'ctx>),
{
    tamper
}

fn flip<'ctx>(value: &BV<'ctx>) -> BV<'ctx> {
    value.bvxor(&BV::from_u64(value.get_ctx(), 1, value.get_size()))
}

#[test]
fn stage3_frame_call_and_return_forms_pass_advisory_and_required_on_llvm17_objects() {
    let mut seen = BTreeSet::new();
    let mut mnemonics = BTreeSet::new();
    for (source, ir) in STAGE3_IR {
        let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
        let listing = decoded(&bytes, address);
        let context = Context::new(&Config::new());
        let model = source_model(source, &context).unwrap();
        let machine_tv = check_function(&bytes, address, &model, &targets, &context);
        assert_eq!(machine_tv, FunctionOutcome::Equivalent, "{listing:?}");
        let boundary_model = independent_boundary_model(|context| source_model(source, context));
        let boundary = IndependentBoundaryInput {
            call_targets: &targets,
            model: &boundary_model,
        };
        let report =
            double_check_independent_semantics(&bytes, address, Some(&model), Some(&boundary));
        assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
        assert!(report.unchecked.is_empty(), "{listing:?}: {report:?}");
        assert_eq!(report.checked.len(), listing.len(), "{listing:?}");
        assert_eq!(report.status(), "checked_all");
        for mode in [
            IndependentSemanticsMode::Advisory,
            IndependentSemanticsMode::Required,
        ] {
            let (outcome, attached) = apply_independent_semantics(
                mode,
                machine_tv,
                &bytes,
                address,
                Some(&model),
                Some(&boundary),
            );
            assert_eq!(outcome, FunctionOutcome::Equivalent, "{mode:?} {listing:?}");
            assert_eq!(attached.as_ref(), Some(&report));
        }
        seen.extend(families(&report));
        mnemonics.extend(listing.iter().map(|line| {
            line.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned()
        }));
        if listing.iter().any(|line| line.contains("(%rsp)")) {
            assert!(
                report
                    .checked
                    .iter()
                    .any(|checked| checked.family == IndependentSemanticsFamily::Frame),
                "{listing:?}"
            );
        }
    }
    for family in [
        IndependentSemanticsFamily::Frame,
        IndependentSemanticsFamily::CallBoundary,
        IndependentSemanticsFamily::Return,
        IndependentSemanticsFamily::SibAddress,
        IndependentSemanticsFamily::ReadOnlySib,
    ] {
        assert!(seen.contains(&family), "{family:?} not covered: {seen:?}");
    }
    for mnemonic in ["pushq", "popq", "callq", "subq", "leaq", "retq"] {
        assert!(mnemonics.contains(mnemonic), "{mnemonic} not exercised");
    }
}

#[test]
fn tampered_boundary_states_are_rejected_as_mismatches_in_every_enabled_mode() {
    type Case<'a> = (
        usize,
        &'static str,
        IndependentSemanticsFamily,
        &'static str,
        boundary::BoundaryTamper<'a>,
    );
    let push_slot = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "pushq" {
            if let Some((_, value)) = after.stack.last_mut() {
                *value = flip(value);
            }
        }
    });
    // The word a callee may have overwritten must stay unknown after the
    // caller pops it.
    let pop_released_argument = &boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "popq" && !before.outgoing_cleanup_slots.is_empty() {
            after.registers[1] = BV::from_u64(after.registers[1].get_ctx(), 7, 64);
        }
    });
    let pop_register = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "popq" {
            after.registers[3] = flip(&after.registers[3]);
        }
    });
    let call_callee_saved = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            after.registers[3] = flip(&after.registers[3]);
        }
    });
    let call_result = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            after.registers[0] = flip(&after.registers[0]);
        }
    });
    let call_rsp = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            let rsp = &after.registers[RSP];
            after.registers[RSP] = rsp.bvsub(&BV::from_u64(rsp.get_ctx(), 8, 64));
        }
    });
    let call_keeps_volatile = &boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "callq" {
            after.registers[2] = before.registers[2].clone();
            after.xmm_registers[0] = before.xmm_registers[0].clone();
        }
    });
    let call_drops_local_slot = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            assert!(!after.stack.is_empty());
            after.stack.clear();
        }
    });
    let call_retains_argument = &boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "callq" {
            after.registers[RDI] = before.registers[RDI].clone();
        }
    });
    let call_keeps_flags = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            after.flags = FlagState::Result {
                value: after.registers[0].clone(),
                width: 64,
            };
        }
    });
    let call_writes_caller_memory = &boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "callq" {
            after.input_memory = after
                .input_memory
                .store(&before.registers[RDI], &before.registers[RSI]);
        }
    });
    let call_invents_slot = &boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "callq" {
            after
                .stack
                .push((before.rsp_offset - 64, after.registers[0].clone()));
        }
    });
    let return_callee_saved = &boundary_tamper(|instruction, _, state| {
        if instruction.mnemonic == "retq" {
            state.registers[3] = flip(&state.registers[3]);
        }
    });
    let red_zone_store = &boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "movq" && instruction.operands.ends_with("(%rsp)") {
            after.frame_memory = before.frame_memory.clone();
        }
    });
    let red_zone_load = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands.starts_with('-') {
            after.registers[0] = flip(&after.registers[0]);
        }
    });
    let adjust_flags = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "subq" {
            after.flags = FlagState::Unknown;
        }
    });
    let adjust_offset = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "addq" && instruction.operands.ends_with("%rsp") {
            after.rsp_offset += 8;
        }
    });
    let frame_slot = &boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands.ends_with("(%rsp)") {
            for (_, value) in &mut after.stack {
                *value = flip(value);
            }
        }
    });
    let cases: [Case<'_>; 19] = [
        (
            1,
            "pushq",
            IndependentSemanticsFamily::Frame,
            "stack slot",
            push_slot,
        ),
        (
            1,
            "popq",
            IndependentSemanticsFamily::Frame,
            "register %rbx",
            pop_register,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "callee_saved %rbx",
            call_callee_saved,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "call result %rax",
            call_result,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "stack_pointer",
            call_rsp,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "register %rdx retained across call",
            call_keeps_volatile,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "register %xmm0 retained across call",
            call_keeps_volatile,
        ),
        (
            3,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "stack slot",
            call_drops_local_slot,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "register %rdi retained across call",
            call_retains_argument,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "flags",
            call_keeps_flags,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "input_memory",
            call_writes_caller_memory,
        ),
        (
            1,
            "callq",
            IndependentSemanticsFamily::CallBoundary,
            "stack slot",
            call_invents_slot,
        ),
        (
            1,
            "retq",
            IndependentSemanticsFamily::Return,
            "callee_saved %rbx",
            return_callee_saved,
        ),
        (
            0,
            "movq",
            IndependentSemanticsFamily::Frame,
            "red_zone_frame_memory",
            red_zone_store,
        ),
        (
            0,
            "movq",
            IndependentSemanticsFamily::Frame,
            "register %rax",
            red_zone_load,
        ),
        (
            3,
            "subq",
            IndependentSemanticsFamily::Frame,
            "flags",
            adjust_flags,
        ),
        (
            6,
            "popq",
            IndependentSemanticsFamily::Frame,
            "register %rcx",
            pop_released_argument,
        ),
        (
            3,
            "addq",
            IndependentSemanticsFamily::Frame,
            "rsp_offset",
            adjust_offset,
        ),
        (
            3,
            "movq",
            IndependentSemanticsFamily::Frame,
            "stack slot",
            frame_slot,
        ),
    ];
    for (fixture, mnemonic, family, label, tamper) in cases {
        let (source, ir) = STAGE3_IR[fixture];
        let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
        let report = check_with_boundary(
            &bytes,
            address,
            source,
            &targets,
            Tampers {
                window: None,
                boundary: Some(tamper),
                boundary_before: None,
            },
        );
        assert!(
            report
                .mismatches
                .iter()
                .any(|mismatch| mismatch.mnemonic == mnemonic
                    && mismatch.family == family
                    && mismatch
                        .observables
                        .iter()
                        .any(|observable| observable.starts_with(label))),
            "{fixture} {mnemonic} {label}: {report:?}"
        );
        assert_eq!(report.status(), "mismatch_rejected");
        for mode in [
            IndependentSemanticsMode::Advisory,
            IndependentSemanticsMode::Required,
        ] {
            assert_eq!(report.rejection(mode), Some(INDEPENDENT_SEMANTICS_MISMATCH));
        }
    }
}

#[test]
fn direct_call_checks_integer_register_and_stack_argument_bindings() {
    let swap = |instruction: &Instruction, before: &mut MachineState<'_>| {
        if instruction.mnemonic == "callq" {
            before.registers.swap(RDI, RSI);
        }
    };
    let stack_word = |instruction: &Instruction, before: &mut MachineState<'_>| {
        if instruction.mnemonic == "callq" {
            let (_, value) = before
                .stack
                .iter_mut()
                .find(|(offset, _)| *offset == before.rsp_offset)
                .expect("first outgoing stack argument");
            *value = flip(value);
        }
    };
    let fixtures: [(usize, super::Tamper<'_>, &str); 2] = [
        (1, &swap, "call argument 1 (%rdi)"),
        (6, &stack_word, "call argument 7 (stack slot "),
    ];
    for (fixture, tamper, label) in fixtures {
        let (source, ir) = STAGE3_IR[fixture];
        let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
        let good = check_with_boundary(&bytes, address, source, &targets, Tampers::default());
        assert_eq!(good.status(), "checked_all", "{good:?}");
        assert!(good.checked.iter().any(|entry| entry.mnemonic == "callq"));
        let bad = check_with_boundary(
            &bytes,
            address,
            source,
            &targets,
            Tampers {
                boundary_before: Some(tamper),
                ..Tampers::default()
            },
        );
        assert!(
            bad.mismatches.iter().any(|entry| entry.mnemonic == "callq"
                && entry
                    .observables
                    .iter()
                    .any(|actual| actual.starts_with(label))),
            "{bad:?}"
        );
        assert_eq!(
            bad.rejection(IndependentSemanticsMode::Required),
            Some(INDEPENDENT_SEMANTICS_MISMATCH)
        );
    }
}

#[test]
fn direct_integer_call_checks_arity_edges_even_with_an_unused_result() {
    let result = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            after.registers[0] = flip(&after.registers[0]);
        }
    });
    let tautology = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "callq" {
            let obligation = after.call_state.argument_obligations.last_mut().unwrap();
            let wrong_value = BV::from_u64(obligation.get_ctx(), 99, 64);
            *obligation = wrong_value._eq(&wrong_value);
        }
    });
    let second_spill = |instruction: &Instruction, before: &mut MachineState<'_>| {
        if instruction.mnemonic == "callq" {
            let second_slot = before.rsp_offset + 8;
            let (_, value) = before
                .stack
                .iter_mut()
                .find(|(offset, _)| *offset == second_slot)
                .unwrap();
            *value = flip(value);
        }
    };
    let cleanup = boundary_tamper(|instruction, before, after| {
        if instruction.mnemonic == "callq" {
            after
                .outgoing_cleanup_slots
                .remove(&(before.rsp_offset + 8));
        }
    });
    for count in [0, 6, 8] {
        let params = (1..=count)
            .map(|index| format!("a{index}: i64"))
            .collect::<Vec<_>>()
            .join(", ");
        let literal_args = (1..=count)
            .map(|index| index.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let ir_params = vec!["i64"; count].join(", ");
        let ir_args = (1..=count)
            .map(|index| format!("i64 {index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            "atom callee({params}) -> i64 requires: true; ensures: true; body: {{ 0 }};
atom helper() -> i64 requires: true; ensures: true; body: {{ callee({literal_args}); 42 }};"
        );
        let ir = format!(
            "declare i64 @callee({ir_params})
define i64 @helper() {{
  notail call i64 @callee({ir_args})
  ret i64 42
}}"
        );
        let (address, bytes, targets) = compiled_function_with_targets(&ir, "helper");
        let report = |tampers| check_with_boundary(&bytes, address, &source, &targets, tampers);
        let good = report(Tampers::default());
        assert_eq!(good.status(), "checked_all", "{count}: {good:?}");
        assert!(good.checked.iter().any(|entry| entry.mnemonic == "callq"));
        let mut cases = vec![(
            Tampers {
                boundary: Some(&result),
                ..Tampers::default()
            },
            "call result %rax",
        )];
        if count == 6 {
            cases.push((
                Tampers {
                    boundary: Some(&tautology),
                    ..Tampers::default()
                },
                "call argument 6 (%r9)",
            ));
        }
        if count == 8 {
            cases.push((
                Tampers {
                    boundary_before: Some(&second_spill),
                    ..Tampers::default()
                },
                "call argument 8 (stack slot ",
            ));
            cases.push((
                Tampers {
                    boundary: Some(&cleanup),
                    ..Tampers::default()
                },
                "outgoing stack cleanup",
            ));
        }
        for (tampers, label) in cases {
            let bad = report(tampers);
            assert!(
                bad.mismatches.iter().any(|entry| entry.mnemonic == "callq"
                    && entry
                        .observables
                        .iter()
                        .any(|actual| actual.starts_with(label))),
                "{count} {label}: {bad:?}"
            );
        }
    }
}

#[test]
fn direct_call_on_branch_excluded_by_requires_still_checks_bindings() {
    let ir = r#"
declare i64 @callee(i64)
define i64 @helper(i64 %x) {
entry:
  %take = icmp sgt i64 %x, 5
  br i1 %take, label %call, label %skip
call:
  %result = notail call i64 @callee(i64 %x)
  ret i64 %result
skip:
  ret i64 0
}
"#;
    let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
    for requires in ["true", "x <= 5"] {
        let source = format!("atom callee(x: i64) -> i64 requires: true; ensures: true; body: {{ x }};
atom helper(x: i64) -> i64 requires: {requires}; ensures: true; body: {{ if x > 5 {{ callee(x) }} else {{ 0 }} }};");
        let context = Context::new(&Config::new());
        let model = source_model(&source, &context).unwrap();
        assert_eq!(
            check_function(&bytes, address, &model, &targets, &context),
            FunctionOutcome::Equivalent,
            "{requires}"
        );
        let good = check_with_boundary(&bytes, address, &source, &targets, Tampers::default());
        assert_eq!(good.status(), "checked_all", "{requires}: {good:?}");
        assert!(good.checked.iter().any(|entry| entry.mnemonic == "callq"));
        assert_eq!(good.rejection(IndependentSemanticsMode::Required), None);
        let result = boundary_tamper(|instruction, _, after| {
            if instruction.mnemonic == "callq" {
                after.registers[0] = flip(&after.registers[0]);
            }
        });
        let bad = check_with_boundary(
            &bytes,
            address,
            &source,
            &targets,
            Tampers {
                boundary: Some(&result),
                ..Tampers::default()
            },
        );
        assert!(
            bad.mismatches.iter().any(|entry| entry.mnemonic == "callq"
                && entry
                    .observables
                    .iter()
                    .any(|label| label == "call result %rax")),
            "{requires}: {bad:?}"
        );
        assert_eq!(
            bad.rejection(IndependentSemanticsMode::Required),
            Some(INDEPENDENT_SEMANTICS_MISMATCH)
        );
    }
}

#[test]
fn direct_call_forwards_an_incoming_integer_stack_qword() {
    let source = "
atom callee(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64) -> i64
    requires: true; ensures: true; body: { g };
atom helper(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64) -> i64
    requires: true; ensures: true; body: { callee(a, b, c, d, e, f, g) };";
    let ir = r#"
declare i64 @callee(i64, i64, i64, i64, i64, i64, i64)
define i64 @helper(i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i64 %f, i64 %g) {
  %result = notail call i64 @callee(i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i64 %f, i64 %g)
  ret i64 %result
}
"#;
    let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
    let report = check_with_boundary(&bytes, address, source, &targets, Tampers::default());
    assert_eq!(report.status(), "checked_all", "{report:?}");
    assert!(report.checked.iter().any(|entry| entry.mnemonic == "callq"));
    assert!(
        report
            .checked
            .iter()
            .any(|entry| entry.family == IndependentSemanticsFamily::Frame
                && entry.mnemonic == "movq"
                && entry.operands.contains("(%rsp),")),
        "{report:?}"
    );
}

#[test]
fn direct_call_reports_sse_and_sret_as_unchecked() {
    let sse_source = "atom callee(x: f64) -> f64 requires: true; ensures: true; body: { x };
atom helper(x: f64) -> f64 requires: true; ensures: true; body: { callee(x) };";
    let sse_ir = r#"
declare double @callee(double)
define double @helper(double %x) {
  %r = notail call double @callee(double %x)
  ret double %r
}
"#;
    let sret_source = "
struct Four { a: i64, b: i64, c: i64, d: i64 }
atom callee(x: i64) -> Four requires: true; ensures: true; body: { Four { a: x, b: 0, c: 0, d: 0 } };
atom helper(x: i64) -> i64 requires: true; ensures: true; body: { callee(x).a };";
    let sret_ir = r#"
%Four = type { i64, i64, i64, i64 }
declare void @callee(ptr sret(%Four), i64)
define i64 @helper(i64 %x) {
  %slot = alloca %Four, align 8
  call void @callee(ptr sret(%Four) %slot, i64 %x)
  %r = load i64, ptr %slot, align 8
  ret i64 %r
}
"#;
    for (source, ir, reason) in [
        (sse_source, sse_ir, "sse_call_outside_reference"),
        (sret_source, sret_ir, "sret_call_outside_reference"),
    ] {
        let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
        let report = check_with_boundary(&bytes, address, source, &targets, Tampers::default());
        assert!(report.mismatches.is_empty(), "{report:?}");
        assert!(
            report
                .unchecked
                .iter()
                .any(|entry| entry.mnemonic == "callq" && entry.reason == reason),
            "{report:?}"
        );
        assert!(!report.checked.iter().any(|entry| entry.mnemonic == "callq"));
        assert_eq!(
            report.rejection(IndependentSemanticsMode::Required),
            Some(INDEPENDENT_SEMANTICS_UNCHECKED)
        );
    }
}

#[test]
fn indirect_call_and_unsupported_stack_addressing_stay_unchecked() {
    for (assembly, reason) in [
        ("callq *%rax", "indirect_call_outside_reference"),
        (
            "movq 8(%rsp,%rcx,8), %rax",
            "indexed_frame_outside_reference",
        ),
        ("movq 8(%rbp), %rax", "frame_memory_outside_reference"),
    ] {
        let report =
            synthetic_boundary_report(&scalar_source(7), &[assembly, "retq"], Tampers::default());
        assert!(
            report
                .unchecked
                .iter()
                .any(|entry| entry.offset == 0 && entry.reason == reason),
            "{assembly}: {report:?}"
        );
    }
}

#[test]
fn store_lifting_stays_prohibited_and_py02_d05_shaped_loops_stay_non_accepted() {
    let (address, bytes, targets) = compiled_function_with_targets(
        r#"
define i64 @helper(ptr %p, i64 %v) {
entry:
  store i64 %v, ptr %p, align 8
  ret i64 %v
}
"#,
        "helper",
    );
    let listing = decoded(&bytes, address);
    let source = scalar_source(2);
    let context = Context::new(&Config::new());
    let model = scalar_model(&context, 2);
    let machine_tv = check_function(&bytes, address, &model, &targets, &context);
    assert_ne!(machine_tv, FunctionOutcome::Equivalent, "{listing:?}");
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let boundary = IndependentBoundaryInput {
        call_targets: &targets,
        model: &boundary_model,
    };
    let report = double_check_independent_semantics(&bytes, address, Some(&model), Some(&boundary));
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "movq"
                && unchecked.reason == "store_lift_prohibited"),
        "{listing:?}: {report:?}"
    );
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        Some(INDEPENDENT_SEMANTICS_UNCHECKED)
    );
    // Even a store Machine-TV had (wrongly) accepted is refused in required
    // mode; no mode turns a rejected store into an accepted one.
    assert_eq!(
        apply_independent_semantics(
            IndependentSemanticsMode::Required,
            FunctionOutcome::Equivalent,
            &bytes,
            address,
            Some(&model),
            Some(&boundary),
        )
        .0,
        FunctionOutcome::OutsideProfile(INDEPENDENT_SEMANTICS_UNCHECKED)
    );
    for mode in [
        IndependentSemanticsMode::Disabled,
        IndependentSemanticsMode::Advisory,
        IndependentSemanticsMode::Required,
    ] {
        let (outcome, _) = apply_independent_semantics(
            mode,
            machine_tv,
            &bytes,
            address,
            Some(&model),
            Some(&boundary),
        );
        assert_eq!(outcome, machine_tv, "{mode:?}");
    }

    // PY02-D05 (`overtime_minutes`) shape: a loop over caller memory that
    // skips the first day. Machine-TV keeps it non-accepted and no
    // independent-semantics mode changes that.
    let (address, bytes, targets) = compiled_function_with_targets(
        r#"
define i64 @helper(ptr %days, i64 %n, i64 %limit) {
entry:
  br label %loop
loop:
  %i = phi i64 [ 1, %entry ], [ %next, %body ]
  %acc = phi i64 [ 0, %entry ], [ %sum, %body ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %body, label %done
body:
  %slot = getelementptr inbounds i64, ptr %days, i64 %i
  %minutes = load i64, ptr %slot, align 8
  %over = sub i64 %minutes, %limit
  %positive = icmp sgt i64 %over, 0
  %extra = select i1 %positive, i64 %over, i64 0
  %sum = add i64 %acc, %extra
  %next = add i64 %i, 1
  br label %loop
done:
  ret i64 %acc
}
"#,
        "helper",
    );
    let source = "atom helper(days: [i64], limit: i64) -> i64 requires: len(days) >= 1; ensures: true; body: { 0 };";
    let model = source_model(source, &context).unwrap();
    let machine_tv = check_function(&bytes, address, &model, &targets, &context);
    assert_ne!(machine_tv, FunctionOutcome::Equivalent);
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let boundary = IndependentBoundaryInput {
        call_targets: &targets,
        model: &boundary_model,
    };
    for mode in [
        IndependentSemanticsMode::Disabled,
        IndependentSemanticsMode::Advisory,
        IndependentSemanticsMode::Required,
    ] {
        let (outcome, _) = apply_independent_semantics(
            mode,
            machine_tv,
            &bytes,
            address,
            Some(&model),
            Some(&boundary),
        );
        assert_eq!(outcome, machine_tv, "{mode:?}");
    }
}

#[test]
fn stack_adjustment_flags_follow_the_written_operation() {
    // `addq $-16` and `subq $16` move `%rsp` alike but set CF differently.
    let (instructions, size) = synthetic(&[
        "addq $-16, %rsp",
        "subq $-16, %rsp",
        "movq %rdi, %rax",
        "retq",
    ]);
    let source = scalar_source(1);
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    let swap_operation = boundary_tamper(|instruction, before, after| {
        if instruction.operands == "$-16, %rsp" && instruction.mnemonic == "addq" {
            let reference = Reference {
                context: before.registers[0].get_ctx(),
                entry: &before.registers,
                input_memory: &before.input_memory,
                elements: None,
                array_base_seed: None,
            };
            let context = reference.context;
            let flags = reference.arithmetic(
                &before.registers[RSP],
                &BV::from_u64(context, 16, 64),
                &Bool::from_bool(context, false),
                true,
                64,
            );
            let Flags::Arithmetic {
                value,
                carry,
                overflow,
                width,
            } = flags
            else {
                unreachable!("arithmetic always yields arithmetic flags")
            };
            after.flags = FlagState::Arithmetic {
                value,
                carry,
                overflow,
                width,
            };
        }
    });
    let report = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        Some(&boundary),
        Tampers {
            window: None,
            boundary: Some(&swap_operation),
            boundary_before: None,
        },
    );
    assert!(
        report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "addq" && mismatch.observables == ["flags"]),
        "{report:?}"
    );
}

#[test]
fn arithmetic_logic_and_shift_producers_cover_conditional_jumps() {
    let cases: [(&str, &str); 7] = [
        ("subq %rsi, %rdi", "jge"),
        ("addq %rsi, %rdi", "je"),
        ("decq %rdi", "jne"),
        ("negq %rdi", "jl"),
        ("andq %rsi, %rdi", "je"),
        ("xorq %rsi, %rdi", "jne"),
        ("shlq $1, %rdi", "je"),
    ];
    for (producer, jump) in cases {
        let (instructions, size) =
            synthetic(&[producer, &format!("{jump} 4"), "movq %rdi, %rax", "retq"]);
        let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
        assert!(
            report.mismatches.is_empty(),
            "{producer} {jump}: {report:?}"
        );
        assert!(
            report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == jump),
            "{producer} {jump} was not checked: {report:?}"
        );
        assert!(
            !report.unchecked.iter().any(|unchecked| {
                unchecked.mnemonic == jump && unchecked.reason == "flag_producer_outside_reference"
            }),
            "{producer} {jump}: {report:?}"
        );
    }
}

#[test]
fn mutating_producer_state_crosses_intervening_flag_preserving_moves() {
    let (instructions, size) = synthetic(&[
        "addq %rsi, %rdi",
        "movq %rdi, %rax",
        "je 4",
        "movq %rdi, %rax",
        "retq",
    ]);
    let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "je"),
        "{report:?}"
    );
    assert!(
        !report.unchecked.iter().any(|unchecked| {
            unchecked.mnemonic == "je" && unchecked.reason == "flag_producer_outside_reference"
        }),
        "{report:?}"
    );
}

#[test]
fn flag_preserving_moves_use_the_mutating_producer_state() {
    let (instructions, size) = synthetic(&["addq %rsi, %rdi", "movq %rdi, %rax", "retq"]);
    let source = scalar_source(2);
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "movq"),
        "{report:?}"
    );
}

#[test]
fn carry_consuming_and_masked_zero_shift_chains_use_an_independent_anchor() {
    for (instructions, consumer) in [
        (
            vec!["cmpq %rsi, %rdi", "adcq %rdx, %rdi", "setb %al", "retq"],
            "setb",
        ),
        (
            vec!["cmpq %rsi, %rdi", "sbbq %rdx, %rdi", "setb %al", "retq"],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shlq $64, %rdi",
                "je 4",
                "movq %rdi, %rax",
                "retq",
            ],
            "je",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shlq $0, %rdi",
                "je 4",
                "movq %rdi, %rax",
                "retq",
            ],
            "je",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "adcq %rdx, %rdi",
                "adcq %rcx, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "sbbq %rdx, %rdi",
                "shlq $64, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shlq $64, %rdi",
                "shlq $0, %rdi",
                "je 4",
                "movq %rdi, %rax",
                "retq",
            ],
            "je",
        ),
        (
            vec!["cmpq %rsi, %rdi", "adcl %edx, %edi", "setb %al", "retq"],
            "setb",
        ),
        (
            vec!["cmpq %rsi, %rdi", "sbbl %edx, %edi", "setb %al", "retq"],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shll $32, %edi",
                "je 4",
                "movq %rdi, %rax",
                "retq",
            ],
            "je",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shldq $64, %rdx, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shrdq $64, %rdx, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shlq $64, %rdi",
                "adcq %rdx, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "shlq $64, %rdi",
                "sbbq %rdx, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
        (
            vec![
                "cmpq %rsi, %rdi",
                "adcq %rdx, %rdi",
                "shlq $64, %rdi",
                "adcq %rcx, %rdi",
                "setb %al",
                "retq",
            ],
            "setb",
        ),
    ] {
        let (instructions, size) = synthetic(&instructions);
        let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
        assert!(report.mismatches.is_empty(), "{consumer}: {report:?}");
        assert!(
            report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == consumer),
            "{consumer}: {report:?}"
        );
        for carry_consumer in instructions
            .iter()
            .map(|instruction| instruction.mnemonic.as_str())
            .filter(|mnemonic| mnemonic.starts_with("adc") || mnemonic.starts_with("sbb"))
        {
            assert!(
                report
                    .checked
                    .iter()
                    .any(|checked| checked.mnemonic == carry_consumer),
                "{carry_consumer}: {report:?}"
            );
        }
    }
}

#[test]
fn tampered_carry_chain_state_is_rejected_as_a_mismatch() {
    let (instructions, size) =
        synthetic(&["cmpq %rsi, %rdi", "adcq %rdx, %rdi", "setb %al", "retq"]);
    let tamper = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "adcq" {
            state.registers[7] = flip(&state.registers[7]);
        }
    };
    let report = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        None,
        Tampers {
            window: Some(&tamper),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "adcq"),
        "{report:?}"
    );
}

#[test]
fn carry_consuming_and_masked_zero_shift_producers_without_an_anchor_stay_unchecked() {
    for (producer, consumer) in [
        ("adcq %rsi, %rdi", "setb %al"),
        ("sbbq %rsi, %rdi", "setb %al"),
        ("shlq $64, %rdi", "je 4"),
        ("shlq $0, %rdi", "je 4"),
    ] {
        let (instructions, size) = synthetic(&[producer, consumer, "retq"]);
        let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
        assert!(
            report.unchecked.iter().any(|unchecked| {
                unchecked.mnemonic == consumer.split(' ').next().unwrap()
                    && unchecked.reason == "flag_producer_outside_reference"
            }),
            "{producer} before {consumer}: {report:?}"
        );
    }
}

#[test]
fn unconditional_direct_jumps_are_checked_and_shape_tampers_are_rejected() {
    let (instructions, size) = synthetic(&["jmp 4", "movq %rdi, %rax", "retq"]);
    let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "jmp"
                && checked.family == IndependentSemanticsFamily::ControlFlow),
        "{report:?}"
    );

    let tamper = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "jmp" {
            state.registers[0] = flip(&state.registers[0]);
        }
    };
    let report = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        None,
        Tampers {
            window: Some(&tamper),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "jmp"
                && mismatch
                    .observables
                    .iter()
                    .any(|label| label == "register %rax")),
        "{report:?}"
    );

    // A backward target outside the reconstructed prefix is still just the
    // architectural transfer target: the synthetic window places a `retq`
    // sink at that offset instead of following the original loop edge.
    let (backward, size) = synthetic(&["movq %rdi, %rax", "jmp -8", "retq"]);
    let report = double_check_decoded(&backward, size, SCALAR, None, Tampers::default());
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "jmp"),
        "{report:?}"
    );

    // Indirect and out-of-window direct targets stay explicitly unchecked.
    let (indirect, size) = synthetic(&["jmpq *%rax", "retq"]);
    let report = double_check_decoded(&indirect, size, SCALAR, None, Tampers::default());
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "jmpq"
                && unchecked.reason == "indirect_jump_outside_reference"),
        "{report:?}"
    );
    let (out_of_range, size) = synthetic(&["jmp 100", "retq"]);
    let report = double_check_decoded(&out_of_range, size, SCALAR, None, Tampers::default());
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "jmp"
                && unchecked.reason == "branch_target_layout_outside_reference"),
        "{report:?}"
    );
}

fn aggregate_source(leaf_count: usize) -> String {
    let fields = (0..leaf_count)
        .map(|index| format!("f{index}: i64"))
        .collect::<Vec<_>>()
        .join(", ");
    let values = (0..leaf_count)
        .map(|index| format!("f{index}: 0"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "struct Pair {{ {fields} }}\natom helper(a: i64, b: i64) -> Pair requires: true; ensures: true; body: {{ Pair {{ {values} }} }};"
    )
}

fn multi_return_shape_layout(leaf_count: usize) -> (String, Layout) {
    let source = aggregate_source(leaf_count);
    let context = Context::new(&Config::new());
    let model = source_model(&source, &context).unwrap();
    (source, Layout::of(&model))
}

#[test]
fn register_resident_aggregate_returns_cover_multiple_retq_sites() {
    let (instructions, size) = synthetic(&[
        "cmpq %rsi, %rdi",
        "je 8",
        "movq %rdi, %rax",
        "retq",
        "movq %rsi, %rax",
        "retq",
    ]);
    for leaf_count in 1..=3 {
        let (source, layout) = multi_return_shape_layout(leaf_count);
        let boundary_model = independent_boundary_model(|context| source_model(&source, context));
        let no_calls = BTreeMap::new();
        let boundary = IndependentBoundaryInput {
            call_targets: &no_calls,
            model: &boundary_model,
        };
        let report = double_check_decoded(
            &instructions,
            size,
            layout,
            Some(&boundary),
            Tampers::default(),
        );
        assert!(report.mismatches.is_empty(), "{leaf_count}: {report:?}");
        assert!(
            !report
                .unchecked
                .iter()
                .any(|unchecked| unchecked.reason == "return_shape_outside_reference"),
            "{leaf_count}: {report:?}"
        );
        assert_eq!(
            report
                .checked
                .iter()
                .filter(|checked| checked.mnemonic == "retq")
                .count(),
            2,
            "{leaf_count}: {report:?}"
        );
    }
}

#[test]
fn scalar_wide_and_mixed_aggregate_return_shapes_are_classified() {
    let cases = [
        (
            "atom helper(x: f64) -> f64 requires: true; ensures: true; body: { x };",
            ReturnShape::ScalarF64,
        ),
        (
            "atom helper(x: i128) -> i128 requires: true; ensures: true; body: { x };",
            ReturnShape::ScalarI128,
        ),
        (
            "struct Mix { v: f64, t: i64 }
atom helper(x: f64, t: i64) -> Mix requires: true; ensures: true; body: { Mix{v: x, t: t} };",
            ReturnShape::RegisterAggregate {
                leaf_count: 2,
                double_mask: 1,
            },
        ),
        (
            "struct Mix { t: i64, v: f64 }
atom helper(x: f64, t: i64) -> Mix requires: true; ensures: true; body: { Mix{t: t, v: x} };",
            ReturnShape::RegisterAggregate {
                leaf_count: 2,
                double_mask: 2,
            },
        ),
    ];
    for (source, expected_shape) in cases {
        let context = Context::new(&Config::new());
        let model = source_model(source, &context).unwrap();
        let layout = Layout::of(&model);
        assert_eq!(layout.return_shape, expected_shape, "{source}");
        let (instructions, size) = synthetic(&["retq"]);
        let boundary_model = independent_boundary_model(|context| source_model(source, context));
        let no_calls = BTreeMap::new();
        let boundary = IndependentBoundaryInput {
            call_targets: &no_calls,
            model: &boundary_model,
        };
        let report = double_check_decoded(
            &instructions,
            size,
            layout,
            Some(&boundary),
            Tampers::default(),
        );
        assert!(report.mismatches.is_empty(), "{source}: {report:?}");
        assert!(report.unchecked.is_empty(), "{source}: {report:?}");
    }
}

#[test]
fn sret_return_shape_is_classified_but_incomplete_coverage_fails_closed() {
    let (instructions, size) = synthetic(&["movq %rdi, %rax", "retq"]);
    let (source, layout) = multi_return_shape_layout(4);
    assert!(matches!(
        layout.return_shape,
        ReturnShape::Sret {
            leaf_count: 4,
            qword_only: true,
        }
    ));
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(
        !report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.reason == "return_shape_outside_reference"),
        "{report:?}"
    );
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "retq"
                && unchecked.reason == "sret_exact_coverage_outside_f0"),
        "{report:?}"
    );
}

#[test]
fn f0_exact_cover_qword_stores_are_checked() {
    let (instructions, size) = synthetic(&[
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    let (source, layout) = multi_return_shape_layout(4);
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert_eq!(
        report
            .checked
            .iter()
            .filter(|checked| checked.family == IndependentSemanticsFamily::SretByteContent)
            .count(),
        4,
        "{report:?}"
    );
}

fn f0_result_source(leaf_count: usize) -> String {
    let fields = (0..leaf_count)
        .map(|index| format!("f{index}: i64"))
        .collect::<Vec<_>>()
        .join(", ");
    let values = (0..leaf_count)
        .map(|index| format!("f{index}: 0"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "struct Pair {{ {fields} }}\natom helper(a: i64, b: i64) -> Pair requires: true; ensures: true; body: {{ Pair {{ {values} }} }};"
    )
}

fn f0_report(assembly: &[&str]) -> IndependentSemanticsReport {
    synthetic_boundary_report(
        &sret_source_with_parameters(6),
        assembly,
        Tampers::default(),
    )
}

fn unchecked_reasons(report: &IndependentSemanticsReport) -> BTreeSet<&'static str> {
    report
        .unchecked
        .iter()
        .map(|unchecked| unchecked.reason)
        .collect()
}

#[test]
fn f0_little_endian_byte_encoding_uses_memory_order() {
    let context = Context::new(&Config::new());
    let value = BV::from_u64(&context, 0x0102_0304_0506_0708, 64);
    let encoded = boundary::independent_qword_le_byte_encoding(&value);
    assert_eq!(encoded.simplify().as_u64(), Some(0x0807_0605_0403_0201));
}

#[test]
fn f0_copy_chain_and_branch_joined_exact_coverage_are_checked() {
    let copy_chain = f0_report(&[
        "movq %rdi, %r9",
        "movq %r9, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(copy_chain.mismatches.is_empty(), "{copy_chain:?}");
    assert!(copy_chain.unchecked.is_empty(), "{copy_chain:?}");

    let branch_joined = f0_report(&[
        "cmpq %rsi, %rdx",
        "je 12",
        "movq %rsi, %r9",
        "jmp 8",
        "movq %rcx, %rcx",
        "movq %rdx, %r9",
        "movq %rdi, %rax",
        "movq %r9, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(branch_joined.mismatches.is_empty(), "{branch_joined:?}");
    assert!(branch_joined.unchecked.is_empty(), "{branch_joined:?}");
}

#[test]
fn f0a0_neutral_add_still_drives_flag_consumers_on_every_path() {
    // Both arms write leaf zero, then join for the remaining leaves. The
    // conditional branch is feasible in both directions because the hidden
    // result pointer is symbolic; if the neutral add were skipped rather
    // than executed with flags, the `je` consumer could not check cleanly.
    let report = f0_report(&[
        "movq %rdi, %rax",
        "addq $0, %rdi",
        "je 8",
        "movq %rsi, (%rdi)",
        "jmp 4",
        "movq %rsi, (%rdi)",
        "movq %rdx, 8(%rdi)",
        "movq %rcx, 16(%rdi)",
        "movq %r8, 24(%rdi)",
        "retq",
    ]);
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert!(
        report.checked.iter().any(|checked| checked.mnemonic == "je"
            && checked.family == IndependentSemanticsFamily::Flags),
        "{report:?}"
    );
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        None,
        "{report:?}"
    );
}

#[test]
fn f0a0_branch_mixed_direct_and_zero_rewrite_exact_coverage_is_checked_in_required_mode() {
    // One arm stores through the direct hidden-pointer copy in %rax; the
    // other stores through %rdi after exact-right-zero addition. Both arms
    // exactly cover every leaf before joining at the same retq.
    let report = f0_report(&[
        "movq %rdi, %rax",
        "cmpq %rsi, %rdx",
        "je 20",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "jmp 20",
        "addq $0, %rdi",
        "movq %rsi, (%rdi)",
        "movq %rdx, 8(%rdi)",
        "movq %rcx, 16(%rdi)",
        "movq %r8, 24(%rdi)",
        "retq",
    ]);
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        None,
        "{report:?}"
    );
    assert!(
        report
            .checked
            .iter()
            .filter(|checked| checked.family == IndependentSemanticsFamily::SretByteContent)
            .count()
            == 8,
        "{report:?}"
    );
}

#[test]
fn f0a0_joined_branch_direct_and_canonical_paths_are_checked_in_required_mode() {
    // `je 4` skips the neutral add on one arm; the other arm executes it.
    // Both arms rejoin before the same static result stores, so path
    // coverage must remain distinct even when production provenance has
    // direct and canonical rows for the same static store site.
    let report = f0_report(&[
        "movq %rdi, %rax",
        "cmpq %rsi, %rdx",
        "je 4",
        "addq $0, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        None,
        "{report:?}"
    );
    // Checked forms are keyed by static instruction, so the four joined
    // stores appear once even though exact coverage was checked on both
    // branch paths before the common return.
    assert_eq!(
        report
            .checked
            .iter()
            .filter(|checked| checked.family == IndependentSemanticsFamily::SretByteContent)
            .count(),
        4,
        "{report:?}"
    );
}

#[test]
fn f0a0_zero_rewritten_result_object_reads_remain_fail_closed() {
    // Canonicalization is admission-local to scalar qword result stores.
    // A read through the same semantically zero-rewritten base is not part
    // of F0 and must not become a checked result-object load lane.
    let report = f0_report(&[
        "movq %rdi, %rax",
        "addq $0, %rax",
        "movq (%rax), %r10",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(
        !report.unchecked.is_empty() || !report.mismatches.is_empty(),
        "{report:?}"
    );
    assert!(
        report
            .rejection(IndependentSemanticsMode::Required)
            .is_some(),
        "{report:?}"
    );
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Advisory),
        None,
        "advisory remains non-blocking for fail-closed unchecked shapes: {report:?}"
    );
}

#[test]
fn f0a0_tampered_neutral_add_flags_are_rejected() {
    let assembly = [
        "movq %rdi, %rax",
        "addq $0, %rdi",
        "movq %rsi, (%rdi)",
        "movq %rdx, 8(%rdi)",
        "movq %rcx, 16(%rdi)",
        "movq %r8, 24(%rdi)",
        "retq",
    ];
    let corrupt_flags = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "addq" && instruction.operands == "$0, %rdi" {
            state.flags = FlagState::Unknown;
        }
    };
    let report = synthetic_boundary_report(
        &sret_source_with_parameters(6),
        &assembly,
        Tampers {
            window: Some(&corrupt_flags),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        report.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "addq"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "flags")
        }),
        "{report:?}"
    );
}

#[test]
fn f0a0_tampered_zero_add_flags_are_exposed_at_later_branch_consumer() {
    let assembly = [
        "movq %rdi, %rax",
        "addq $0, %rdi",
        "je 8",
        "movq %rsi, (%rdi)",
        "jmp 4",
        "movq %rsi, (%rdi)",
        "movq %rdx, 8(%rdi)",
        "movq %rcx, 16(%rdi)",
        "movq %r8, 24(%rdi)",
        "retq",
    ];
    // The tamper is selective for the consumer check: it corrupts the
    // consumer-visible flags in the observed post-`je` state. Since `je` is
    // flag-preserving, those are the producer-output flags observed by the
    // consumer. This isolates later-consumer exposure rather than relying on
    // the producer's own per-instruction flag comparison.
    let corrupt_consumer_flags = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "je" {
            state.flags = FlagState::Unknown;
        }
    };
    let report = synthetic_boundary_report(
        &sret_source_with_parameters(6),
        &assembly,
        Tampers {
            window: Some(&corrupt_consumer_flags),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        report.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "je"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "flags")
        }),
        "{report:?}"
    );
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        Some(INDEPENDENT_SEMANTICS_MISMATCH),
        "{report:?}"
    );
}

#[test]
fn f0a0_simulated_nonzero_rewrite_overadmission_is_not_accepted() {
    let assembly = [
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ];
    // Simulate the state a production over-admission would create if it
    // treated a nonzero rewrite as the hidden result pointer: the abstract
    // sret store record exists, but the semantic base reaching the store is
    // P+1 rather than P. The independent checker must not accept the record
    // merely because production emitted it.
    let inject_nonzero_base = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "movq" && instruction.operands == "%rsi, (%rax)" {
            state.registers[0] =
                state.registers[0].bvadd(&BV::from_u64(state.registers[0].get_ctx(), 1, 64));
        }
    };
    let report = synthetic_boundary_report(
        &sret_source_with_parameters(6),
        &assembly,
        Tampers {
            window: None,
            boundary: None,
            boundary_before: Some(&inject_nonzero_base),
        },
    );
    assert!(
        unchecked_reasons(&report).contains("sret_store_base_unproven"),
        "{report:?}"
    );
    assert!(
        report.mismatches.is_empty(),
        "base inequality is fail-closed before byte comparison, not a byte mismatch: {report:?}"
    );
    assert_eq!(
        report.rejection(IndependentSemanticsMode::Required),
        Some(INDEPENDENT_SEMANTICS_UNCHECKED),
        "{report:?}"
    );
}

#[test]
fn f0_exact_coverage_is_checked_independently_at_multiple_returns() {
    let report = f0_report(&[
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "cmpq %rsi, %rdx",
        "je 4",
        "retq",
        "retq",
    ]);
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert_eq!(
        report
            .checked
            .iter()
            .filter(|checked| checked.mnemonic == "retq")
            .count(),
        2,
        "{report:?}"
    );
}

#[test]
fn f0_multiple_leaf_counts_are_checked() {
    for leaf_count in [4, 5, 16] {
        let source = f0_result_source(leaf_count);
        let mut assembly = vec!["movq %rdi, %rax"];
        for leaf in 0..leaf_count {
            assembly.push(if leaf == 0 {
                "movq %rsi, (%rax)"
            } else {
                match leaf {
                    1 => "movq %rsi, 8(%rax)",
                    2 => "movq %rsi, 16(%rax)",
                    3 => "movq %rsi, 24(%rax)",
                    4 => "movq %rsi, 32(%rax)",
                    5 => "movq %rsi, 40(%rax)",
                    6 => "movq %rsi, 48(%rax)",
                    7 => "movq %rsi, 56(%rax)",
                    8 => "movq %rsi, 64(%rax)",
                    9 => "movq %rsi, 72(%rax)",
                    10 => "movq %rsi, 80(%rax)",
                    11 => "movq %rsi, 88(%rax)",
                    12 => "movq %rsi, 96(%rax)",
                    13 => "movq %rsi, 104(%rax)",
                    14 => "movq %rsi, 112(%rax)",
                    _ => "movq %rsi, 120(%rax)",
                }
            });
        }
        assembly.push("retq");
        let report = synthetic_boundary_report(&source, &assembly, Tampers::default());
        assert!(report.mismatches.is_empty(), "{leaf_count}: {report:?}");
        assert!(report.unchecked.is_empty(), "{leaf_count}: {report:?}");
    }
}

#[test]
fn f0_missing_duplicate_wrong_width_and_wrong_displacement_fail_closed() {
    let base = [
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
    ];
    let missing = f0_report(&[&base[..], &["retq"]].concat());
    assert!(
        unchecked_reasons(&missing).contains("sret_exact_coverage_outside_f0"),
        "{missing:?}"
    );

    let duplicate = f0_report(&[
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(
        unchecked_reasons(&duplicate).contains("sret_duplicate_write_outside_f0"),
        "{duplicate:?}"
    );

    for instruction in [
        "movq %rsi, 4(%rax)",
        "movq %rsi, 32(%rax)",
        "movl %esi, 24(%rax)",
        "movq $0, 24(%rax)",
    ] {
        let report = f0_report(&[&base[..], &[instruction, "retq"]].concat());
        assert!(
            unchecked_reasons(&report).contains("store_lift_prohibited"),
            "{instruction}: {report:?}"
        );
    }

    let wrong_aligned_displacement =
        f0_report(&[&base[..], &["movq %r8, 16(%rax)", "retq"]].concat());
    let reasons = unchecked_reasons(&wrong_aligned_displacement);
    assert!(
        reasons.contains("sret_duplicate_write_outside_f0")
            || reasons.contains("sret_exact_coverage_outside_f0"),
        "{wrong_aligned_displacement:?}"
    );
}

#[test]
fn f0_object_read_wrong_base_wrong_return_and_path_dependent_write_fail_closed() {
    let complete = [
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
    ];
    let object_read = f0_report(
        &[
            &["movq %rdi, %rax", "movq (%rax), %r9"][..],
            &complete,
            &["retq"],
        ]
        .concat(),
    );
    assert!(
        unchecked_reasons(&object_read).contains("memory_input_or_result_read_outside_f0"),
        "{object_read:?}"
    );

    let read_after_write = f0_report(&[
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq (%rax), %r9",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(
        unchecked_reasons(&read_after_write).contains("memory_input_or_result_read_outside_f0"),
        "{read_after_write:?}"
    );

    let wrong_base = f0_report(&[
        "movq %rsi, (%rdx)",
        "movq %rsi, 8(%rdx)",
        "movq %rsi, 16(%rdx)",
        "movq %rsi, 24(%rdx)",
        "movq %rdi, %rax",
        "retq",
    ]);
    assert!(!wrong_base.unchecked.is_empty(), "{wrong_base:?}");

    let wrong_return = f0_report(
        &[
            &["movq %rdi, %rax"][..],
            &complete,
            &["movq %rsi, %rax", "retq"],
        ]
        .concat(),
    );
    assert!(
        wrong_return.mismatches.iter().any(|mismatch| mismatch
            .observables
            .iter()
            .any(|label| label == "sret return pointer")),
        "{wrong_return:?}"
    );

    let path_dependent = f0_report(&[
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "cmpq %rsi, %rdx",
        "je 8",
        "movq %r8, 24(%rax)",
        "retq",
        "retq",
    ]);
    assert!(
        unchecked_reasons(&path_dependent).contains("sret_exact_coverage_outside_f0"),
        "{path_dependent:?}"
    );
    assert!(
        path_dependent
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "retq"),
        "{path_dependent:?}"
    );
}

fn f0_report_with_boundary_tamper(
    assembly: &[&str],
    tamper: boundary::BoundaryTamper<'_>,
) -> IndependentSemanticsReport {
    synthetic_boundary_report(
        &sret_source_with_parameters(6),
        assembly,
        Tampers {
            window: None,
            boundary: Some(tamper),
            boundary_before: None,
        },
    )
}

#[test]
fn f0_tampered_producer_store_fields_are_exposed_as_mismatches() {
    let assembly = [
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ];
    let corrupt_store = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands == "%rsi, (%rax)" {
            if let Some((_, value)) = after.sret_stores.last_mut() {
                *value = flip(value);
            }
        }
    });
    let corrupted = f0_report_with_boundary_tamper(&assembly, &corrupt_store);
    assert!(
        corrupted.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "movq"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "stored leaf byte value")
        }),
        "{corrupted:?}"
    );

    let corrupt_displacement = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands == "%rsi, (%rax)" {
            if let Some((displacement, _)) = after.sret_stores.last_mut() {
                *displacement = 8;
            }
        }
    });
    let displaced = f0_report_with_boundary_tamper(&assembly, &corrupt_displacement);
    assert!(
        displaced.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "movq"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "stored leaf displacement")
        }),
        "{displaced:?}"
    );

    let drop_store = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands == "%rsi, (%rax)" {
            after.sret_stores.pop();
        }
    });
    let dropped = f0_report_with_boundary_tamper(&assembly, &drop_store);
    assert!(
        dropped.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "movq"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "sret_store_count")
        }),
        "{dropped:?}"
    );

    let duplicate_store = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands == "%rsi, (%rax)" {
            if let Some(store) = after.sret_stores.last().cloned() {
                after.sret_stores.push(store);
            }
        }
    });
    let duplicated = f0_report_with_boundary_tamper(&assembly, &duplicate_store);
    assert!(
        duplicated.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "movq"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "sret_store_count")
        }),
        "{duplicated:?}"
    );
}

#[test]
fn f0_semantic_base_copy_chain_and_memory_input_read_boundaries_hold() {
    // F0-A0 admission canonicalizes only the scalar-qword result-store
    // base candidate. The neutral add still executes as an integer/flags
    // instruction in both production and the independent reference.
    let zero_adjusted = f0_report(&[
        "movq %rdi, %rax",
        "addq $0, %rdi",
        "movq %rsi, (%rdi)",
        "movq %rdx, 8(%rdi)",
        "movq %rcx, 16(%rdi)",
        "movq %r8, 24(%rdi)",
        "retq",
    ]);
    assert!(zero_adjusted.mismatches.is_empty(), "{zero_adjusted:?}");
    assert!(zero_adjusted.unchecked.is_empty(), "{zero_adjusted:?}");
    assert!(
        zero_adjusted.checked.iter().any(|checked| {
            checked.mnemonic == "addq" && checked.family == IndependentSemanticsFamily::IntegerAlu
        }),
        "{zero_adjusted:?}"
    );

    let input_read = f0_report(&[
        "movq %rdi, %rax",
        "movq (%rsi), %r9",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ]);
    assert!(
        unchecked_reasons(&input_read).contains("memory_input_or_result_read_outside_f0"),
        "{input_read:?}"
    );
}

#[test]
fn f0a0_indexed_memory_destination_and_non_gpr_store_shapes_fail_closed_independent_lane() {
    let tail = [
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "retq",
    ];
    for (label, prefix) in [
        (
            "indexed",
            vec!["movq %rdi, %rax", "movq %rsi, (%rax,%rcx,8)"],
        ),
        (
            "memory-destination arithmetic",
            vec!["movq %rdi, %rax", "addq $0, (%rax)", "movq %rsi, (%rax)"],
        ),
        (
            "xmm movq",
            vec!["movq %rdi, %rax", "movq %xmm0, %rbx", "movq %rsi, (%rax)"],
        ),
        (
            "xmm store movq",
            vec!["movq %rdi, %rax", "movq %xmm0, (%rax)"],
        ),
        (
            "mmx movq",
            vec!["movq %rdi, %rax", "movq %mm0, %rbx", "movq %rsi, (%rax)"],
        ),
    ] {
        let mut assembly = prefix;
        assembly.extend(tail);
        let report = f0_report(&assembly);
        assert!(
            !report.unchecked.is_empty(),
            "{label}: independent lane must remain fail-closed: {report:?}"
        );
        assert!(
            report
                .rejection(IndependentSemanticsMode::Required)
                .is_some(),
            "{label}: {report:?}"
        );
    }
}

#[test]
fn f0_leaf_count_bounds_stay_exact() {
    let source = f0_result_source(3);
    let report = synthetic_boundary_report(
        &source,
        &["movq %rdi, %rax", "movq %rsi, (%rax)", "retq"],
        Tampers::default(),
    );
    assert!(
        !report
            .checked
            .iter()
            .any(|checked| checked.family == IndependentSemanticsFamily::SretByteContent),
        "{report:?}"
    );

    let context = Context::new(&Config::new());
    let mut model = source_model(&f0_result_source(16), &context).unwrap();
    assert_eq!(independent_sret_result_leaf_count(&model), Some(16));
    model.result_shape = Some(17);
    assert_eq!(independent_sret_result_leaf_count(&model), None);
}

#[test]
fn f0_direct_calls_fail_closed_even_when_the_lifter_can_model_the_call() {
    let source = "atom callee(x: i64) -> i64 requires: true; ensures: true; body: { x };
struct Four { f0: i64, f1: i64, f2: i64, f3: i64 }
atom helper(p0: i64) -> Four requires: true; ensures: true; body: { callee(p0); Four { f0: 0, f1: 0, f2: 0, f3: 0 } };";
    let (instructions, size) = synthetic(&[
        "movq %rdi, %rbx",
        "callq 0",
        "movq %rsi, (%rbx)",
        "movq %rdx, 8(%rbx)",
        "movq %rcx, 16(%rbx)",
        "movq %r8, 24(%rbx)",
        "movq %rbx, %rax",
        "retq",
    ]);
    let call_targets = BTreeMap::from([(
        5,
        CallTarget {
            name: "callee".to_owned(),
            relocation_kind: crate::machine_tv::CallRelocationKind::ElfX86_64Plt32,
            relocation_size: 32,
            addend: -4,
        },
    )]);
    let context = Context::new(&Config::new());
    let model = source_model(source, &context).unwrap();
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let boundary = IndependentBoundaryInput {
        call_targets: &call_targets,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        Layout::of(&model),
        Some(&boundary),
        Tampers::default(),
    );
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.reason == "sret_call_outside_f0"),
        "{report:?}"
    );
}

#[test]
fn f0_tail_calls_are_treated_as_calls_and_fail_closed() {
    let source = "atom callee(x: i64) -> i64 requires: true; ensures: true; body: { x };
struct Four { f0: i64, f1: i64, f2: i64, f3: i64 }
atom helper(p0: i64) -> Four requires: true; ensures: true; body: { callee(p0); Four { f0: 0, f1: 0, f2: 0, f3: 0 } };";
    let (instructions, size) = synthetic(&[
        "movq %rdi, %rax",
        "movq %rsi, (%rax)",
        "movq %rdx, 8(%rax)",
        "movq %rcx, 16(%rax)",
        "movq %r8, 24(%rax)",
        "jmp 0",
    ]);
    let jump = instructions.last().expect("tail jump");
    assert_eq!(jump.mnemonic, "jmp");
    let relocation_offset = jump.offset + 1;
    let call_targets = BTreeMap::from([(
        relocation_offset,
        CallTarget {
            name: "callee".to_owned(),
            relocation_kind: crate::machine_tv::CallRelocationKind::ElfX86_64Plt32,
            relocation_size: 32,
            addend: -4,
        },
    )]);
    let context = Context::new(&Config::new());
    let model = source_model(source, &context).unwrap();
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let boundary = IndependentBoundaryInput {
        call_targets: &call_targets,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        Layout::of(&model),
        Some(&boundary),
        Tampers::default(),
    );
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.reason == "sret_call_outside_f0"),
        "{report:?}"
    );
}

#[test]
fn f0_missing_return_fallthrough_fails_closed() {
    let report = synthetic_boundary_report(
        &sret_source_with_parameters(1),
        &["movq %rdi, %rax"],
        Tampers::default(),
    );
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "movq"
                && unchecked.reason == "sret_missing_return_outside_f0"),
        "{report:?}"
    );
    assert_ne!(report.status(), "checked_all", "{report:?}");
    assert!(
        report
            .rejection(IndependentSemanticsMode::Required)
            .is_some(),
        "{report:?}"
    );
}

#[test]
fn f0_tail_call_exit_without_store_or_retq_fails_closed() {
    let (instructions, size) = synthetic(&["jmp 0"]);
    let jump = instructions.last().expect("tail jump");
    let relocation_offset = jump.offset + 1;
    let call_targets = BTreeMap::from([(
        relocation_offset,
        CallTarget {
            name: "callee".to_owned(),
            relocation_kind: crate::machine_tv::CallRelocationKind::ElfX86_64Plt32,
            relocation_size: 32,
            addend: -4,
        },
    )]);
    let source = sret_source_with_parameters(1);
    let context = Context::new(&Config::new());
    let model = source_model(&source, &context).unwrap();
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let boundary = IndependentBoundaryInput {
        call_targets: &call_targets,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        Layout::of(&model),
        Some(&boundary),
        Tampers::default(),
    );
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "jmp"
                && unchecked.reason == "sret_call_outside_f0"),
        "{report:?}"
    );
    assert_ne!(report.status(), "checked_all", "{report:?}");
    assert!(
        report
            .rejection(IndependentSemanticsMode::Required)
            .is_some(),
        "{report:?}"
    );
}

#[test]
fn f0_mixed_width_and_sse_result_leaves_stay_outside_the_lane() {
    let source = "struct Mixed { f0: i64, f1: i64, f2: i64, f3: i64, f4: f64 }\natom helper(p0: f64) -> Mixed requires: true; ensures: true; body: { Mixed { f0: 0, f1: 0, f2: 0, f3: 0, f4: p0 } };";
    let report = synthetic_boundary_report(
        source,
        &[
            "movq %rdi, %rax",
            "movq %rsi, (%rax)",
            "movq %rdx, 8(%rax)",
            "movq %rcx, 16(%rax)",
            "movq %r8, 24(%rax)",
            "movsd %xmm0, 32(%rax)",
            "retq",
        ],
        Tampers::default(),
    );
    assert!(
        unchecked_reasons(&report).contains("store_lift_prohibited"),
        "{report:?}"
    );
    assert!(
        !report
            .checked
            .iter()
            .any(|checked| checked.family == IndependentSemanticsFamily::SretByteContent),
        "{report:?}"
    );
}

#[test]
fn llvm17_aggregate_objects_have_no_return_shape_gap() {
    let source = aggregate_source(2);
    let ir = r#"
define { i64, i64 } @helper(i64 %a) {
entry:
  %zero = icmp eq i64 %a, 0
  br i1 %zero, label %zero_case, label %nonzero_case
zero_case:
  ret { i64, i64 } { i64 0, i64 0 }
nonzero_case:
  %partial = insertvalue { i64, i64 } undef, i64 %a, 0
  %result = insertvalue { i64, i64 } %partial, i64 1, 1
  ret { i64, i64 } %result
}
"#;
    let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
    let listing = decoded(&bytes, address);
    let report = check_with_boundary(&bytes, address, &source, &targets, Tampers::default());
    assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
    assert!(
        !report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.reason == "return_shape_outside_reference"),
        "{listing:?}: {report:?}"
    );
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "retq"),
        "{listing:?}: {report:?}"
    );
}

fn division_source() -> &'static str {
    "atom helper(total: i64, days: i64) -> i64 requires: total >= 0; ensures: true; body: { if days <= 0 { 0 } else { total / days } };"
}

const DIVISION_IR: &str = r#"
define i64 @helper(i64 %total, i64 %days) {
entry:
  %cmp_tmp = icmp sle i64 %days, 0
  %bool_tmp = zext i1 %cmp_tmp to i64
  %if_cond = icmp ne i64 %bool_tmp, 0
  br i1 %if_cond, label %then, label %else

then:
  br label %merge

else:
  %div_tmp = sdiv i64 %total, %days
  br label %merge

merge:
  %if_result = phi i64 [ 0, %then ], [ %div_tmp, %else ]
  ret i64 %if_result
}
"#;

fn check_compiled_division(ir: &str, source: &str) -> (Vec<String>, IndependentSemanticsReport) {
    let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
    let listing = decoded(&bytes, address);
    let report = check_with_boundary(&bytes, address, source, &targets, Tampers::default());
    (listing, report)
}

#[test]
fn signed_and_unsigned_division_boundaries_pass_on_their_defined_domain() {
    let (listing, report) = check_compiled_division(DIVISION_IR, division_source());
    assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
    for mnemonic in ["idivq", "divl"] {
        assert!(
            report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == mnemonic),
            "{mnemonic}: {listing:?}: {report:?}"
        );
    }
    assert!(report.unchecked.is_empty(), "{listing:?}: {report:?}");
    // Division leaves the flags undefined, so it supports inclusion only.
    for mnemonic in ["idivq", "divl"] {
        assert_eq!(
            relation_of(&report, mnemonic),
            Some(StepRelation::Partial),
            "{mnemonic}: {report:?}"
        );
    }
}

#[test]
fn array_backed_memory_divisors_are_checked_without_store_lift() {
    let instructions = vec!["xorl %edx, %edx", "movl $8, %eax", "divq (%rsi)", "retq"];
    let source = "atom helper(parts: [i64]) -> i64 requires: len(parts) >= 1 && parts[0] >= 1; ensures: true; body: { 0 };";
    let (instructions, size) = synthetic(&instructions);
    let layout = Layout {
        array: ArrayLayout::Indexed { preceding: 0 },
        return_shape: ReturnShape::ScalarI64,
    };
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "divq"),
        "{report:?}"
    );

    for (assembly, source, mnemonic) in [
        (
            vec![
                "xorl %edx, %edx",
                "movl $8, %eax",
                "divq 8(%rsi)",
                "retq",
            ],
            "atom helper(parts: [i64]) -> i64 requires: len(parts) >= 2 && parts[1] >= 1; ensures: true; body: { 0 };",
            "divq",
        ),
        (
            vec![
                "xorl %edx, %edx",
                "movl $8, %eax",
                "movl $1, %ecx",
                "divq (%rsi,%rcx,8)",
                "retq",
            ],
            "atom helper(parts: [i64]) -> i64 requires: len(parts) >= 2 && parts[1] >= 1; ensures: true; body: { 0 };",
            "divq",
        ),
        (
            vec![
                "xorl %edx, %edx",
                "movl $8, %eax",
                "idivq (%rsi)",
                "retq",
            ],
            "atom helper(parts: [i64]) -> i64 requires: len(parts) >= 1 && parts[0] >= 1; ensures: true; body: { 0 };",
            "idivq",
        ),
    ] {
        let (instructions, size) = synthetic(&assembly);
        let boundary_model = independent_boundary_model(|context| source_model(source, context));
        let boundary = IndependentBoundaryInput {
            call_targets: &no_calls,
            model: &boundary_model,
        };
        let report = double_check_decoded(
            &instructions,
            size,
            layout,
            Some(&boundary),
            Tampers::default(),
        );
        assert!(report.mismatches.is_empty(), "{assembly:?}: {report:?}");
        assert!(
            report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == mnemonic),
            "{assembly:?}: {report:?}"
        );
    }

    let unconstrained_source =
        "atom helper(parts: [i64]) -> i64 requires: true; ensures: true; body: { 0 };";
    let boundary_model =
        independent_boundary_model(|context| source_model(unconstrained_source, context));
    let unconstrained_boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let (instructions, size) =
        synthetic(&["xorl %edx, %edx", "movl $8, %eax", "divq (%rsi)", "retq"]);
    let unconstrained = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&unconstrained_boundary),
        Tampers::default(),
    );
    assert!(
        unconstrained
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "divq"
                && unchecked.reason == "lifter_rejected_function"),
        "{unconstrained:?}"
    );

    let corrupt_quotient = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "divq" {
            after.registers[0] = flip(&after.registers[0]);
        }
    });
    let tampered = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers {
            window: None,
            boundary: Some(&corrupt_quotient),
            boundary_before: None,
        },
    );
    assert!(
        tampered
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "divq"),
        "{tampered:?}"
    );

    let hide_memory_use = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "divq" {
            after.used_input_memory = false;
        }
    });
    let hidden_use = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers {
            window: None,
            boundary: Some(&hide_memory_use),
            boundary_before: None,
        },
    );
    assert!(
        hidden_use.mismatches.iter().any(|mismatch| {
            mismatch.mnemonic == "divq"
                && mismatch
                    .observables
                    .iter()
                    .any(|observable| observable == "input_memory_use")
        }),
        "{hidden_use:?}"
    );
}

/// Array element binding follows the lifter's copy-transparent term-shape
/// rule: a load whose base register *term* is the array pointer seed binds
/// the array store regardless of which register holds it. Copy-propagated
/// bases are exercised inside flag-consumer producer prefixes, the one
/// window shape where both the lifter and the independent reference
/// re-execute the copy chain before the load. Before the binding-rule
/// unification the independent reference compared register numbers, so
/// every copy-propagated fixture below disagreed; the agreement assertions
/// pin the unified rule.
fn array_copy_chain_report(assembly: &[&str]) -> IndependentSemanticsReport {
    array_copy_chain_report_tampered(assembly, Tampers::default())
}

fn array_copy_chain_report_tampered(
    assembly: &[&str],
    tampers: Tampers<'_>,
) -> IndependentSemanticsReport {
    let source =
        "atom helper(parts: [i64]) -> i64 requires: len(parts) >= 4; ensures: true; body: { 0 };";
    let (instructions, size) = synthetic(assembly);
    let layout = Layout {
        array: ArrayLayout::Indexed { preceding: 0 },
        return_shape: ReturnShape::ScalarI64,
    };
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    double_check_decoded(&instructions, size, layout, Some(&boundary), tampers)
}

fn assert_copy_chain_agrees(assembly: &[&str]) {
    let report = array_copy_chain_report(assembly);
    assert!(report.mismatches.is_empty(), "{assembly:?}: {report:?}");
    assert!(report.unchecked.is_empty(), "{assembly:?}: {report:?}");
    assert!(
        report.checked.iter().any(|checked| {
            checked.mnemonic == "cmovlq" && checked.family == IndependentSemanticsFamily::Flags
        }),
        "{assembly:?}: consumer must be checked, not vacuously absent: {report:?}"
    );
}

#[test]
fn array_base_copy_chain_depth_one_binds_the_element() {
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "movq (%r9,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_copy_chain_depth_two_binds_the_element() {
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "movq %r9, %r10",
        "movq (%r10,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_copy_chain_depth_three_binds_the_element() {
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "movq %r9, %r10",
        "movq %r10, %r11",
        "movq (%r11,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_copies_through_multiple_registers_each_bind() {
    for base in ["%r9", "%r10"] {
        let assembly = [
            "cmpq %rdx, %rcx",
            "movq %rsi, %r9",
            "movq %rsi, %r10",
            &format!("movq ({base},%rax,8), %r8"),
            "cmovlq %r8, %rcx",
            "retq",
        ];
        assert_copy_chain_agrees(&assembly);
    }
}

#[test]
fn array_base_direct_register_still_binds_after_unification() {
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq (%rsi,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_overwritten_copy_does_not_bind_but_still_agrees() {
    // The overwritten copy is not the pointer term in either semantics:
    // both fall back to input memory, so the negative control agrees
    // without exercising element binding.
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "xorq %r9, %r9",
        "movq (%r9,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_non_copy_distractor_does_not_bind_but_still_agrees() {
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rdi, %r9",
        "movq (%r9,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_copy_with_scale_one_two_four_falls_back_but_agrees() {
    for scale in [1, 2, 4] {
        let assembly = [
            "cmpq %rdx, %rcx",
            "movq %rsi, %r9",
            &format!("movq (%r9,%rax,{scale}), %r8"),
            "cmovlq %r8, %rcx",
            "retq",
        ];
        assert_copy_chain_agrees(&assembly);
    }
}

#[test]
fn array_base_displaced_copy_binds_the_shifted_element() {
    // Displacement composition is leaq-free address arithmetic on the same
    // base term: the element index is index + displacement/8 in both
    // semantics.
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "movq 8(%r9,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
    assert_copy_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "movq 16(%r9), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn array_base_copy_chain_comparison_depends_on_the_loaded_element() {
    // Mutation control: corrupting the value the lifter loaded into the
    // consumer input must be caught as a mismatch — the agreement above is
    // only meaningful if the comparison actually depends on the element
    // the load produced.
    let assembly = [
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "movq (%r9,%rax,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ];
    let corrupt_load = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "cmovlq" {
            state.registers[8] = flip(&state.registers[8]);
        }
    };
    let tampered = array_copy_chain_report_tampered(
        &assembly,
        Tampers {
            window: Some(&corrupt_load),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        tampered
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "cmovlq"),
        "{tampered:?}"
    );
}

/// `leaq`-compositional array-address binding (PR-2): fixtures mirror the
/// PR-1 copy-chain shape but compose the base address through `leaq`
/// inside the flag-consumer prefix window. Nonvacuity chain: the lifter
/// unit tests in `machine_tv.rs` pin that compositional binding *fires*
/// (the load result is the array-store select term itself, not a fallback
/// select); these fixtures pin lifter/reference agreement — if either side
/// bound and the other did not, the consumer would mismatch. Mutation
/// controls below prove the comparison depends on the composed element.
fn assert_leaq_chain_agrees(assembly: &[&str]) {
    let report = array_copy_chain_report(assembly);
    assert!(report.mismatches.is_empty(), "{assembly:?}: {report:?}");
    assert!(report.unchecked.is_empty(), "{assembly:?}: {report:?}");
    assert!(
        report.checked.iter().any(|checked| {
            checked.mnemonic == "cmovlq" && checked.family == IndependentSemanticsFamily::Flags
        }),
        "{assembly:?}: consumer must be checked, not vacuously absent: {report:?}"
    );
}

#[test]
fn leaq_then_load_displacement_zero_binds_and_agrees() {
    assert_leaq_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "leaq (%rsi,%rax,8), %r9",
        "movq (%r9), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn leaq_then_load_displacement_eight_and_sixteen_bind_and_agree() {
    for displacement in [8, 16] {
        let assembly = [
            "cmpq %rdx, %rcx",
            &format!("leaq {displacement}(%rsi,%rax,8), %r9"),
            "movq (%r9), %r8",
            "cmovlq %r8, %rcx",
            "retq",
        ];
        assert_leaq_chain_agrees(&assembly);
    }
}

#[test]
fn leaq_composed_index_plus_load_index_arithmetic_agrees() {
    assert_leaq_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "leaq (%rsi,%rax,8), %r9",
        "movq (%r9,%rdx,8), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn leaq_scale_one_two_four_composition_falls_back_but_agrees() {
    for scale in [1, 2, 4] {
        let assembly = [
            "cmpq %rdx, %rcx",
            &format!("leaq (%rsi,%rax,{scale}), %r9"),
            "movq (%r9), %r8",
            "cmovlq %r8, %rcx",
            "retq",
        ];
        assert_leaq_chain_agrees(&assembly);
    }
}

#[test]
fn addq_composed_base_falls_back_but_agrees() {
    // `addq` composes byte-wise without the scale-8 multiplication: the
    // byte offset is not element-aligned for arbitrary indices, so both
    // semantics must stay in the free input-memory fallback.
    assert_leaq_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r9",
        "addq %rax, %r9",
        "movq (%r9), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn leaq_multi_instruction_composition_chain_agrees() {
    assert_leaq_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "leaq 8(%rsi,%rax,8), %r9",
        "leaq 8(%r9), %r10",
        "movq (%r10), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn leaq_copy_plus_composition_mixed_chain_agrees() {
    assert_leaq_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "movq %rsi, %r10",
        "leaq (%r10,%rax,8), %r9",
        "movq 8(%r9), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn leaq_non_array_base_composition_falls_back_but_agrees() {
    assert_leaq_chain_agrees(&[
        "cmpq %rdx, %rcx",
        "leaq (%rdi,%rax,8), %r9",
        "movq (%r9), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ]);
}

#[test]
fn leaq_composed_load_comparison_depends_on_the_composed_element() {
    // Mutation control / mis-composition witness: corrupting the value the
    // lifter loaded must be caught as a mismatch — a mis-composed binding
    // produces `Different`, never silent false acceptance.
    let assembly = [
        "cmpq %rdx, %rcx",
        "leaq 8(%rsi,%rax,8), %r9",
        "movq (%r9), %r8",
        "cmovlq %r8, %rcx",
        "retq",
    ];
    let corrupt_load = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "cmovlq" {
            state.registers[8] = flip(&state.registers[8]);
        }
    };
    let tampered = array_copy_chain_report_tampered(
        &assembly,
        Tampers {
            window: Some(&corrupt_load),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(
        tampered
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "cmovlq"),
        "{tampered:?}"
    );
}

#[test]
fn array_memory_divisor_after_a_scalar_parameter_uses_the_array_pointer_value() {
    let instructions = vec![
        "movq %rdx, %rcx",
        "xorl %edx, %edx",
        "movl $8, %eax",
        "divq (%rcx)",
        "retq",
    ];
    let source = "atom helper(x: i64, parts: [i64]) -> i64 requires: len(parts) >= 1 && parts[0] >= 1; ensures: true; body: { 0 };";
    let (instructions, size) = synthetic(&instructions);
    let layout = Layout {
        array: ArrayLayout::Indexed { preceding: 1 },
        return_shape: ReturnShape::ScalarI64,
    };
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        layout,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "divq"),
        "{report:?}"
    );
}

#[test]
fn free_input_memory_divisor_can_use_a_machine_path_nonzero_guard() {
    let assembly = [
        "xorl %edx, %edx",
        "movl $8, %eax",
        "movq (%rsi), %rcx",
        "testq %rcx, %rcx",
        "je 8",
        "divq (%rsi)",
        "retq",
        "retq",
    ];
    let (instructions, size) = synthetic(&assembly);
    let source = scalar_source(2);
    let boundary_model = independent_boundary_model(|context| source_model(&source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        Some(&boundary),
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "divq"),
        "{report:?}"
    );
}

#[test]
fn memory_divisors_outside_the_input_memory_model_stay_unchecked() {
    for operand in ["-8(%rsi)", "3(%rsi)", "(%rsi,%rcx,3)", "(%rsp)", "(%rbp)"] {
        let instruction = format!("divq {operand}");
        let (instructions, size) = synthetic(&["xorl %edx, %edx", &instruction, "retq"]);
        let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
        assert!(
            report.unchecked.iter().any(|unchecked| {
                unchecked.mnemonic == "divq"
                    && matches!(
                        unchecked.reason,
                        "memory_operand_outside_reference"
                            | "frame_memory_outside_reference"
                            | "frame_memory_operand_outside_reference"
                            | "unsupported_operand"
                    )
            }),
            "{operand}: {report:?}"
        );
    }
}

#[test]
fn wide_division_fallbacks_pass_when_the_narrow_operand_refinement_is_unavailable() {
    for (instructions, source, mnemonic) in [
        (
            vec![
                "movl $1, %edx",
                "xorl %eax, %eax",
                "movabsq $4611686018427387904, %rsi",
                "idivq %rsi",
                "retq",
            ],
            "atom helper(x: i64, y: i64) -> i64 requires: true; ensures: true; body: { 0 };",
            "idivq",
        ),
        (
            vec![
                "movl $1, %edx",
                "xorl %eax, %eax",
                "movl $2, %esi",
                "divl %esi",
                "retq",
            ],
            "atom helper(x: i64, y: i64) -> i64 requires: true; ensures: true; body: { 0 };",
            "divl",
        ),
        (
            vec![
                "movl $1, %edx",
                "xorl %eax, %eax",
                "movl $2, %esi",
                "divq %rsi",
                "retq",
            ],
            "atom helper(x: i64, y: i64) -> i64 requires: true; ensures: true; body: { 0 };",
            "divq",
        ),
    ] {
        let (instructions, size) = synthetic(&instructions);
        let boundary_model = independent_boundary_model(|context| source_model(source, context));
        let no_calls = BTreeMap::new();
        let boundary = IndependentBoundaryInput {
            call_targets: &no_calls,
            model: &boundary_model,
        };
        let report = double_check_decoded(
            &instructions,
            size,
            SCALAR,
            Some(&boundary),
            Tampers::default(),
        );
        assert!(report.mismatches.is_empty(), "{mnemonic}: {report:?}");
        assert!(
            report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == mnemonic),
            "{mnemonic}: {report:?}"
        );
    }
}

#[test]
fn tampered_division_results_are_rejected_as_mismatches() {
    let (address, bytes, targets) = compiled_function_with_targets(DIVISION_IR, "helper");
    let source = division_source();
    for (mnemonic, register, label) in [
        ("idivq", 0usize, "register %rax"),
        ("idivq", 2usize, "register %rdx"),
        ("divl", 0usize, "register %rax"),
    ] {
        let corrupt_result = boundary_tamper(move |instruction, _, after| {
            if instruction.mnemonic == mnemonic {
                after.registers[register] = flip(&after.registers[register]);
            }
        });
        let report = check_with_boundary(
            &bytes,
            address,
            source,
            &targets,
            Tampers {
                window: None,
                boundary: Some(&corrupt_result),
                boundary_before: None,
            },
        );
        assert!(
            report
                .mismatches
                .iter()
                .any(|mismatch| mismatch.mnemonic == mnemonic
                    && mismatch.observables.iter().any(|actual| actual == label)),
            "{mnemonic} {label}: {report:?}"
        );
    }
}

#[test]
fn c_entry_wrapper_boundary_model_checks_push_call_pop_and_return() {
    let bytes = [0x50, 0xe8, 0, 0, 0, 0, 0x59, 0xc3];
    let call_targets = BTreeMap::from([(
        2,
        CallTarget {
            name: "__mumei_user_main".to_owned(),
            relocation_kind: crate::machine_tv::CallRelocationKind::ElfX86_64Plt32,
            relocation_size: 32,
            addend: -4,
        },
    )]);
    let context = Context::new(&Config::new());
    let model = independent_entry_wrapper_model(&context);
    let boundary_model =
        independent_boundary_model(|context| Some(independent_entry_wrapper_model(context)));
    let boundary = IndependentBoundaryInput {
        call_targets: &call_targets,
        model: &boundary_model,
    };
    let report = double_check_independent_semantics(&bytes, 0, Some(&model), Some(&boundary));
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert_eq!(report.status(), "checked_all");
    for mnemonic in ["pushq", "callq", "popq", "retq"] {
        assert!(
            report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == mnemonic),
            "{mnemonic}: {report:?}"
        );
    }

    let corrupt_pop = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "popq" {
            after.registers[1] = flip(&after.registers[1]);
        }
    });
    let instructions = disassemble(&bytes, 0).unwrap();
    let report = double_check_decoded(
        &instructions,
        bytes.len() as u64,
        Layout::of(&model),
        Some(&boundary),
        Tampers {
            window: None,
            boundary: Some(&corrupt_pop),
            boundary_before: None,
        },
    );
    assert!(
        report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "popq"
                && mismatch
                    .observables
                    .iter()
                    .any(|label| label == "register %rcx")),
        "{report:?}"
    );
}

fn sret_source_with_parameters(parameters: usize) -> String {
    let parameters = (0..parameters)
        .map(|index| format!("p{index}: i64"))
        .collect::<Vec<_>>()
        .join(", ");
    "struct Four { f0: i64, f1: i64, f2: i64, f3: i64 }\n".to_owned()
        + &format!(
            "atom helper({parameters}) -> Four requires: true; ensures: true; body: {{ Four {{ f0: 0, f1: 0, f2: 0, f3: 0 }} }};"
        )
}

fn typed_scalar_source(types: &[&str]) -> String {
    let parameters = types
        .iter()
        .enumerate()
        .map(|(index, ty)| format!("p{index}: {ty}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("atom helper({parameters}) -> i64 requires: true; ensures: true; body: {{ 0 }};")
}

fn synthetic_boundary_report(
    source: &str,
    assembly: &[&str],
    tampers: Tampers<'_>,
) -> IndependentSemanticsReport {
    let (instructions, size) = synthetic(assembly);
    let context = Context::new(&Config::new());
    let model = source_model(source, &context).unwrap();
    let boundary_model = independent_boundary_model(|context| source_model(source, context));
    let no_calls = BTreeMap::new();
    let boundary = IndependentBoundaryInput {
        call_targets: &no_calls,
        model: &boundary_model,
    };
    double_check_decoded(
        &instructions,
        size,
        Layout::of(&model),
        Some(&boundary),
        tampers,
    )
}

#[test]
fn incoming_stack_argument_loads_are_checked_against_the_independent_abi_layout() {
    let cases: Vec<(String, Vec<&str>, usize)> = vec![
        (scalar_source(7), vec!["movq 8(%rsp), %rax", "retq"], 1),
        (
            scalar_source(8),
            vec!["movq 8(%rsp), %rax", "movq 16(%rsp), %rcx", "retq"],
            2,
        ),
        (
            scalar_source(7),
            vec![
                "subq $16, %rsp",
                "movq 24(%rsp), %rax",
                "addq $16, %rsp",
                "retq",
            ],
            1,
        ),
        (
            scalar_source(7),
            vec!["movq 8(%rsp), %rax", "movq 8(%rsp), %rcx", "retq"],
            2,
        ),
    ];
    for (source, assembly, expected_loads) in cases {
        let report = synthetic_boundary_report(&source, &assembly, Tampers::default());
        assert!(report.mismatches.is_empty(), "{assembly:?}: {report:?}");
        assert!(
            !report
                .unchecked
                .iter()
                .any(|unchecked| unchecked.reason == "stack_argument_outside_reference"),
            "{assembly:?}: {report:?}"
        );
        assert_eq!(
            report
                .checked
                .iter()
                .filter(|checked| checked.mnemonic == "movq")
                .count(),
            expected_loads,
            "{assembly:?}: {report:?}"
        );
    }
}

#[test]
fn hidden_sret_pointer_shifts_the_independent_incoming_stack_layout() {
    let source = sret_source_with_parameters(6);
    let context = Context::new(&Config::new());
    let model = source_model(&source, &context).unwrap();
    assert!(matches!(
        Layout::of(&model).return_shape,
        ReturnShape::Sret {
            leaf_count: 4,
            qword_only: true,
        }
    ));
    assert_eq!(
        independent_stack_argument_leaves(&model),
        Ok(vec![(5, false)])
    );
    let report =
        synthetic_boundary_report(&source, &["movq 8(%rsp), %rax", "retq"], Tampers::default());
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "movq" && checked.operands == "8(%rsp), %rax"),
        "{report:?}"
    );
}

#[test]
fn independent_stack_layout_follows_declaration_order_across_integer_and_sse_classes() {
    let context = Context::new(&Config::new());
    let nine_floats = typed_scalar_source(&["f64"; 9]);
    let model = source_model(&nine_floats, &context).unwrap();
    assert_eq!(
        independent_stack_argument_leaves(&model),
        Ok(vec![(8, true)])
    );

    let mixed = typed_scalar_source(&[
        "i64", "i64", "i64", "i64", "i64", "i64", "i64", "f64", "f64", "f64", "f64", "f64", "f64",
        "f64", "f64", "f64",
    ]);
    let model = source_model(&mixed, &context).unwrap();
    assert_eq!(
        independent_stack_argument_leaves(&model),
        Ok(vec![(6, false), (15, true)])
    );
}

#[test]
fn tampered_incoming_stack_argument_load_is_a_mismatch() {
    let corrupt_load = boundary_tamper(|instruction, _, after| {
        if instruction.mnemonic == "movq" && instruction.operands == "8(%rsp), %rdi" {
            after.registers[7] = flip(&after.registers[7]);
        }
    });
    let report = synthetic_boundary_report(
        &scalar_source(7),
        &["movq 8(%rsp), %rdi", "retq"],
        Tampers {
            window: None,
            boundary: Some(&corrupt_load),
            boundary_before: None,
        },
    );
    assert!(
        report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.mnemonic == "movq"
                && mismatch
                    .observables
                    .iter()
                    .any(|label| label == "register %rdi")),
        "{report:?}"
    );
}

#[test]
fn invalid_or_writing_incoming_stack_argument_forms_fail_closed() {
    for assembly in [
        vec!["movq (%rsp), %rax", "retq"],
        vec!["movl 8(%rsp), %eax", "retq"],
        vec!["movq 7(%rsp), %rax", "retq"],
        vec!["movq 24(%rsp), %rax", "retq"],
        vec!["movq %rax, 8(%rsp)", "retq"],
        vec!["movq 8(%rsp,%rcx,8), %rax", "retq"],
    ] {
        let report = synthetic_boundary_report(&scalar_source(7), &assembly, Tampers::default());
        assert!(
            !report.unchecked.is_empty() || !report.mismatches.is_empty(),
            "{assembly:?}: {report:?}"
        );
        assert!(
            !report
                .checked
                .iter()
                .any(|checked| checked.mnemonic == "movq" && checked.operands.contains("(%rsp")),
            "{assembly:?}: {report:?}"
        );
    }

    let sse_source = typed_scalar_source(&["f64"; 9]);
    let report = synthetic_boundary_report(
        &sse_source,
        &["movq 8(%rsp), %rax", "retq"],
        Tampers::default(),
    );
    assert!(
        !report.unchecked.is_empty(),
        "integer load of an SSE-class spill must fail closed: {report:?}"
    );
}

#[test]
fn llvm17_seven_integer_argument_object_checks_the_incoming_stack_load() {
    let source = scalar_source(7);
    let ir = r#"
define i64 @helper(i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i64 %f, i64 %g) {
entry:
  %x = add i64 %g, 1
  ret i64 %x
}
"#;
    let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
    let listing = decoded(&bytes, address);
    let report = check_with_boundary(&bytes, address, &source, &targets, Tampers::default());
    assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
    assert!(
        !report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.reason == "stack_argument_outside_reference"),
        "{listing:?}: {report:?}"
    );
    assert!(
        report
            .checked
            .iter()
            .any(|checked| checked.mnemonic == "movq" && checked.operands.contains("(%rsp)")),
        "{listing:?}: {report:?}"
    );
}

#[test]
fn transfer_shaped_sret_signature_checks_the_spilled_amount_load() {
    let source = "struct Transfer { ok: bool, src: i64, dst: i64, house: i64 }\natom helper(src: i64, dst: i64, house: i64, dst_exists: bool, distinct_open: bool, amount: i64) -> Transfer requires: src >= 0; ensures: true; body: { Transfer { ok: false, src: src, dst: dst, house: house } };";
    let report = synthetic_boundary_report(
        source,
        &["movq %rdi, %rax", "movq 8(%rsp), %rdi", "retq"],
        Tampers::default(),
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(
        !report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.reason == "stack_argument_outside_reference"),
        "{report:?}"
    );
}

fn relation_of(report: &IndependentSemanticsReport, prefix: &str) -> Option<StepRelation> {
    let checked = report
        .checked
        .iter()
        .find(|checked| checked.mnemonic.starts_with(prefix))
        .unwrap_or_else(|| panic!("{prefix} not checked: {report:?}"));
    report.relations.get(&checked.offset).copied()
}

#[test]
fn window_checks_record_the_relation_each_step_was_compared_against() {
    let (instructions, size) = synthetic(&[
        "movq %rdi, %rax",
        "addq %rsi, %rax",
        "imulq %rsi, %rax",
        "movq %rsi, %rcx",
        "shlq $3, %rax",
        "shrq %cl, %rax",
        "incq %rax",
        "decq %rax",
        "negq %rax",
        "notq %rax",
        "xorq %rsi, %rax",
        "retq",
    ]);
    let report = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
    assert!(report.mismatches.is_empty(), "{report:?}");
    for (mnemonic, relation) in [
        ("movq", StepRelation::Exact),
        ("addq", StepRelation::Exact),
        ("imulq", StepRelation::Partial),
        ("shlq", StepRelation::Partial),
        ("shrq", StepRelation::Partial),
        ("incq", StepRelation::Partial),
        ("decq", StepRelation::Partial),
        ("negq", StepRelation::Exact),
        ("notq", StepRelation::Exact),
        ("xorq", StepRelation::Exact),
    ] {
        assert_eq!(relation_of(&report, mnemonic), Some(relation), "{mnemonic}");
    }
}

#[test]
fn llvm17_objects_derive_open_calls_and_partial_returns() {
    let mut released_argument_pops = 0;
    for (source, ir) in STAGE3_IR {
        let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
        let report = check_with_boundary(&bytes, address, source, &targets, Tampers::default());
        assert_eq!(report.status(), "checked_all", "{report:?}");
        assert_eq!(report.relations.len(), report.checked.len(), "{report:?}");
        assert_eq!(relation_of(&report, "retq"), Some(StepRelation::Partial));
        let families = observed_profile_families(&report);
        let has_call = report.checked.iter().any(|c| c.mnemonic == "callq");
        if has_call {
            assert_eq!(relation_of(&report, "callq"), Some(StepRelation::Open));
        }
        // Popping an outgoing argument word the callee may have overwritten.
        let released = report.checked.iter().any(|c| {
            c.mnemonic == "popq" && report.relations.get(&c.offset) == Some(&StepRelation::Open)
        });
        released_argument_pops += usize::from(released);
        for family in &families {
            let judgment =
                judge_observed_profile_extension(&report, &BTreeSet::from([*family]), &families);
            let conformance = judgment.conformance;
            assert!(conformance.side_conditions.inclusion_holds(), "{family:?}");
            let calls = *family == ProfileInstructionFamily::CallBoundary;
            assert_eq!(
                conformance.narrow.nondet_width,
                if (calls && has_call)
                    || (*family == ProfileInstructionFamily::MemoryAccess && released)
                {
                    ProfileNondetWidth::Unbounded
                } else {
                    ProfileNondetWidth::Deterministic
                },
                "{family:?} {report:?}"
            );
            if calls {
                assert_eq!(conformance.claim, ProfileTransferClaim::InclusionOnly);
            }
        }
    }
    assert!(released_argument_pops > 0);
}

#[test]
fn mismatched_or_unchecked_steps_derive_no_promise() {
    let (instructions, size) = synthetic(&["movq %rdi, %rax", "addq %rsi, %rax", "retq"]);
    let tamper = |instruction: &Instruction, state: &mut MachineState<'_>| {
        if instruction.mnemonic == "addq" {
            state.registers[0] = flip(&state.registers[0]);
        }
    };
    let tampered = double_check_decoded(
        &instructions,
        size,
        SCALAR,
        None,
        Tampers {
            window: Some(&tamper),
            boundary: None,
            boundary_before: None,
        },
    );
    assert!(!tampered.mismatches.is_empty());
    // Without a boundary input the return is unchecked.
    let unbounded = double_check_decoded(&instructions, size, SCALAR, None, Tampers::default());
    assert!(!unbounded.unchecked.is_empty());
    for (report, family) in [
        (&tampered, ProfileInstructionFamily::FiniteAlu),
        (&unbounded, ProfileInstructionFamily::CallBoundary),
    ] {
        let judgment = judge_observed_profile_extension(
            report,
            &BTreeSet::from([family]),
            &observed_profile_families(report),
        );
        assert_eq!(
            judgment.conformance.claim,
            ProfileTransferClaim::NotEstablished
        );
        assert_eq!(
            judgment.conformance.narrow.premise_evidence,
            ProfileEvidenceLevel::Unverified
        );
        assert_eq!(
            judgment.conformance.narrow.nondet_width,
            ProfileNondetWidth::Unbounded
        );
    }
}

#[test]
fn relocated_jumps_support_no_profile_claim() {
    let target = CallTarget {
        name: "callee".to_owned(),
        relocation_kind: crate::machine_tv::CallRelocationKind::ElfX86_64Plt32,
        relocation_size: 32,
        addend: -4,
    };
    for (jump, operand_offset) in [("jmp 0", 1), ("je 0", 2)] {
        let instruction = Instruction {
            offset: 8,
            mnemonic: jump.split_once(' ').unwrap().0.to_owned(),
            operands: "0".to_owned(),
        };
        let relocated = BTreeMap::from([(8 + operand_offset, target.clone())]);
        assert!(is_relocated_jump(&instruction, &relocated), "{jump}");
        assert!(!is_relocated_jump(&instruction, &BTreeMap::new()), "{jump}");
    }
    let (instructions, size) = synthetic(&["jmp 0", "retq"]);
    let targets = BTreeMap::from([(1, target)]);
    let context = Context::new(&Config::new());
    let model = scalar_model(&context, 1);
    let boundary_model = independent_boundary_model(|context| Some(scalar_model(context, 1)));
    let boundary = IndependentBoundaryInput {
        call_targets: &targets,
        model: &boundary_model,
    };
    let report = double_check_decoded(
        &instructions,
        size,
        Layout::of(&model),
        Some(&boundary),
        Tampers::default(),
    );
    assert!(
        report.checked.iter().any(|c| c.mnemonic == "jmp"),
        "{report:?}"
    );
    // The tail jump is a call boundary, so the agreeing `retq` cannot
    // carry that family alone.
    let families = observed_profile_families(&report);
    assert_eq!(
        families,
        BTreeSet::from([ProfileInstructionFamily::CallBoundary]),
        "{report:?}"
    );
    let judgment = judge_observed_profile_extension(&report, &families, &families);
    assert_eq!(judgment.narrow_instructions, 2);
    assert_eq!(
        judgment.conformance.claim,
        ProfileTransferClaim::NotEstablished
    );
    let jump = report.checked[0].offset;
    assert!(!report.extended_exact.contains_key(&jump), "{report:?}");
    assert!(!report.exact_step_offsets().contains(&jump), "{report:?}");
}

#[test]
fn branches_that_write_input_memory_are_mismatches() {
    for (assembly, jump) in [
        (&["jmp 0", "retq"][..], "jmp"),
        (
            &["cmpq %rsi, %rdi", "je 4", "movq %rdi, %rax", "retq"][..],
            "je",
        ),
    ] {
        let (instructions, size) = synthetic(assembly);
        let tamper = |instruction: &Instruction, state: &mut MachineState<'_>| {
            if instruction.mnemonic == jump {
                let context = state.input_memory.get_ctx();
                state.input_memory = state
                    .input_memory
                    .store(&BV::from_u64(context, 0, 64), &BV::from_u64(context, 1, 64));
            }
        };
        let report = double_check_decoded(
            &instructions,
            size,
            SCALAR,
            None,
            Tampers {
                window: Some(&tamper),
                boundary: None,
                boundary_before: None,
            },
        );
        assert!(
            report
                .mismatches
                .iter()
                .any(|mismatch| mismatch.mnemonic == jump
                    && mismatch
                        .observables
                        .iter()
                        .all(|label| label == "input_memory")),
            "{jump}: {report:?}"
        );
        assert!(report
            .checked
            .iter()
            .all(|checked| checked.mnemonic != jump));
    }
}

#[test]
fn llvm17_objects_make_frame_steps_exact_but_not_calls_or_returns() {
    let mut frame_mnemonics = BTreeSet::new();
    let mut released = 0;
    for (source, ir) in STAGE3_IR {
        let (address, bytes, targets) = compiled_function_with_targets(ir, "helper");
        let report = check_with_boundary(&bytes, address, source, &targets, Tampers::default());
        let exact = report.exact_step_offsets();
        for step in &report.checked {
            let relation = report.relations.get(&step.offset);
            match step.mnemonic.as_str() {
                "callq" | "retq" => assert!(!exact.contains(&step.offset), "{step:?}"),
                _ if step.family == IndependentSemanticsFamily::Frame => {
                    if relation == Some(&StepRelation::Exact) {
                        assert!(exact.contains(&step.offset), "{step:?}");
                        frame_mnemonics.insert(step.mnemonic.clone());
                    } else {
                        released += 1;
                        assert!(!exact.contains(&step.offset), "{step:?}");
                    }
                }
                _ => (),
            }
        }
        let observable = report.hardware_observable_steps();
        for step in &report.checked {
            if step.family == IndependentSemanticsFamily::Frame {
                assert!(!observable.contains_key(&step.offset), "{step:?}");
            }
        }
    }
    for mnemonic in ["pushq", "popq"] {
        assert!(
            frame_mnemonics.contains(mnemonic),
            "{mnemonic}: {frame_mnemonics:?}"
        );
    }
    assert!(released > 0);
}
