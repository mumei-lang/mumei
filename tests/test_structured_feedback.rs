use std::process::Command;

use mumei_core::reconstruction_loss::ReconstructionLoss;
use mumei_core::structured_feedback::{
    classify_outcome, feedback_instruction_for_error_type, Location, OutcomeClass, OutcomeEvidence,
    StructuredFeedback, STATUS_VERIFICATION_FAILED, STATUS_VERIFICATION_PASSED,
};
use serde_json::Value;

#[test]
fn structured_feedback_json_roundtrip_preserves_schema() {
    let feedback = StructuredFeedback {
        status: STATUS_VERIFICATION_FAILED.to_string(),
        error_type: Some("postcondition_violated".to_string()),
        location: Some(Location {
            file: "main.mm".to_string(),
            line: 12,
        }),
        reconstruction_loss: Some(ReconstructionLoss::from_counter_example(
            "result > 10",
            std::collections::HashMap::from([("x".to_string(), Value::Number(5.into()))]),
        )),
        feedback_instruction: "Fix the body to satisfy `ensures`.".to_string(),
        outcome_class: OutcomeClass::Refuted,
        raw_reason: Some("Postcondition violated.".into()),
        violated_constraints: Vec::new(),
        failed_clause: None,
        failed_clause_label: None,
        failure_triage: None,
    };

    let encoded = feedback.to_json().expect("serialize structured feedback");
    let decoded = StructuredFeedback::from_json(&encoded).expect("parse structured feedback");

    assert_eq!(decoded.status, STATUS_VERIFICATION_FAILED);
    assert_eq!(
        decoded.error_type.as_deref(),
        Some("postcondition_violated")
    );
    assert_eq!(decoded.location.as_ref().map(|loc| loc.line), Some(12));
    assert!(decoded.reconstruction_loss.is_some());
    assert!(decoded.feedback_instruction.contains("ensures"));
    assert_eq!(decoded.outcome_class, OutcomeClass::Refuted);
    assert_eq!(
        decoded.raw_reason.as_deref(),
        Some("Postcondition violated.")
    );
    let old_payload: Value = serde_json::json!({
        "status": "verification_failed", "error_type": null, "location": null,
        "reconstruction_loss": null, "feedback_instruction": "Review the report.",
    });
    let old_feedback: StructuredFeedback = serde_json::from_value(old_payload).unwrap();
    assert_eq!(old_feedback.outcome_class, OutcomeClass::Unknown);
    assert!(old_feedback.raw_reason.is_none());
    assert!(old_feedback.failure_triage.is_none());

    let schema = StructuredFeedback::json_schema();
    assert_eq!(schema["title"], "MumeiStructuredFeedback");
    assert!(schema["required"]
        .as_array()
        .unwrap()
        .contains(&Value::String("feedback_instruction".to_string())));
    assert!(schema["properties"]["status"]["enum"]
        .as_array()
        .unwrap()
        .contains(&Value::String(STATUS_VERIFICATION_PASSED.to_string())));
}

#[test]
fn structured_feedback_from_report_extracts_loss_and_instruction() {
    let report = serde_json::json!({
        "status": "failed",
        "failure_type": "postcondition_violated",
        "counterexample": {"x": "5"},
        "span": {"file": "main.mm", "line": 7},
        "semantic_feedback": {
            "reconstruction_loss": {
                "violated_property": "result > 10",
                "counter_example": {"x": "5"},
                "loss_vector": [5.0]
            }
        }
    });

    let feedback = StructuredFeedback::from_report(&report);

    assert_eq!(feedback.status, STATUS_VERIFICATION_FAILED);
    assert_eq!(
        feedback.error_type.as_deref(),
        Some("postcondition_violated")
    );
    assert_eq!(
        feedback.location.as_ref().map(|loc| loc.file.as_str()),
        Some("main.mm")
    );
    assert!(feedback.reconstruction_loss.is_some());
    assert!(feedback.feedback_instruction.contains("ensures"));
    assert!(feedback.feedback_instruction.contains("x"));
}

#[test]
fn structured_feedback_maps_effect_reports_to_effect_not_allowed() {
    let report = serde_json::json!({
        "status": "failed",
        "violation_type": "effect_mismatch",
        "effect_violation": {
            "required_effect": "FileWrite",
            "declared_effects": ["Log"]
        }
    });

    let feedback = StructuredFeedback::from_report(&report);

    assert_eq!(feedback.status, STATUS_VERIFICATION_FAILED);
    assert_eq!(feedback.error_type.as_deref(), Some("effect_not_allowed"));
    assert!(feedback.feedback_instruction.contains("FileWrite"));
}

#[test]
fn violation_types_generate_actionable_instructions() {
    let cases = [
        ("division_by_zero", "divisor"),
        ("linearity_violated", "linear"),
        ("invariant_violated", "contradictory"),
        ("postcondition_violated", "ensures"),
        ("precondition_violated", "requires"),
        ("temporal_effect_violated", "state"),
        ("effect_not_allowed", "Effect"),
        ("trait_law_violated", "trait law"),
        ("exhaustiveness_failed", "missing cases"),
        ("resource_conflict", "Resource"),
    ];

    for (failure_type, expected) in cases {
        let instruction = feedback_instruction_for_error_type(failure_type, None);
        assert!(
            instruction.contains(expected),
            "{failure_type} instruction `{instruction}` did not contain `{expected}`"
        );
    }
}

#[test]
fn verify_emit_structured_feedback_writes_failure_json() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let dir =
        std::env::temp_dir().join(format!("mumei_structured_feedback_{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale structured feedback dir");
    }
    std::fs::create_dir_all(&dir).expect("create structured feedback dir");
    let fixture = dir.join("main.mm");
    let output_path = dir.join("structured_feedback.json");
    let report_dir = dir.join("report");
    std::fs::write(
        &fixture,
        r#"
atom bad(x: i64) -> i64
requires: x == 5;
ensures: result > 10;
body: { x + 1 };
"#,
    )
    .expect("write structured feedback fixture");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--disable-spurious-detection")
        .arg("--emit")
        .arg("structured-feedback")
        .arg("--output")
        .arg(&output_path)
        .arg("--report-dir")
        .arg(&report_dir)
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .expect("run mumei verify --emit structured-feedback");

    assert!(
        !output.status.success(),
        "failing fixture should return nonzero\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output_path.exists(), "expected structured feedback JSON");

    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&output_path).expect("read output json"))
            .expect("parse output json");
    assert_eq!(payload["status"], STATUS_VERIFICATION_FAILED);
    assert_eq!(payload["error_type"], "postcondition_violated");
    assert!(payload["reconstruction_loss"]["violated_property"].is_string());
    assert!(payload["feedback_instruction"]
        .as_str()
        .unwrap()
        .contains("ensures"));

    let report: Value =
        serde_json::from_str(&std::fs::read_to_string(report_dir.join("report.json")).unwrap())
            .expect("parse report json");
    assert_eq!(
        report["structured_feedback"]["status"],
        STATUS_VERIFICATION_FAILED
    );
    assert_eq!(report["failure_type"], "postcondition_violated");
    assert!(report["counterexample"].is_object());
    assert_eq!(report["outcome_class"], "refuted");
    assert_eq!(payload["outcome_class"], "refuted");
    assert_eq!(payload["raw_reason"], report["reason"]);
}

#[test]
fn verify_reports_encoding_errors_without_counterexamples() {
    let dir = tempfile::tempdir().expect("create test directory");
    let bin = env!("CARGO_BIN_EXE_mumei");
    for (name, signature, clauses, reason) in [
        ("requires", "x: i64", "requires: absent > 0 && absent < 0; ensures: true; body: x;", "unresolved name(s) in requires: absent"),
        ("ensures", "x: i64", "requires: true; ensures: result == absent; body: x;", "unresolved name(s) in ensures: absent"),
        ("body", "x: i64", "requires: true; ensures: true; body: absent;", "unresolved variable(s) in body: absent"),
        ("invariant", "x: i64", "requires: true; ensures: true; invariant: absent > 0; body: x;", "unresolved name(s) in invariant: absent"),
        ("decreases", "x: i64", "requires: x >= 0; ensures: result >= 0; decreases: absent; body: if x == 0 { 0 } else { bad_decreases(x - 1) };", "references 'absent' which is not a parameter"),
        ("function", "x: i64", "requires: true; ensures: true; body: absent(x);", "Unknown function: absent"),
        ("field", "x: Record", "requires: true; ensures: result == x.absent; body: 0;", "Struct 'Record' has no field named 'absent'"),
        ("field_tautology", "x: Record", "requires: true; ensures: x.absent == x.absent; body: 0;", "Struct 'Record' has no field named 'absent'"),
        ("sort", "x: i64", "requires: true; ensures: x + 1; body: x;", "must lower to boolean"),
        ("literal", "x: i64", r#"requires: true; ensures: "sum/count are only supported in the Int encoding"; body: x;"#, "must lower to boolean"),
    ] {
        let fixture = dir.path().join(format!("{name}.mm"));
        std::fs::write(
            &fixture,
            format!("struct Record {{ value: i64 }}\natom bad_{name}({signature}) -> i64\n{clauses}\n"),
        )
        .expect("write encoding-error fixture");
        let report_dir = dir.path().join(name);
        let feedback_path = dir.path().join(format!("{name}.feedback.json"));
        let output = Command::new(bin)
            .args(["verify", "--json", "--emit", "structured-feedback", "--output"])
            .arg(&feedback_path)
            .arg("--report-dir")
            .arg(&report_dir)
            .arg(&fixture)
            .current_dir(dir.path())
            .output()
            .expect("run verify on encoding-error fixture");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{name}: {stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        let verify_json: Value = serde_json::from_str(&stdout).expect("parse verify JSON");
        let report: Value =
            serde_json::from_slice(&std::fs::read(report_dir.join("report.json")).unwrap()).unwrap();
        for payload in [&verify_json, &report] {
            assert_eq!(payload["failure_type"], "encoding_error", "{name}: {payload}");
            assert_eq!(payload["semantic_feedback"]["failure_type"], "encoding_error", "{name}: {payload}");
            assert!(payload["reason"].as_str().unwrap().contains(reason), "{name}: {payload}");
            assert!(payload.get("counterexample").is_none(), "{name}: {payload}");
            assert!(payload["semantic_feedback"].get("counter_example").is_none(), "{name}: {payload}");
            assert_eq!(payload["outcome_class"], "encoding_error", "{name}: {payload}");
            assert_eq!(payload["raw_reason"], payload["reason"], "{name}: {payload}");
        }
        assert_eq!(verify_json["exit_code"], 1, "{name}: {verify_json}");
        assert!(verify_json["diagnostics"].as_array().unwrap().iter().any(|diagnostic| {
            diagnostic["failure_type"] == "encoding_error"
                && diagnostic["tags"].as_array().is_some_and(|tags| tags.iter().any(|tag| tag == "z3_skipped"))
        }), "{name}: {verify_json}");
        let feedback: Value =
            serde_json::from_slice(&std::fs::read(&feedback_path).unwrap()).unwrap();
        assert_eq!(feedback, report["structured_feedback"], "{name}: {report}");
        assert_eq!(feedback["status"], STATUS_VERIFICATION_FAILED, "{name}: {feedback}");
        assert_eq!(feedback["error_type"], "encoding_error", "{name}: {feedback}");
        assert_eq!(feedback["outcome_class"], "encoding_error", "{name}: {feedback}");
        assert!(feedback["reconstruction_loss"].is_null(), "{name}: {feedback}");
        assert!(feedback["feedback_instruction"].as_str().unwrap().contains("unresolved names"), "{name}: {feedback}");
    }
}

#[test]
fn legacy_outcome_inputs_map_to_normalized_classes() {
    use OutcomeClass as Class;
    for (class, failure_types) in [
        (
            Class::Refuted,
            &[
                "postcondition_violated",
                "precondition_violated",
                "division_by_zero",
                "trait_law_violated",
                "termination_measure_violation",
                "linearity_violated",
                "exhaustiveness_failed",
                "effect_not_allowed",
                "temporal_effect_violated",
                "resource_conflict",
                "shift_out_of_range",
                "division_overflow",
                "cover_unreachable",
                "invariant_violated",
            ][..],
        ),
        (
            Class::ContradictorySpec,
            &["requires_unsat", "ensures_unsat", "spec_contradiction"],
        ),
        (Class::Vacuous, &["vacuous"]),
        (Class::Timeout, &["timeout"]),
        (
            Class::ResourceLimit,
            &["resource_limit", "constraint_budget_exceeded"],
        ),
        (
            Class::UnsupportedFragment,
            &["unverifiable", "unsupported_fragment"],
        ),
        (
            Class::EncodingError,
            &["encoding_error", "spec_lowering_failed", "spec_not_boolean"],
        ),
        (
            Class::Unknown,
            &["unknown", "spurious_candidate", "future_failure_type"],
        ),
    ] {
        for kind in failure_types {
            let report = serde_json::json!({
                "status": "failed", "failure_type": kind, "reason": "Retain this raw diagnostic.",
            });
            let feedback = StructuredFeedback::from_report(&report);
            assert_eq!(feedback.outcome_class, class, "{kind}");
            assert_eq!(feedback.raw_reason.as_deref(), report["reason"].as_str());
        }
    }
    for (reason, class) in [
        ("timeout", Class::Timeout),
        ("max. resource limit exceeded", Class::ResourceLimit),
        ("rlimit", Class::ResourceLimit),
        (
            "smt tactic failed to show goal to be sat/unsat (incomplete (theory arithmetic))",
            Class::UnsupportedFragment,
        ),
        (
            "(incomplete (theory quantifiers))",
            Class::UnsupportedFragment,
        ),
        ("canceled", Class::Unknown),
        ("", Class::Unknown),
    ] {
        assert_eq!(
            classify_outcome(OutcomeEvidence::SolverUnknown {
                reason,
                timeout_configured: false
            }),
            class,
            "{reason}"
        );
    }
    assert_eq!(
        classify_outcome(OutcomeEvidence::FailureType(None)),
        Class::Unknown
    );
    assert_eq!(
        classify_outcome(OutcomeEvidence::EncodingError),
        Class::EncodingError
    );
    assert_eq!(
        classify_outcome(OutcomeEvidence::UnsupportedFragment),
        Class::UnsupportedFragment
    );
}

#[test]
fn solver_rlimit_reason_is_recognized() {
    let context = z3::Context::new(&z3::Config::new());
    let solver = z3::Solver::new(&context);
    let mut params = z3::Params::new(&context);
    params.set_u32("rlimit", 1);
    solver.set_params(&params);
    let x = z3::ast::Int::new_const(&context, "x");
    use z3::ast::Ast;
    solver.assert(&x._eq(&z3::ast::Int::from_i64(&context, 7)));
    assert_eq!(solver.check(), z3::SatResult::Unknown);
    let reason = solver.get_reason_unknown().expect("Z3 reason");
    assert_eq!(
        classify_outcome(OutcomeEvidence::SolverUnknown {
            reason: &reason,
            timeout_configured: false
        }),
        OutcomeClass::ResourceLimit,
        "{reason}"
    );
}

#[test]
fn verify_distinguishes_contradictory_requires_from_solver_timeout() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source, class) in [
        ("contradictory", "atom bad(x: i64) -> i64 requires: x > 0 && x < 0; ensures: true; body: x;", "contradictory_spec"),
        ("timeout", "atom fermat3(x: i64, y: i64, z: i64) -> i64 requires: x > 0 && y > 0 && z > 0; ensures: x * x * x + y * y * y != z * z * z; body: 0;", "timeout"),
    ] {
        let input = dir.path().join(format!("{name}.mm"));
        let report_dir = dir.path().join(name);
        let feedback_path = dir.path().join(format!("{name}.json"));
        std::fs::write(&input, source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(["verify", "--json", "--solver-timeout", "50", "--emit", "structured-feedback", "--output"])
            .arg(&feedback_path)
            .arg("--report-dir").arg(&report_dir)
            .arg(&input)
            .current_dir(dir.path())
            .output().unwrap();
        let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
        let feedback: Value = serde_json::from_slice(&std::fs::read(feedback_path).unwrap()).unwrap();
        assert_eq!(out.status.code(), payload["exit_code"].as_i64().map(|code| code as i32), "{payload:#}");
        assert_eq!(payload["outcome_class"], class, "{payload:#}");
        assert_eq!(feedback["outcome_class"], class, "{feedback:#}");
        assert_eq!(feedback["raw_reason"], payload["raw_reason"]);
        if name == "timeout" {
            assert!(matches!(feedback["raw_reason"].as_str(), Some("timeout" | "canceled" | "cancelled")));
        } else {
            assert_eq!(feedback["raw_reason"], payload["reason"]);
        }
    }
}

#[test]
fn verify_json_summarizes_distinct_rejection_classes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mixed.mm");
    std::fs::write(
        &input,
        "type NonNegative = i64 where v >= 0;\n\
         atom bad(x: i64) -> i64 requires: x > 0 && x < 0; ensures: true; body: x;\n\
         atom wrong(x: NonNegative) -> i64 ensures \"increments input\": result == x + 1; body: x;",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "--json"])
        .arg(input)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{payload:#}");
    assert_eq!(payload["outcome_class"], "unknown", "{payload:#}");
    assert_eq!(payload["atom"], "wrong");
    assert_eq!(payload["failure_type"], "postcondition_violated");
    assert_eq!(payload["failed_clause"], "result == x + 1");
    assert_eq!(payload["failed_clause_label"], "increments input");
    assert_eq!(payload["structured_feedback"]["outcome_class"], "refuted");
    let constraints = &payload["semantic_feedback"]["violated_constraints"];
    assert_eq!(constraints[0]["constraint"], "v >= 0");
    let atoms = payload["atom_feedback"].as_array().unwrap();
    assert_eq!(atoms.len(), 2);
    assert!(atoms
        .iter()
        .any(|atom| atom["outcome_class"] == "contradictory_spec"));
    let refuted = atoms
        .iter()
        .find(|atom| atom["outcome_class"] == "refuted")
        .unwrap();
    assert_eq!(refuted["failed_clause"], payload["failed_clause"]);
    assert_eq!(
        refuted["failed_clause_label"],
        payload["failed_clause_label"]
    );
    assert_eq!(&refuted["violated_constraints"], constraints);
}

#[test]
fn finite_field_feedback_reports_an_unproved_obligation() {
    assert_finite_field_feedback(false);
}

#[test]
fn finite_field_feedback_reports_lean_verified_acceptance() {
    if std::env::var_os("MUMEI_LEAN_PATH").is_none()
        || !Command::new("lake")
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success())
    {
        eprintln!("Skipping live Lean verification; set MUMEI_LEAN_PATH and put lake on PATH.");
        return;
    }
    assert_finite_field_feedback(true);
}

fn assert_finite_field_feedback(escalate: bool) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("finite_field.mm");
    let feedback_path = dir.path().join("feedback.json");
    std::fs::write(
        &input,
        "atom ff_zero_eq_zero(p: i64) -> i64 requires: p > 0; \
         ensures: ff_eq(result, 0, p); body: ff_zero(p);",
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
    cmd.args(["verify", "--json"]);
    if escalate {
        cmd.arg("--escalate-lean");
    }
    let out = cmd
        .args(["--emit", "structured-feedback", "--output"])
        .arg(&feedback_path)
        .arg(input)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
    let feedback: Value = serde_json::from_slice(&std::fs::read(feedback_path).unwrap()).unwrap();
    assert_eq!(feedback["outcome_class"], payload["outcome_class"]);
    if escalate {
        assert_eq!(out.status.code(), Some(0), "{payload:#}");
        assert_eq!(feedback["status"], "verification_passed");
        assert_eq!(feedback["outcome_class"], "passed");
        assert!(feedback.get("raw_reason").is_none());
    } else {
        assert_eq!(out.status.code(), Some(3), "{payload:#}");
        assert_eq!(feedback["status"], "verification_failed");
        assert_eq!(feedback["outcome_class"], "unsupported_fragment");
        assert_eq!(feedback["raw_reason"], payload["raw_reason"]);
        assert!(feedback["feedback_instruction"]
            .as_str()
            .unwrap()
            .contains("Verify this obligation with the Lean bridge"));
    }
}

#[test]
fn verify_emit_structured_feedback_stdout_for_success() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let dir = std::env::temp_dir().join(format!(
        "mumei_structured_feedback_success_{}",
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale structured feedback success dir");
    }
    std::fs::create_dir_all(&dir).expect("create structured feedback success dir");
    let fixture = dir.join("main.mm");
    std::fs::write(
        &fixture,
        r#"
atom identity(x: i64) -> i64
requires: true;
ensures: result == x;
body: { x };
"#,
    )
    .expect("write passing structured feedback fixture");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--emit")
        .arg("structured-feedback")
        .arg("--report-dir")
        .arg(dir.join("report"))
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .expect("run mumei verify --emit structured-feedback");

    assert!(
        output.status.success(),
        "passing fixture should return zero\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: Value = serde_json::from_slice(&output.stdout).expect("parse stdout JSON");
    assert_eq!(payload["status"], STATUS_VERIFICATION_PASSED);
    assert!(payload["error_type"].is_null());
}
