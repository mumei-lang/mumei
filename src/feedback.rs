use crate::pipeline::read_source_file;
use mumei_core::{
    parser, proof_cert,
    reconstruction_loss::ReconstructionLoss,
    structured_feedback::{
        classify_outcome, Location, OutcomeClass, OutcomeEvidence, StructuredFeedback,
    },
    verification,
};
use std::collections::HashSet;

pub(crate) fn resolve_source_for_span(main_source: &str, span: &parser::Span) -> String {
    if span.file.is_empty() {
        main_source.to_string()
    } else {
        read_source_file(&span.file).unwrap_or_else(|_| main_source.to_string())
    }
}

pub(crate) fn structured_feedback_for_passed_atom(atom: &parser::Atom) -> StructuredFeedback {
    StructuredFeedback {
        location: Location::from_span(&atom.span),
        ..StructuredFeedback::verification_passed()
    }
}

pub(crate) fn structured_feedback_for_error(
    report: Option<&serde_json::Value>,
    span: &parser::Span,
    fallback_failure_type: Option<&str>,
    error: &verification::MumeiError,
) -> StructuredFeedback {
    let error_text = error.to_string();
    let mut feedback = report
        .map(StructuredFeedback::from_report)
        .unwrap_or_else(|| {
            StructuredFeedback::verification_failed(
                fallback_failure_type.map(str::to_string),
                Location::from_span(span),
                None,
                None,
            )
        });
    let legacy_solver_result = verification::z3_result_from_error_message(&error_text);
    let evidence = if error.is_encoding_error()
        || matches!(error, verification::MumeiError::TypeError { .. })
    {
        Some(OutcomeEvidence::EncodingError)
    } else if verification::is_unverifiable_error_message(&error_text) {
        Some(OutcomeEvidence::UnsupportedFragment)
    } else if let Some((reason, timeout_configured)) = error.solver_unknown_reason() {
        if !reason.is_empty() {
            feedback.raw_reason = Some(reason.to_string());
        }
        Some(OutcomeEvidence::SolverUnknown {
            reason,
            timeout_configured,
        })
    } else if report.is_some_and(|report| report["failure_type"] == "constraint_budget_exceeded")
        || error_text.starts_with("Verification Error: Constraint budget exceeded")
    {
        Some(OutcomeEvidence::FailureType(Some(
            "constraint_budget_exceeded",
        )))
    } else if error_text.starts_with("Verification Error: Z3 nlsat timeout") {
        Some(OutcomeEvidence::FailureType(legacy_solver_result))
    } else if error.verdict() == Some(verification::VerdictKind::Inconclusive)
        || matches!(legacy_solver_result, Some("unknown" | "spurious_candidate"))
    {
        Some(OutcomeEvidence::FailureType(None))
    } else if error_text.starts_with("Verification Error: Specification is vacuous:") {
        Some(OutcomeEvidence::Vacuous)
    } else if report.is_none() {
        Some(OutcomeEvidence::FailureType(fallback_failure_type))
    } else {
        None
    };
    if let Some(evidence) = evidence {
        feedback.set_outcome_class(classify_outcome(evidence));
    }
    if feedback.outcome_class == OutcomeClass::Unknown
        && error.verdict() == Some(verification::VerdictKind::Rejected)
    {
        feedback.set_outcome_class(classify_outcome(OutcomeEvidence::Rejected));
    }
    if feedback.error_type.is_none() && is_inconclusive_error(error, legacy_solver_result) {
        if let Some(triage) = &feedback.failure_triage {
            feedback.feedback_instruction = triage.guidance.join(" ");
        }
    }
    feedback.raw_reason.get_or_insert(error_text);
    feedback
}

fn is_inconclusive_error(error: &verification::MumeiError, solver_result: Option<&str>) -> bool {
    error.verdict() == Some(verification::VerdictKind::Inconclusive)
        || error.solver_unknown_reason().is_some()
        || solver_result.is_some_and(crate::commands::verify::is_solver_inconclusive)
}

pub(crate) fn report_matches_error(
    report: &serde_json::Value,
    error: &verification::MumeiError,
    solver_result: &str,
) -> bool {
    !is_postcondition_refutation_report(report)
        || !is_inconclusive_error(error, Some(solver_result))
}

pub(crate) fn is_postcondition_refutation_report(report: &serde_json::Value) -> bool {
    report["failure_type"] == verification::FAILURE_POSTCONDITION_VIOLATED
}

pub(crate) fn summary_outcome_class(feedbacks: &[StructuredFeedback]) -> OutcomeClass {
    let mut classes = feedbacks
        .iter()
        .map(|feedback| feedback.outcome_class)
        .filter(|class| *class != OutcomeClass::Passed);
    let Some(first) = classes.next() else {
        return OutcomeClass::Unknown;
    };
    if classes.all(|class| class == first) {
        first
    } else {
        OutcomeClass::Unknown
    }
}

pub(crate) fn infer_failure_type_from_error(
    error: &verification::MumeiError,
    error_text: &str,
) -> Option<&'static str> {
    if is_inconclusive_error(
        error,
        verification::z3_result_from_error_message(error_text),
    ) {
        return None;
    }
    infer_failure_type_from_error_text(error_text)
}

fn infer_failure_type_from_error_text(error_text: &str) -> Option<&'static str> {
    let lower = error_text.to_lowercase();
    if lower.contains("termination measure") {
        Some(verification::FAILURE_TERMINATION_MEASURE_VIOLATED)
    } else if lower.contains("temporal effect violation") {
        Some("temporal_effect_violated")
    } else if lower.contains("effect violation") {
        Some(verification::FAILURE_EFFECT_NOT_ALLOWED)
    } else if lower.contains("postcondition") || lower.contains("ensures") {
        Some(verification::FAILURE_POSTCONDITION_VIOLATED)
    } else if lower.contains("precondition") || lower.contains("requires") {
        Some(verification::FAILURE_PRECONDITION_VIOLATED)
    } else if lower.contains("linearity") || lower.contains("moved") {
        Some(verification::FAILURE_LINEARITY_VIOLATED)
    } else if lower.contains("contradiction") || lower.contains("invariant") {
        Some(verification::FAILURE_INVARIANT_VIOLATED)
    } else if lower.contains("effect") {
        Some(verification::FAILURE_EFFECT_NOT_ALLOWED)
    } else {
        None
    }
}

pub(crate) fn structured_feedback_payload(
    structured_feedbacks: &[StructuredFeedback],
    warnings: &[verification::Diagnostic],
    verified: usize,
    failed: usize,
    unverifiable: usize,
    skipped: usize,
    escalated: usize,
) -> serde_json::Value {
    if structured_feedbacks.len() == 1 {
        let mut payload = serde_json::json!(structured_feedbacks[0]);
        if !warnings.is_empty() {
            payload["warnings"] = serde_json::json!(warnings);
        }
        return payload;
    }
    serde_json::json!({
        "structured_feedback": structured_feedbacks,
        "warnings": warnings,
        "summary": {
            "verified": verified,
            "failed": failed,
            "unverifiable": unverifiable,
            "skipped": skipped,
            "escalation_candidates": escalated,
        }
    })
}

pub(crate) fn collect_decidable_fragment_diagnostic(
    atom: &parser::Atom,
    module_env: &verification::ModuleEnv,
    suppress_output: bool,
) -> Option<verification::Diagnostic> {
    let diagnostic = verification::outside_decidable_fragment_diagnostic(atom, module_env)?;
    if !suppress_output {
        let location = if atom.span.file.is_empty() {
            format!("<unknown>:{}", atom.span.line)
        } else {
            format!("{}:{}", atom.span.file, atom.span.line)
        };
        eprintln!("warning[{}]: {}", diagnostic.code, diagnostic.message);
        eprintln!("  --> {}", location);
        eprintln!(
            "  hint: simplify to linear arithmetic, or use `mumei verify --escalate-lean` to delegate to Lean 4"
        );
        eprintln!("  see: docs/SPEC_GUIDE.md#decidable-fragment");
    }
    Some(diagnostic)
}

/// Source-only advisory for atoms on a recursive call cycle whose contract
/// cannot use congruent recursive calls. Never affects the verdict.
pub(crate) fn collect_recursive_contract_diagnostic(
    atom: &parser::Atom,
    module_env: &verification::ModuleEnv,
    suppress_output: bool,
) -> Option<verification::Diagnostic> {
    let diagnostic = verification::recursive_contract_hint_diagnostic(atom, module_env)?;
    if !suppress_output {
        let location = if atom.span.file.is_empty() {
            format!("<unknown>:{}", atom.span.line)
        } else {
            format!("{}:{}", atom.span.file, atom.span.line)
        };
        eprintln!(
            "{}[{}]: {}",
            diagnostic.severity, diagnostic.code, diagnostic.message
        );
        eprintln!("  --> {}", location);
    }
    Some(diagnostic)
}

pub(crate) fn collect_untyped_array_access_diagnostic(
    atom: &parser::Atom,
    strict: bool,
    suppress_output: bool,
) -> Option<verification::Diagnostic> {
    let diagnostic = verification::untyped_array_access_diagnostic(atom, strict)?;
    if !suppress_output {
        let location = if atom.span.file.is_empty() {
            format!("<unknown>:{}", atom.span.line)
        } else {
            format!("{}:{}", atom.span.file, atom.span.line)
        };
        eprintln!(
            "{}[{}]: {}",
            diagnostic.severity, diagnostic.code, diagnostic.message
        );
        eprintln!("  --> {}", location);
        eprintln!(
            "  hint: annotate the parameter as `[i64]`, `[f64]`, or `[bool]` to select the element sort"
        );
    }
    Some(diagnostic)
}

pub(crate) fn emit_decidable_fragment_warning(
    atom: &parser::Atom,
    module_env: &verification::ModuleEnv,
    suppress_output: bool,
) {
    let _ = collect_decidable_fragment_diagnostic(atom, module_env, suppress_output);
}

pub(crate) fn enrich_verify_json_payload<D: serde::Serialize>(
    mut payload: serde_json::Value,
    diagnostics: &[D],
    warnings: &[verification::Diagnostic],
    loop_suggestions: &[serde_json::Value],
) -> serde_json::Value {
    fn merge_json_arrays(
        existing: Option<&serde_json::Value>,
        additions: &[serde_json::Value],
    ) -> serde_json::Value {
        fn merge_key(value: &serde_json::Value) -> String {
            if let Some(message) = value.as_str() {
                return message.to_string();
            }
            if let Some(object) = value.as_object() {
                if let Some(message) = object.get("message").and_then(serde_json::Value::as_str) {
                    // Two atoms can fail with the same rendered first line, so the
                    // message alone does not identify a diagnostic.
                    let field = |key: &str| {
                        object
                            .get(key)
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_string()
                    };
                    return format!("{}\u{1}{}\u{1}{message}", field("atom"), field("code"));
                }
            }
            serde_json::to_string(value).unwrap_or_else(|_| value.to_string())
        }

        // report.json carries legacy string diagnostics; normalise them so every
        // entry of the emitted array is an object with the same field set.
        fn normalize(value: &serde_json::Value) -> serde_json::Value {
            match value.as_str() {
                Some(message) => serde_json::json!({
                    "code": "note",
                    "severity": "warning",
                    "atom": "",
                    "message": message,
                    "tags": [],
                }),
                None => value.clone(),
            }
        }

        let mut merged = Vec::new();
        let mut seen = HashSet::new();

        let mut push_unique = |value: &serde_json::Value| {
            let key = merge_key(value);
            if seen.insert(key) {
                merged.push(normalize(value));
            }
        };

        if let Some(serde_json::Value::Array(items)) = existing {
            for item in items {
                push_unique(item);
            }
        }
        for item in additions {
            push_unique(item);
        }

        serde_json::Value::Array(merged)
    }

    if let Some(object) = payload.as_object_mut() {
        let diagnostics_json = serde_json::json!(diagnostics);
        let diagnostics_items = diagnostics_json.as_array().cloned().unwrap_or_default();
        let merged_diagnostics = merge_json_arrays(object.get("diagnostics"), &diagnostics_items);
        let warnings_json = serde_json::json!(warnings);
        let warnings_items = warnings_json.as_array().cloned().unwrap_or_default();
        let merged_warnings = merge_json_arrays(object.get("warnings"), &warnings_items);
        object.insert("diagnostics".to_string(), merged_diagnostics);
        object.insert("warnings".to_string(), merged_warnings);
        if !loop_suggestions.is_empty() {
            object.insert(
                "cegis_suggestions".to_string(),
                serde_json::Value::Array(loop_suggestions.to_vec()),
            );
        }
    }
    payload
}

pub(crate) fn emit_spurious_counterexample_diagnostic(
    validation: &verification::CounterexampleValidationResult,
    atom_name: &str,
    suppress_output: bool,
) {
    if suppress_output {
        return;
    }
    match validation.validation_status.as_str() {
        "validated" => eprintln!("  ✓ Counterexample validated for atom '{}'", atom_name),
        "spurious_candidate" => {
            eprintln!(
                "  ⚠️  Spurious counterexample detected (candidate) for atom '{}'",
                atom_name
            );
            let symbols = validation
                .symbol_provenance
                .iter()
                .map(|symbol| format!("{} ({})", symbol.symbol_name, symbol.source))
                .collect::<Vec<_>>()
                .join(", ");
            eprintln!("    Depends on uninterpreted symbols: {symbols}");
        }
        "unvalidated" => eprintln!("  ? Counterexample unvalidated for atom '{}'", atom_name),
        _ => {}
    }
}

pub(crate) fn counterexample_model_from_error(
    error: &verification::MumeiError,
) -> std::collections::HashMap<String, verification::CexValue> {
    let mut model = std::collections::HashMap::new();
    if let verification::MumeiError::VerificationError {
        counterexample: Some(serde_json::Value::Object(values)),
        counterexample_provenance,
        ..
    } = error
    {
        for (name, value) in values {
            let provenance = counterexample_provenance
                .as_deref()
                .and_then(serde_json::Value::as_object)
                .and_then(|provenance| provenance.get("values"))
                .and_then(serde_json::Value::as_object)
                .and_then(|values| values.get(name))
                .and_then(serde_json::Value::as_object);
            if provenance
                .and_then(|entry| entry.get("status"))
                .and_then(serde_json::Value::as_str)
                == Some("unraisable")
            {
                continue;
            }
            let parsed = match value {
                serde_json::Value::Bool(flag) => Some(verification::CexValue::Bool(*flag)),
                serde_json::Value::Number(number) => number
                    .as_i64()
                    .map(verification::CexValue::Int)
                    .or_else(|| number.as_f64().map(verification::CexValue::Float)),
                serde_json::Value::String(text) if text == "true" => {
                    Some(verification::CexValue::Bool(true))
                }
                serde_json::Value::String(text) if text == "false" => {
                    Some(verification::CexValue::Bool(false))
                }
                serde_json::Value::String(text)
                    if !text.contains('{') && !text.starts_with('[') && !text.contains("::") =>
                {
                    text.parse::<i64>()
                        .ok()
                        .map(verification::CexValue::Int)
                        .or_else(|| {
                            verification::parse_z3_numeric_to_f64(text)
                                .map(verification::CexValue::Float)
                        })
                }
                serde_json::Value::String(_) => None,
                _ => None,
            };
            if let Some(value) = parsed {
                model.insert(name.clone(), value);
            }
        }
    }
    model
}

pub(crate) fn reconstruction_loss_from_error(
    error: &verification::MumeiError,
    violated_property: &str,
) -> Option<ReconstructionLoss> {
    let verification::MumeiError::VerificationError {
        counterexample: Some(counterexample),
        counterexample_provenance,
        ..
    } = error
    else {
        return None;
    };
    let mut values = counterexample.as_object()?.clone();
    if let Some(provenance_values) = counterexample_provenance
        .as_ref()
        .and_then(|provenance| provenance.get("values"))
        .and_then(serde_json::Value::as_object)
    {
        for (name, provenance) in provenance_values {
            let Some(rendering) = counterexample.get(name).and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            let Some(lowering) = provenance
                .get("lowering")
                .and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            let is_raised =
                provenance.get("status").and_then(serde_json::Value::as_str) == Some("raised");
            values.insert(
                name.clone(),
                verification::loss_json_from_raised_rendering(rendering, lowering, is_raised),
            );
        }
    }
    Some(ReconstructionLoss::from_counter_example(
        violated_property.to_string(),
        values.into_iter().collect(),
    ))
}

pub(crate) fn parse_artifact_paths(value: &str) -> Option<Vec<String>> {
    let paths: Vec<String> = value
        .split(',')
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect();
    if paths.is_empty() {
        None
    } else {
        Some(paths)
    }
}

pub(crate) fn resolve_harness_contract(cli_value: Option<String>) -> Option<String> {
    cli_value.or_else(proof_cert::harness_contract_from_env)
}

pub(crate) fn resolve_artifact_paths(cli_value: Option<String>) -> Option<Vec<String>> {
    cli_value
        .as_deref()
        .and_then(parse_artifact_paths)
        .or_else(proof_cert::artifact_paths_from_env)
}

pub(crate) fn parse_intent_fidelity_json(
    value: &str,
) -> Result<proof_cert::IntentFidelity, String> {
    serde_json::from_str(value).map_err(|err| format!("invalid --intent-fidelity JSON: {err}"))
}

pub(crate) fn resolve_intent_fidelity(
    cli_value: Option<String>,
) -> Option<proof_cert::IntentFidelity> {
    if let Some(value) = cli_value {
        match parse_intent_fidelity_json(&value) {
            Ok(intent_fidelity) => Some(intent_fidelity),
            Err(message) => {
                eprintln!("  ❌ {message}");
                std::process::exit(1);
            }
        }
    } else {
        proof_cert::intent_fidelity_from_env()
    }
}

pub(crate) fn resolve_budget_policy_fingerprint(cli_value: Option<String>) -> Option<String> {
    cli_value.or_else(proof_cert::budget_policy_fingerprint_from_env)
}

#[cfg(test)]
mod tests {
    use super::{
        counterexample_model_from_error, infer_failure_type_from_error,
        infer_failure_type_from_error_text, reconstruction_loss_from_error, verification,
    };
    use verification::MumeiError;

    #[test]
    fn failure_type_inference_prioritizes_specific_error_kinds() {
        assert_eq!(
            infer_failure_type_from_error_text(
                "Termination measure violation: requires the measure to decrease"
            ),
            Some(verification::FAILURE_TERMINATION_MEASURE_VIOLATED)
        );
        assert_eq!(
            infer_failure_type_from_error_text(
                "Temporal effect violation (InvalidPreState): operation requires Open state"
            ),
            Some("temporal_effect_violated")
        );
        assert_eq!(
            infer_failure_type_from_error_text(
                "Effect violation: 'perform FileWrite.write' requires [FileWrite] effect"
            ),
            Some(verification::FAILURE_EFFECT_NOT_ALLOWED)
        );
        assert_eq!(
            infer_failure_type_from_error_text(
                "Postcondition (ensures) failed despite the precondition"
            ),
            Some(verification::FAILURE_POSTCONDITION_VIOLATED)
        );
        assert_eq!(
            infer_failure_type_from_error_text("value `t` moved twice"),
            Some(verification::FAILURE_LINEARITY_VIOLATED)
        );
        assert_eq!(
            infer_failure_type_from_error_text("effect is not declared"),
            Some(verification::FAILURE_EFFECT_NOT_ALLOWED)
        );
    }

    #[test]
    fn postcondition_wording_does_not_infer_a_violation_for_inconclusive_errors() {
        let message = "Could not decide the ensures clause.";
        let error =
            MumeiError::verification(message).with_verdict(verification::VerdictKind::Inconclusive);
        assert_eq!(infer_failure_type_from_error(&error, message), None);

        for message in [
            "Z3 returned unknown while checking the postcondition.",
            "Z3 nlsat timeout while checking the postcondition.",
            "Spurious counterexample: model does not violate ensures under Mumei semantics.",
        ] {
            let error = MumeiError::verification(message);
            assert_eq!(infer_failure_type_from_error(&error, message), None);
        }

        let message = "Postcondition (ensures) is not satisfied.";
        let error =
            MumeiError::verification(message).with_verdict(verification::VerdictKind::Rejected);
        assert_eq!(
            infer_failure_type_from_error(&error, message),
            Some(verification::FAILURE_POSTCONDITION_VIOLATED)
        );
    }

    #[test]
    fn feedback_replay_skips_unraisable_and_structured_renderings() {
        let error = MumeiError::verification("counterexample").with_counterexample_provenance(
            Some(serde_json::json!({
                "point": "Pt { a: 1, b: 2 }",
                "tuple": "3",
                "x": "-1",
                "flag": "true",
                "other": "not a number"
            })),
            Some(serde_json::json!({
            "values": {
                    "point": {"status": "raised"},
                    "tuple": {"status": "unraisable"},
                    "x": {"status": "raised"},
                    "flag": {"status": "raised"},
                    "other": {"status": "raised"}
                }
            })),
        );

        let model = counterexample_model_from_error(&error);
        assert!(!model.contains_key("point"));
        assert!(!model.contains_key("tuple"));
        assert!(!model.contains_key("other"));
        assert_eq!(model.get("x"), Some(&verification::CexValue::Int(-1)));
        assert_eq!(model.get("flag"), Some(&verification::CexValue::Bool(true)));
    }

    #[test]
    fn reconstruction_loss_uses_counterexample_provenance_types() {
        let raised = verification::RaisedCounterexample {
            values: vec![
                verification::RaisedValue {
                    source_name: "x".to_string(),
                    solver_name: None,
                    rendering: "7".to_string(),
                    lowering: "int",
                    source_type: Some("i64".to_string()),
                    decoded_string: None,
                    status: verification::RaisedStatus::Raised,
                },
                verification::RaisedValue {
                    source_name: "flag".to_string(),
                    solver_name: None,
                    rendering: "true".to_string(),
                    lowering: "bool",
                    source_type: Some("bool".to_string()),
                    decoded_string: None,
                    status: verification::RaisedStatus::Raised,
                },
            ],
            omitted_solver_symbols: Vec::new(),
        };
        let error = MumeiError::verification("counterexample").with_raised_counterexample(&raised);

        let loss = reconstruction_loss_from_error(&error, "result > 10").unwrap();

        assert_eq!(
            loss.counter_example.get("x"),
            Some(&serde_json::Value::Number(7.into()))
        );
        assert_eq!(
            loss.counter_example.get("flag"),
            Some(&serde_json::Value::Bool(true))
        );
    }
}
