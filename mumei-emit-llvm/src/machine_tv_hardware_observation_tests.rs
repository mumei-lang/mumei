use super::*;

fn check(assembly: &[&str]) -> IndependentSemanticsReport {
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
    let layout = Layout {
        array: ArrayLayout::None,
        return_shape: ReturnShape::ScalarI64,
    };
    double_check_decoded(
        &instructions,
        4 * instructions.len() as u64,
        layout,
        None,
        Tampers::default(),
    )
}

fn exact_text(report: &IndependentSemanticsReport) -> Vec<String> {
    report
        .checked
        .iter()
        .filter(|step| report.exact_step_offsets().contains(&step.offset))
        .map(|step| {
            format!("{} {}", step.mnemonic, step.operands)
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// Register-only forms of every family a register snapshot can observe.
const OBSERVABLE: &[&str] = &[
    "movq %rdi, %rax",
    "movl %esi, %ecx",
    "movq $-1, %rdx",
    "movl $7, %r8d",
    "movabsq $81985529216486895, %r9",
    "movzbl %sil, %eax",
    "movzbq %dil, %rcx",
    "movsbl %sil, %edx",
    "movsbq %dil, %r10",
    "cltd",
    "cqto",
    "leaq (%rdi,%rsi), %rax",
    "leaq 8(%rdi,%rsi,4), %rcx",
    "addq %rsi, %rax",
    "addl %esi, %eax",
    "subq %rdx, %rcx",
    "subl $5, %ecx",
    "andq %rsi, %rax",
    "orl %esi, %eax",
    "xorq %rdx, %rax",
    "negq %rax",
    "negl %eax",
    "notq %rcx",
    "incq %rax",
    "decl %ecx",
    "cmpq %rsi, %rdi",
    "adcq %rdx, %rax",
    "cmpl %esi, %edi",
    "sbbq %rcx, %rax",
    "cmpq %rsi, %rdi",
    "sete %al",
    "setne %cl",
    "setl %dl",
    "setge %r8b",
    "setle %r9b",
    "setg %sil",
    "setb %dil",
    "setae %r10b",
    "setbe %r11b",
    "seta %al",
    "sets %cl",
    "setns %dl",
    "cmovel %esi, %eax",
    "cmovneq %rsi, %rax",
    "cmovlq %rdx, %rcx",
    "cmovaq %rdi, %r8",
    "testq %rdi, %rdi",
];

#[test]
fn register_forms_beyond_the_alu_slice_are_exact() {
    let report = check(OBSERVABLE);
    assert!(report.mismatches.is_empty(), "{report:?}");
    assert!(report.unchecked.is_empty(), "{report:?}");
    assert_eq!(exact_text(&report), OBSERVABLE, "{report:?}");
    assert_eq!(
        report.hardware_observable_steps().len(),
        OBSERVABLE.len(),
        "{report:?}"
    );
    for kind in [ExactStepForm::DataMove, ExactStepForm::FlagConsumer] {
        assert!(report.extended_exact.values().any(|form| *form == kind));
    }
    let view = report.exact_step_observation();
    assert!(view.is_exact);
    assert_eq!(view.replay.status, "not_performed");
    assert_eq!(view.hardware_observation, "not_observed");
}

#[test]
fn trapping_partial_and_memory_forms_never_become_exact() {
    for assembly in [
        "imulq %rsi, %rax",
        "shlq $3, %rax",
        "shrq %cl, %rax",
        "idivq %rsi",
        "divq %rsi",
        "movq (%rdi), %rax",
        "movq (%rdi,%rsi,8), %rax",
        "leal -1(%rdi), %eax",
        "retq",
    ] {
        let report = check(&["movq %rdi, %rax", "cqto", assembly]);
        let view = report.exact_step_observation();
        assert_eq!(view.unsupported_steps, 1, "{assembly}: {report:?}");
        assert_eq!(view.exact_steps, 2, "{assembly}: {report:?}");
        assert!(!view.is_exact, "{assembly}");
        assert!(!report.extended_exact.contains_key(&8), "{assembly}");
    }
}

#[test]
fn extended_forms_need_an_exact_relation_and_no_failure() {
    let mut report = check(&["movq %rdi, %rax"]);
    for relation in [StepRelation::Partial, StepRelation::Open] {
        report.relations.insert(0, relation);
        assert_eq!(report.exact_step_observation().exact_steps, 0);
    }
    report.relations.clear();
    assert_eq!(report.exact_step_observation().exact_steps, 0);

    report.relations.insert(0, StepRelation::Exact);
    report.mismatches.push(IndependentSemanticsMismatch {
        offset: 0,
        mnemonic: "movq".to_owned(),
        operands: "%rdi, %rax".to_owned(),
        family: IndependentSemanticsFamily::IntegerAlu,
        observables: vec!["register %rax".to_owned()],
    });
    assert_eq!(report.exact_step_observation().exact_steps, 0);
    assert!(report.hardware_observable_steps().is_empty());
}

fn state(rax: u64, rsi: u64) -> HardwareState {
    let mut state = HardwareState::default();
    state.registers[0] = rax;
    state.registers[6] = rsi;
    state
}

fn observation(
    offset: u64,
    instruction: &str,
    before: HardwareState,
    after: HardwareState,
) -> HardwareStepObservation {
    HardwareStepObservation {
        offset,
        instruction: instruction.to_owned(),
        before,
        after,
        branch_taken: None,
    }
}

#[test]
fn replay_compares_registers_and_modeled_flags() {
    let report = check(&["addq %rsi, %rax", "movq %rsi, %rax"]);
    let before = state(u64::MAX, 1);
    let mut after = state(0, 1);
    after.cf = true;
    after.zf = true;
    let add = observation(0, "addq %rsi, %rax", before, after);
    let replay = report
        .replay_hardware_observations(std::slice::from_ref(&add))
        .unwrap();
    assert!(replay.mismatches.is_empty(), "{replay:?}");

    let mut view = report.exact_step_observation();
    replay.apply(&mut view);
    assert_eq!(view.hardware_observation, "reported_agreement_partial");
    assert_eq!(view.replay.status, "reference_replay_agreed");
    assert_eq!(view.replay.steps, 1);
    assert_eq!(view.reachability.status, "not_performed");

    let mov = observation(4, "movq %rsi, %rax", before, state(1, 1));
    let mut view = report.exact_step_observation();
    report
        .replay_hardware_observations(&[add.clone(), mov])
        .unwrap()
        .apply(&mut view);
    assert_eq!(view.hardware_observation, "reported_agreement");
    assert_eq!(view.replay.steps, 2);

    let mut wrong = add.clone();
    wrong.after.registers[0] = 1;
    wrong.after.registers[15] = 9;
    wrong.after.cf = false;
    wrong.after.of = true;
    let replay = report.replay_hardware_observations(&[add, wrong]).unwrap();
    assert_eq!(
        replay.mismatches[0].observables,
        ["register %rax", "register %r15", "flag cf", "flag of"]
    );
    let mut view = report.exact_step_observation();
    replay.apply(&mut view);
    assert_eq!(view.hardware_observation, "reported_mismatch");
    assert_eq!(view.replay.status, "reference_replay_mismatch");
    assert_eq!(view.replay.steps, 0);
}

#[test]
fn replay_requires_logic_forms_to_clear_carry_and_overflow() {
    for text in [
        "andq %rsi, %rax",
        "orq %rsi, %rax",
        "xorq %rsi, %rax",
        "testq %rsi, %rax",
    ] {
        let report = check(&[text]);
        let mut before = state(5, 5);
        (before.cf, before.of) = (true, true);
        let mut after = state(if text.starts_with("xor") { 0 } else { 5 }, 5);
        after.zf = text.starts_with("xor");
        let replay = |after| {
            report
                .replay_hardware_observations(&[observation(0, text, before, after)])
                .unwrap()
        };
        assert!(replay(after).mismatches.is_empty(), "{text}");
        (after.cf, after.of) = (true, true);
        assert_eq!(
            replay(after).mismatches[0].observables,
            ["flag cf", "flag of"],
            "{text}"
        );
    }
}

#[test]
fn replay_rejects_observations_that_do_not_bind() {
    let report = check(&["movq %rdi, %rax", "imulq %rsi, %rax"]);
    let zero = HardwareState::default();
    let good = observation(0, "movq %rdi, %rax", zero, zero);
    let mut branch = good.clone();
    branch.branch_taken = Some(false);
    for bad in [
        observation(0, "movq %rsi, %rax", zero, zero),
        observation(4, "imulq %rsi, %rax", zero, zero),
        observation(8, "movq %rdi, %rax", zero, zero),
        branch,
    ] {
        assert!(
            report
                .replay_hardware_observations(std::slice::from_ref(&bad))
                .is_err(),
            "{bad:?}"
        );
    }
    let mut view = report.exact_step_observation();
    let unchanged = view.clone();
    report
        .replay_hardware_observations(&[])
        .unwrap()
        .apply(&mut view);
    assert_eq!(view, unchanged);
}

#[test]
fn rsp_based_addresses_are_exact_but_not_observable() {
    let report = check(&["leaq 8(%rsp), %rax", "leaq 8(%rbp), %rax"]);
    assert_eq!(report.exact_step_observation().exact_steps, 2, "{report:?}");
    assert_eq!(
        report
            .hardware_observable_steps()
            .into_keys()
            .collect::<Vec<_>>(),
        [4]
    );
    let zero = HardwareState::default();
    let mut after = zero;
    after.registers[0] = 8;
    let from_rsp = observation(0, "leaq 8(%rsp), %rax", zero, after);
    assert!(report.replay_hardware_observations(&[from_rsp]).is_err());
}

#[test]
fn replay_checks_the_branch_outcome_and_untouched_state() {
    let report = check(&[
        "cmpq %rsi, %rdi",
        "je 4",
        "movq %rdi, %rax",
        "movq %rsi, %rax",
    ]);
    let mut before = HardwareState::default();
    before.zf = true;
    let mut taken = observation(4, "je 4", before, before);
    taken.branch_taken = Some(true);
    let replay = |observation: &HardwareStepObservation| {
        report.replay_hardware_observations(std::slice::from_ref(observation))
    };
    assert!(replay(&taken).unwrap().mismatches.is_empty());

    let mut wrong = taken.clone();
    wrong.branch_taken = Some(false);
    wrong.after.zf = false;
    wrong.after.registers[7] = 1;
    assert_eq!(
        replay(&wrong).unwrap().mismatches[0].observables,
        ["branch_taken", "register %rdi", "flag zf"]
    );

    let mut missing = taken.clone();
    missing.branch_taken = None;
    assert!(replay(&missing).is_err());
}

/// The reference replay against this CPU, over every observable form.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn replay_agrees_with_this_cpu_for_every_observable_form() {
    let conditions = [
        "e", "ne", "s", "ns", "l", "ge", "le", "g", "b", "ae", "be", "a",
    ];
    let mut reports = vec![check(OBSERVABLE)];
    reports.extend(conditions.iter().map(|condition| {
        check(&[
            "cmpq %rsi, %rdi",
            &format!("j{condition} 4"),
            "movq %rdi, %rax",
            "movq %rsi, %rax",
        ])
    }));
    for report in &reports[1..] {
        assert_eq!(report.hardware_observable_steps().len(), 4, "{report:?}");
        assert_eq!(report.extended_exact.get(&4), Some(&ExactStepForm::Branch));
    }

    let functions = reports
        .iter()
        .enumerate()
        .map(|(index, report)| {
            let steps = report
                .hardware_observable_steps()
                .into_iter()
                .map(|(offset, instruction)| {
                    serde_json::json!({"offset": offset, "instruction": instruction})
                })
                .collect::<Vec<_>>();
            (
                format!("f{index:02}"),
                serde_json::json!({"exact_step_observation": {
                    "object_sha256": "0".repeat(64),
                    "observable_steps": steps,
                }}),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let directory = tempfile::tempdir().unwrap();
    let descriptor = directory.path().join("descriptor.json");
    let output = directory.path().join("observation.json");
    std::fs::write(
        &descriptor,
        serde_json::json!({"independent_semantics": {"functions": functions}}).to_string(),
    )
    .unwrap();
    let status = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../scripts/observe_hardware_steps.py"
        ))
        .arg(&descriptor)
        .arg("--output")
        .arg(&output)
        .args(["--samples", "24"])
        .status()
        .unwrap();
    assert!(status.success());
    let document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();

    let parse = |state: &serde_json::Value| {
        let mut parsed = HardwareState::default();
        for (name, index) in HARDWARE_REGISTERS {
            let hex = state["registers"][name].as_str().unwrap();
            parsed.registers[index] = u64::from_str_radix(&hex[2..], 16).unwrap();
        }
        let flag = |name: &str| state["flags"][name].as_bool().unwrap();
        (parsed.cf, parsed.zf, parsed.sf, parsed.of) =
            (flag("cf"), flag("zf"), flag("sf"), flag("of"));
        parsed
    };
    let mut replayed = 0;
    for (index, report) in reports.iter().enumerate() {
        let observations = document["observations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["function"] == format!("f{index:02}"))
            .map(|entry| HardwareStepObservation {
                offset: entry["offset"].as_u64().unwrap(),
                instruction: entry["instruction"].as_str().unwrap().to_owned(),
                before: parse(&entry["before"]),
                after: parse(&entry["after"]),
                branch_taken: entry["branch_taken"].as_bool(),
            })
            .collect::<Vec<_>>();
        let replay = report.replay_hardware_observations(&observations).unwrap();
        assert!(replay.mismatches.is_empty(), "{report:?}: {replay:?}");
        assert_eq!(
            replay.observed_offsets.len(),
            report.hardware_observable_steps().len()
        );
        replayed += replay.observed_offsets.len();
    }
    assert_eq!(replayed, OBSERVABLE.len() + 4 * conditions.len());
}
