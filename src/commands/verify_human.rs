use mumei_core::parser;
use mumei_core::structured_feedback::{OutcomeClass, RepairValidationStatus, StructuredFeedback};
use mumei_core::verification::{dropped_conjuncts, ContractView};
use serde_json::Value;
use std::path::Path;

pub(crate) fn atom_scope(atom: &parser::Atom, bitvec_i64: bool, ieee754_f64: bool) -> String {
    let integer = if bitvec_i64 {
        "i64=bv64/two's-complement"
    } else {
        "i64=int/unbounded"
    };
    let float = if ieee754_f64 {
        "f64=ieee754-binary64"
    } else {
        "f64=exact-rational"
    };
    let effects = if atom.effects.is_empty() {
        "effects=none".to_string()
    } else {
        let names = atom
            .effects
            .iter()
            .map(|effect| {
                if effect.negated {
                    format!("!{}", effect.name)
                } else {
                    effect.name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("effects={names}")
    };
    format!("{integer}, {float}, {effects}")
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn format_inputs(counter_example: &std::collections::HashMap<String, Value>) -> String {
    let mut assignments: Vec<_> = counter_example
        .iter()
        .filter(|(name, _)| name.as_str() != "result" && !name.starts_with("len#"))
        .collect();
    assignments.sort_by_key(|(name, _)| name.as_str());
    assignments
        .iter()
        .map(|(name, value)| format!("{name} = {}", value_text(value)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn loss_inputs(loss: &mumei_core::reconstruction_loss::ReconstructionLoss) -> (String, String) {
    let (violated_property, counter_example) = loss
        .loss_vector
        .first()
        .map(|entry| (&entry.violated_property, &entry.counter_example))
        .unwrap_or((&loss.violated_property, &loss.counter_example));
    let violated_property = violated_property
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (violated_property, format_inputs(counter_example))
}

#[derive(PartialEq, Eq, serde::Serialize)]
pub(crate) struct ClauseModeBoundary {
    pub(crate) kind: &'static str,
    pub(crate) mode: &'static str,
    pub(crate) clause: String,
    pub(crate) impact: &'static str,
}

pub(crate) fn clause_mode_boundaries(atom: &parser::Atom) -> Vec<ClauseModeBoundary> {
    let mut boundaries = Vec::new();
    for (view, kind, mode, impact) in [
        (
            ContractView::CallerRequires,
            "requires",
            "assume",
            "is a body assumption and not a caller obligation",
        ),
        (
            ContractView::BodyRequires,
            "requires",
            "check",
            "is a caller obligation and not a body assumption",
        ),
        (
            ContractView::BodyEnsures,
            "ensures",
            "assume",
            "is a caller assumption and not a body proof obligation",
        ),
        (
            ContractView::CallerEnsures,
            "ensures",
            "check",
            "is a body proof obligation and not a caller assumption",
        ),
    ] {
        for clause in dropped_conjuncts(atom, view) {
            let boundary = ClauseModeBoundary {
                kind,
                mode,
                clause,
                impact,
            };
            if !boundaries.contains(&boundary) {
                boundaries.push(boundary);
            }
        }
    }
    boundaries
}

pub(crate) fn clause_mode_boundary_lines(atom: &parser::Atom) -> Vec<String> {
    clause_mode_boundaries(atom)
        .into_iter()
        .map(|boundary| {
            format!(
                "    clause boundary: {} `{}` {}",
                boundary.kind, boundary.clause, boundary.impact
            )
        })
        .collect()
}

fn report_str<'a>(report: Option<&'a Value>, key: &str) -> Option<&'a str> {
    report
        .and_then(|report| report.get(key))
        .and_then(Value::as_str)
}

fn outcome_line(outcome: OutcomeClass) -> &'static str {
    match outcome {
        OutcomeClass::Refuted => {
            "    outcome: refuted — solver evidence refutes the pinned contract within this model"
        }
        OutcomeClass::ContradictorySpec => {
            "    outcome: contradictory spec — the written constraints cannot be satisfied together"
        }
        OutcomeClass::Vacuous => {
            "    outcome: vacuous — the checked proposition is vacuous or unreachable; this is not evidence of useful correctness"
        }
        OutcomeClass::Timeout | OutcomeClass::ResourceLimit | OutcomeClass::Unknown => {
            "    outcome: inconclusive — no success claim and no counterexample evidence"
        }
        OutcomeClass::UnsupportedFragment => {
            "    outcome: unsupported/unverifiable — no success claim and no counterexample evidence"
        }
        OutcomeClass::EncodingError => {
            "    outcome: encoding/type error — the contract obligation was not evaluated"
        }
        OutcomeClass::Passed => {
            "    outcome: passed — no failure evidence is available"
        }
    }
}

pub(crate) fn likely_cause(feedback: &StructuredFeedback, report: Option<&Value>) -> String {
    let failure_type = report_str(report, "failure_type").or(feedback.error_type.as_deref());
    match (feedback.outcome_class, failure_type) {
        (OutcomeClass::ContradictorySpec, _) => {
            "contradictory requires/ensures constraints".to_string()
        }
        (OutcomeClass::Vacuous, _) => {
            "vacuous context, unreachable path, or too-weak postcondition".to_string()
        }
        (OutcomeClass::Timeout | OutcomeClass::ResourceLimit, _) => {
            "solver budget or fragment complexity".to_string()
        }
        (OutcomeClass::UnsupportedFragment, _) => "unsupported or undecidable fragment".to_string(),
        (OutcomeClass::EncodingError, _) => {
            "source type, syntax lowering, or unsupported encoding".to_string()
        }
        (OutcomeClass::Unknown, _) => "inconclusive solver result".to_string(),
        (_, Some("postcondition_violated")) => {
            "implementation, missing precondition, or overstrong postcondition".to_string()
        }
        (_, Some("precondition_violated")) => {
            "caller input or an overstrong/under-specified precondition".to_string()
        }
        (_, Some(failure_type)) => failure_type.replace('_', " "),
        _ => "the reported contract or implementation mismatch".to_string(),
    }
}

pub(crate) fn next_actions(
    feedback: &StructuredFeedback,
    cover_unreachable: bool,
) -> Vec<&'static str> {
    if cover_unreachable {
        return vec![
            "compare the cover predicate with states reachable under requires and the body",
            "correct the cover predicate, or relax requires / adjust the body when the state should be reachable",
            "rerun `mumei verify` after the edit",
        ];
    }
    match feedback.outcome_class {
        OutcomeClass::Refuted => vec![
            "inspect the counterexample inputs against the body and failed clause",
            "fix the body, strengthen requires, or correct the ensures clause",
            "rerun `mumei verify` after the edit",
        ],
        OutcomeClass::ContradictorySpec => vec![
            "remove or weaken the contradictory constraints",
            "rerun verification before changing the implementation",
        ],
        OutcomeClass::Vacuous => vec![
            "strengthen the postcondition or remove the unreachable/vacuous context",
            "rerun with vacuity checking enabled if it was not active",
        ],
        OutcomeClass::Timeout | OutcomeClass::ResourceLimit | OutcomeClass::Unknown => vec![
            "do not treat this run as proof or counterexample evidence",
            "reduce nonlinear, quantified, or otherwise difficult fragments; or increase the solver budget",
            "use the Lean escalation path when the obligation is outside Z3's effective fragment",
        ],
        OutcomeClass::UnsupportedFragment => vec![
            "replace or isolate the unsupported construct",
            "narrow the contract to the supported fragment, then rerun verification",
        ],
        OutcomeClass::EncodingError => vec![
            "fix the reported syntax, type, or encoding error",
            "rerun `mumei verify` before interpreting any contract evidence",
        ],
        OutcomeClass::Passed => vec!["no repair action is required"],
    }
}

fn counterexample_provenance_summary(report: Option<&Value>) -> Option<String> {
    let provenance = report?.get("counterexample_provenance")?;
    match provenance.get("complete").and_then(Value::as_bool) {
        Some(true) => Some("complete".to_string()),
        Some(false) => {
            let omitted = provenance
                .get("omitted_solver_symbols")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            let unraisable = provenance
                .get("values")
                .and_then(Value::as_object)
                .map(|values| {
                    values
                        .values()
                        .filter(|value| {
                            value.get("status").and_then(Value::as_str) == Some("unraisable")
                        })
                        .count()
                })
                .unwrap_or(0);
            Some(format!(
                "partial ({omitted} omitted solver symbol(s), {unraisable} unraisable value(s))"
            ))
        }
        None => None,
    }
}

pub(crate) fn failure_triage_lines(
    name: &str,
    scope: &str,
    feedback: &StructuredFeedback,
    report: Option<&Value>,
    z3_result: &str,
) -> Vec<String> {
    let cover_unreachable = feedback.error_type.as_deref() == Some("cover_unreachable")
        || report_str(report, "failure_type") == Some("cover_unreachable");
    let outcome = if cover_unreachable {
        "    outcome: refuted — solver evidence proves the cover clause unreachable; no implementation counterexample is claimed"
            .to_string()
    } else {
        outcome_line(feedback.outcome_class).to_string()
    };
    let mut lines = vec![
        format!("  🧭 failure triage for '{name}' [scope: {scope}]"),
        outcome,
    ];

    let failed_clause = feedback
        .failed_clause
        .as_deref()
        .or_else(|| report_str(report, "failed_clause"));
    if let Some(clause) = failed_clause {
        let label = feedback
            .failed_clause_label
            .as_deref()
            .or_else(|| report_str(report, "failed_clause_label"))
            .unwrap_or("ensures");
        lines.push(format!("    violated clause: {label} `{clause}`"));
    }

    if cover_unreachable {
        lines.push(
            "    evidence: reachability refutation for the cover clause; no implementation counterexample is claimed"
                .to_string(),
        );
    } else if matches!(feedback.outcome_class, OutcomeClass::Refuted) {
        if let Some(loss) = &feedback.reconstruction_loss {
            let (violated_property, inputs) = loss_inputs(loss);
            let violated_property =
                if feedback.error_type.as_deref() == Some("precondition_violated") {
                    "call-site requires obligation".to_string()
                } else {
                    violated_property
                };
            if inputs.is_empty() {
                lines.push(format!(
                    "    reconstruction loss for '{name}': violates `{violated_property}`"
                ));
            } else {
                lines.push(format!(
                    "    counterexample inputs for '{name}': {inputs} (violates `{violated_property}`)"
                ));
            }
        } else if let Some(counterexample) = report
            .and_then(|report| report.get("counterexample"))
            .and_then(Value::as_object)
        {
            let counterexample = counterexample
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let inputs = format_inputs(&counterexample);
            if !inputs.is_empty() {
                lines.push(format!("    counterexample inputs for '{name}': {inputs}"));
            }
        }

        let fidelity = report_str(report, "counterexample_fidelity");
        let validation = report
            .and_then(|report| report.get("semantic_feedback"))
            .and_then(|feedback| feedback.get("counterexample_validation_status"))
            .and_then(Value::as_str);
        let provenance = counterexample_provenance_summary(report);
        if fidelity.is_some() || validation.is_some() || provenance.is_some() {
            lines.push(format!(
                "    counterexample fidelity: {}; validation: {}; provenance: {}",
                fidelity.unwrap_or("unrecorded"),
                validation.unwrap_or("unrecorded"),
                provenance.as_deref().unwrap_or("unrecorded")
            ));
        }
    } else if matches!(
        feedback.outcome_class,
        OutcomeClass::ContradictorySpec | OutcomeClass::Vacuous
    ) {
        lines.push(
            "    evidence: specification-quality finding; no implementation counterexample is claimed"
                .to_string(),
        );
    } else {
        lines.push(format!(
            "    evidence: solver result `{z3_result}` is not a counterexample"
        ));
    }

    lines.push(format!(
        "    likely cause: {}",
        likely_cause(feedback, report)
    ));
    lines.push("    next actions:".to_string());
    for (index, action) in next_actions(feedback, cover_unreachable).iter().enumerate() {
        lines.push(format!("      {}. {action}", index + 1));
    }
    if let Some(triage) = &feedback.failure_triage {
        let candidates = triage.repair_candidates.iter().filter(|candidate| {
            candidate.validation == RepairValidationStatus::Validated || candidate.weakens_contract
        });
        let mut candidates = candidates.peekable();
        if candidates.peek().is_some() {
            lines.push("    repair candidates:".to_string());
            for candidate in candidates {
                let label = if candidate.weakens_contract {
                    "review-only, weakens contract"
                } else {
                    "validated for this atom; review caller impact"
                };
                lines.push(format!("      - `{}` [{label}]", candidate.clause));
            }
        }
    }
    lines
}

pub(crate) struct BoundaryCounts {
    pub trusted: usize,
    pub unverified_declared: usize,
    pub imported_reuse: usize,
    pub skipped_cached: usize,
    pub unverifiable: usize,
    pub solver_inconclusive: usize,
    pub skipped_clauses: usize,
    pub clause_mode_overrides: usize,
    pub session_skips: usize,
    pub open_escalations: usize,
}

pub(crate) fn final_scope_lines(
    output_dir: &Path,
    counts: BoundaryCounts,
    verification_passed: bool,
) -> Vec<String> {
    let scope_line = if verification_passed {
        "  scope: deductively established claims cover only checked contract obligations under the recorded solver semantics and declared effect boundaries"
    } else {
        "  scope: no unqualified success claim; any partial evidence covers only checked contract obligations under the recorded solver semantics and declared effect boundaries"
    };
    let mut lines = vec![
        scope_line.to_string(),
        "  not established: runtime behavior outside the solver model, host-language equivalence, and trusted/skipped/inconclusive boundaries".to_string(),
    ];
    let mut boundaries = Vec::new();
    if counts.trusted > 0 {
        boundaries.push(format!("{} trusted", counts.trusted));
    }
    if counts.unverified_declared > 0 {
        boundaries.push(format!(
            "{} declared unverified",
            counts.unverified_declared
        ));
    }
    if counts.imported_reuse > 0 {
        boundaries.push(format!("{} imported-contract reuse", counts.imported_reuse));
    }
    if counts.skipped_cached > 0 {
        boundaries.push(format!("{} cached/no fresh solver", counts.skipped_cached));
    }
    if counts.unverifiable > 0 {
        boundaries.push(format!("{} unverifiable", counts.unverifiable));
    }
    if counts.solver_inconclusive > 0 {
        boundaries.push(format!(
            "{} solver-inconclusive",
            counts.solver_inconclusive
        ));
    }
    if counts.skipped_clauses > 0 {
        boundaries.push(format!("{} skipped clause(s)", counts.skipped_clauses));
    }
    if counts.clause_mode_overrides > 0 {
        boundaries.push(format!(
            "{} clause-mode override(s)",
            counts.clause_mode_overrides
        ));
    }
    if counts.session_skips > 0 {
        boundaries.push(format!(
            "{} session check(s) unchecked",
            counts.session_skips
        ));
    }
    if counts.open_escalations > 0 {
        boundaries.push(format!(
            "{} open Lean candidate(s)",
            counts.open_escalations
        ));
    }
    if !boundaries.is_empty() {
        lines.push(format!(
            "  boundaries in this run: {}",
            boundaries.join(", ")
        ));
    }
    lines.push(format!(
        "  artifacts: report directory '{}'; report.json describes at most the last checked atom",
        output_dir.display()
    ));
    lines
}

pub(crate) fn early_outcome_lines(kind: &str) -> Vec<String> {
    match kind {
        "input_error" => vec![
            "  scope: input error before contract obligations; no atoms established or refuted".to_string(),
            "  next action: fix the syntax/import/resolution error, then rerun `mumei verify`".to_string(),
        ],
        "internal_error" => vec![
            "  scope: verifier infrastructure error; no contract evidence was established".to_string(),
            "  next action: fix the verifier environment or artifact failure, then rerun `mumei verify`".to_string(),
        ],
        _ => vec![
            "  scope: verification stopped before a contract verdict; no evidence was established".to_string(),
        ],
    }
}
