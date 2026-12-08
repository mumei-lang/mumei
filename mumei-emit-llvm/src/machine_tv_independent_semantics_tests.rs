use super::*;
use crate::machine_tv::tests::compiled_function_with_targets;

fn scalar_model<'ctx>(context: &'ctx Context, parameters: usize) -> PureI64Body<'ctx> {
    let parameters = (0..parameters)
        .map(|index| format!("p{index}: i64"))
        .collect::<Vec<_>>()
        .join(", ");
    encode_pure_i64_module(
        &format!("atom helper({parameters}) -> i64 requires: true; ensures: true; body: {{ 0 }};"),
        context,
        true,
        RefinedAdmission::CompositeV26,
    )
    .unwrap()
    .pop()
    .unwrap()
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
    scalar_return: true,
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
fn required_double_check_passes_on_llvm17_objects_for_covered_families() {
    let context = Context::new(&Config::new());
    let mut seen = BTreeSet::new();
    for ir in COVERED_IR {
        let (address, bytes) = compiled(ir);
        let model = scalar_model(&context, 3);
        let report = double_check_independent_semantics(&bytes, address, Some(&model));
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
            array: ArrayLayout::LengthRdiPointerRsi,
            scalar_return: true,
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
        let report = double_check_decoded(&instructions, size, layout, None);
        assert!(report.mismatches.is_empty(), "{:?}", report.mismatches);
        for unchecked in &report.unchecked {
            assert!(
                matches!(
                    unchecked.reason,
                    "flag_producer_outside_reference" | "outside_covered_families"
                ),
                "{unchecked:?}"
            );
        }
        checked += report.checked.len();
        seen.extend(families(&report));
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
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
    let report = double_check_decoded(&instructions, bytes.len() as u64, SCALAR, Some(&tamper));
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
    let report = double_check_decoded(&instructions, bytes.len() as u64, SCALAR, Some(&flip_flags));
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
    let report = double_check_decoded(&instructions, bytes.len() as u64, SCALAR, Some(&invert));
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
fn instructions_outside_the_covered_set_fail_closed_only_in_required_mode() {
    let (address, bytes, _) = compiled_function_with_targets(
        r#"
declare i64 @callee(i64)

define i64 @helper(i64 %a, i64 %b) {
entry:
  %s = add i64 %a, %b
  %r = call i64 @callee(i64 %s)
  %t = add i64 %r, 1
  ret i64 %t
}
"#,
        "helper",
    );
    let context = Context::new(&Config::new());
    let model = scalar_model(&context, 2);
    let report = double_check_independent_semantics(&bytes, address, Some(&model));
    let listing = decoded(&bytes, address);
    assert!(report.mismatches.is_empty(), "{listing:?}: {report:?}");
    assert!(
        report
            .unchecked
            .iter()
            .any(|unchecked| unchecked.mnemonic == "callq"
                && unchecked.reason == "outside_covered_families"),
        "{listing:?}: {report:?}"
    );
    assert!(
        report
            .unchecked
            .iter()
            .all(|unchecked| unchecked.reason == "outside_covered_families"),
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
    );
    assert_eq!(advisory.0, FunctionOutcome::Equivalent);
    assert_eq!(advisory.1.unwrap().unchecked, report.unchecked);
}

#[test]
fn store_frame_and_uncovered_forms_report_explicit_reasons() {
    let (instructions, size) = synthetic(&[
        "movq %rax, (%rdi)",
        "movq 8(%rsp), %rax",
        "leaq (%rdi,%rsi), %rax",
        "sete %al",
        "addw %si, %di",
        "jmpq *%rax",
        "retq",
    ]);
    let report = double_check_decoded(&instructions, size, SCALAR, None);
    let reasons = report
        .unchecked
        .iter()
        .map(|unchecked| (unchecked.mnemonic.as_str(), unchecked.reason))
        .collect::<Vec<_>>();
    assert_eq!(
        reasons,
        [
            ("movq", "store_lift_prohibited"),
            ("movq", "frame_memory_outside_reference"),
            ("leaq", "outside_covered_families"),
            ("sete", "flag_producer_outside_reference"),
            ("addw", "outside_covered_families"),
            ("jmpq", "outside_covered_families"),
        ]
    );
    assert_eq!(report.checked.len(), 1, "{report:?}");
    let without_scalar_return = double_check_decoded(
        &instructions[6..],
        size,
        Layout {
            array: ArrayLayout::None,
            scalar_return: false,
        },
        None,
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
    let report = double_check_decoded(&instructions, size, SCALAR, None);
    let unchecked = report
        .unchecked
        .iter()
        .map(|unchecked| (unchecked.mnemonic.as_str(), unchecked.reason))
        .collect::<Vec<_>>();
    assert_eq!(
        unchecked,
        [
            ("setl", "flag_producer_outside_reference"),
            ("setb", "flag_producer_outside_reference"),
        ]
    );
    assert!(report.mismatches.is_empty(), "{report:?}");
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
            ),
            (outcome, None)
        );
    }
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
        );
        assert_eq!(after, outcome);
        assert!(report.is_some());
    }
}
