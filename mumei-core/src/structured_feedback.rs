use crate::parser::Span;
use crate::reconstruction_loss::ReconstructionLoss;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const STATUS_VERIFICATION_FAILED: &str = "verification_failed";
pub const STATUS_VERIFICATION_PASSED: &str = "verification_passed";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeClass {
    Passed,
    Refuted,
    ContradictorySpec,
    Vacuous,
    Timeout,
    ResourceLimit,
    UnsupportedFragment,
    EncodingError,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureTriageCategory {
    ContractViolation,
    MissingPreconditionOrGuard,
    ContradictorySpec,
    VacuousSpec,
    SolverInconclusive,
    UnsupportedFragment,
    EncodingOrTypeError,
    UnderspecifiedIntent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairCandidateKind {
    AddPrecondition,
    AddDomainGuard,
    PostconditionWeakeningReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairValidationStatus {
    Validated,
    Rejected,
    NotValidated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairCandidate {
    pub kind: RepairCandidateKind,
    pub clause: String,
    pub rationale: String,
    pub weakens_contract: bool,
    pub review_only: bool,
    pub validation: RepairValidationStatus,
    pub original_clause: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailureTriage {
    pub category: FailureTriageCategory,
    pub outcome_class: OutcomeClass,
    pub requires_human_review: bool,
    pub weakening_warning: bool,
    pub guidance: Vec<String>,
    pub repair_candidates: Vec<RepairCandidate>,
}

impl FailureTriage {
    fn derive(feedback: &StructuredFeedback) -> Option<Self> {
        use FailureTriageCategory as Category;
        let (category, guidance) = match feedback.outcome_class {
            OutcomeClass::Passed => return None,
            OutcomeClass::Refuted => match feedback.error_type.as_deref() {
                Some("division_by_zero" | "precondition_violated") => (
                    Category::MissingPreconditionOrGuard,
                    "Check whether the input should be excluded by the caller contract or handled by the implementation.",
                ),
                Some("underspecified_intent") => (
                    Category::UnderspecifiedIntent,
                    "Confirm the intended behavior with a human before changing the contract.",
                ),
                _ => (
                    Category::ContractViolation,
                    "Compare the counterexample with the intended behavior before changing the implementation or contract.",
                ),
            },
            OutcomeClass::ContradictorySpec => (
                Category::ContradictorySpec,
                "Resolve conflicting clauses with the specification owner before editing the implementation.",
            ),
            OutcomeClass::Vacuous => (
                Category::VacuousSpec,
                "Check whether the obligation is reachable and whether it constrains the result.",
            ),
            OutcomeClass::Timeout => (
                Category::SolverInconclusive,
                "Simplify or split the obligation, or retry with a larger solver timeout.",
            ),
            OutcomeClass::ResourceLimit => (
                Category::SolverInconclusive,
                "Reduce obligation complexity or retry with a larger solver resource budget.",
            ),
            OutcomeClass::UnsupportedFragment => (
                Category::UnsupportedFragment,
                "Isolate the unsupported fragment and use a supported encoding or a different proof backend.",
            ),
            OutcomeClass::EncodingError => (
                Category::EncodingOrTypeError,
                "Fix the type or encoding issue before treating the result as a contract refutation.",
            ),
            OutcomeClass::Unknown if feedback.error_type.as_deref() == Some("underspecified_intent") => (
                Category::UnderspecifiedIntent,
                "Confirm the intended behavior with a human before changing the contract.",
            ),
            OutcomeClass::Unknown => (
                Category::SolverInconclusive,
                "Inspect solver diagnostics, isolate the proof fragment, or retry with a bounded timeout.",
            ),
        };
        Some(Self {
            category,
            outcome_class: feedback.outcome_class,
            requires_human_review: matches!(
                category,
                Category::ContradictorySpec | Category::UnderspecifiedIntent
            ),
            weakening_warning: false,
            guidance: vec![guidance.to_string()],
            repair_candidates: Vec::new(),
        })
    }

    pub(crate) fn set_repair_candidates(&mut self, candidates: Vec<RepairCandidate>) {
        self.weakening_warning = candidates
            .iter()
            .any(|candidate| candidate.weakens_contract);
        self.requires_human_review |= self.weakening_warning
            && !candidates.iter().any(|candidate| {
                !candidate.weakens_contract
                    && candidate.validation == RepairValidationStatus::Validated
            });
        self.repair_candidates = candidates;
    }
}

#[derive(Debug, Clone, Copy)]
pub enum OutcomeEvidence<'a> {
    Passed,
    Rejected,
    EncodingError,
    UnsupportedFragment,
    Vacuous,
    SolverUnknown {
        reason: &'a str,
        timeout_configured: bool,
    },
    FailureType(Option<&'a str>),
}

pub fn classify_outcome(evidence: OutcomeEvidence<'_>) -> OutcomeClass {
    use OutcomeClass as Class;
    match evidence {
        OutcomeEvidence::Passed => Class::Passed,
        OutcomeEvidence::Rejected => Class::Refuted,
        OutcomeEvidence::EncodingError => Class::EncodingError,
        OutcomeEvidence::UnsupportedFragment => Class::UnsupportedFragment,
        OutcomeEvidence::Vacuous => Class::Vacuous,
        OutcomeEvidence::SolverUnknown {
            reason,
            timeout_configured,
        } => {
            let reason = reason.trim().to_ascii_lowercase();
            if reason == "timeout"
                || (timeout_configured && matches!(reason.as_str(), "canceled" | "cancelled"))
            {
                Class::Timeout
            } else if reason.contains("resource limit") || reason == "rlimit" {
                Class::ResourceLimit
            } else if reason.contains("incomplete (theory arithmetic)")
                || reason.contains("incomplete (theory quantifiers)")
                || reason.starts_with("smt tactic failed to show goal to be sat/unsat (incomplete")
                || reason == "unsupported"
            {
                Class::UnsupportedFragment
            } else {
                Class::Unknown
            }
        }
        OutcomeEvidence::FailureType(kind) => match kind {
            Some("requires_unsat" | "ensures_unsat" | "spec_contradiction") => {
                Class::ContradictorySpec
            }
            Some("vacuous") => Class::Vacuous,
            Some("timeout") => Class::Timeout,
            Some("resource_limit" | "constraint_budget_exceeded") => Class::ResourceLimit,
            Some("unverifiable" | "unsupported_fragment") => Class::UnsupportedFragment,
            Some("encoding_error" | "spec_lowering_failed" | "spec_not_boolean") => {
                Class::EncodingError
            }
            Some(
                "postcondition_violated"
                | "precondition_violated"
                | "division_by_zero"
                | "trait_law_violated"
                | "termination_measure_violation"
                | "linearity_violated"
                | "exhaustiveness_failed"
                | "effect_not_allowed"
                | "temporal_effect_violated"
                | "resource_conflict"
                | "shift_out_of_range"
                | "division_overflow"
                | "cover_unreachable"
                | "invariant_violated",
            ) => Class::Refuted,
            _ => Class::Unknown,
        },
    }
}

/// Source location for AI-consumable structured feedback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub file: String,
    pub line: usize,
}

impl Location {
    pub fn from_span(span: &Span) -> Option<Self> {
        if span.file.is_empty() && span.line == 0 {
            return None;
        }
        Some(Self {
            file: span.file.clone(),
            line: span.line,
        })
    }

    pub fn from_report(report: &Value) -> Option<Self> {
        let span = report.get("span")?.as_object()?;
        Some(Self {
            file: span
                .get("file")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            line: span.get("line").and_then(Value::as_u64).unwrap_or_default() as usize,
        })
    }
}

/// P9-E Loss Vector structured feedback emitted by verification.
///
/// JSON schema:
/// - `status`: `"verification_failed"` or `"verification_passed"`
/// - `error_type`: nullable verifier failure type
/// - `location`: nullable `{ "file": string, "line": number }`
/// - `reconstruction_loss`: nullable [`ReconstructionLoss`]
/// - `feedback_instruction`: actionable repair instruction for AI agents
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StructuredFeedback {
    pub status: String,
    pub error_type: Option<String>,
    pub location: Option<Location>,
    pub reconstruction_loss: Option<ReconstructionLoss>,
    pub feedback_instruction: String,
    #[serde(default)]
    pub outcome_class: OutcomeClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violated_constraints: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_clause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_clause_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_triage: Option<FailureTriage>,
}

impl StructuredFeedback {
    pub fn verification_passed() -> Self {
        Self {
            status: STATUS_VERIFICATION_PASSED.to_string(),
            error_type: None,
            location: None,
            reconstruction_loss: None,
            feedback_instruction: "Verification passed; no fix is required.".to_string(),
            outcome_class: classify_outcome(OutcomeEvidence::Passed),
            raw_reason: None,
            violated_constraints: Vec::new(),
            failed_clause: None,
            failed_clause_label: None,
            failure_triage: None,
        }
    }

    pub fn verification_failed(
        error_type: Option<String>,
        location: Option<Location>,
        reconstruction_loss: Option<ReconstructionLoss>,
        report: Option<&Value>,
    ) -> Self {
        let feedback_instruction = report
            .map(format_actionable_fix_hint)
            .filter(|hint| !hint.is_empty())
            .or_else(|| {
                error_type
                    .as_deref()
                    .map(|failure_type| feedback_instruction_for_error_type(failure_type, None))
            })
            .unwrap_or_else(|| {
                "Verification failed. Review the verifier report and repair the atom.".to_string()
            });

        let raw_reason = report
            .and_then(|report| report.get("raw_reason").or_else(|| report.get("reason")))
            .and_then(Value::as_str)
            .map(str::to_string);
        let evidence = if report.is_some_and(|report| {
            report["context_reachability"] == "unreachable"
                && report["failure_type"] == "invariant_violated"
        }) {
            OutcomeEvidence::Vacuous
        } else {
            OutcomeEvidence::FailureType(error_type.as_deref())
        };
        let outcome_class = report
            .and_then(|report| serde_json::from_value(report["outcome_class"].clone()).ok())
            .unwrap_or_else(|| classify_outcome(evidence));
        let violated_constraints = report
            .and_then(|report| report["semantic_feedback"]["violated_constraints"].as_array())
            .cloned()
            .unwrap_or_default();
        let report_string = |key: &str| {
            report
                .and_then(|report| report[key].as_str())
                .map(str::to_string)
        };
        let mut feedback = Self {
            status: STATUS_VERIFICATION_FAILED.to_string(),
            error_type,
            location,
            reconstruction_loss,
            feedback_instruction,
            outcome_class,
            raw_reason,
            violated_constraints,
            failed_clause: report_string("failed_clause"),
            failed_clause_label: report_string("failed_clause_label"),
            failure_triage: None,
        };
        feedback.set_outcome_class(outcome_class);
        feedback
    }

    pub fn set_outcome_class(&mut self, outcome_class: OutcomeClass) {
        self.outcome_class = outcome_class;
        self.failure_triage = FailureTriage::derive(self);
    }

    pub fn from_report(report: &Value) -> Self {
        let raw_status = report
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let passed = matches!(
            raw_status,
            "success" | "passed" | "verified" | "trusted" | "unverified"
        );
        if passed {
            return Self {
                location: Location::from_report(report),
                raw_reason: report["reason"].as_str().map(str::to_string),
                ..Self::verification_passed()
            };
        }

        let error_type = report
            .get("failure_type")
            .and_then(Value::as_str)
            .or_else(|| {
                report
                    .get("semantic_feedback")
                    .and_then(|feedback| feedback.get("failure_type"))
                    .and_then(Value::as_str)
            })
            .or_else(|| {
                let violation_type = report.get("violation_type").and_then(Value::as_str)?;
                if violation_type.starts_with("effect_") {
                    Some("effect_not_allowed")
                } else {
                    Some(violation_type)
                }
            })
            .map(str::to_string);
        let reconstruction_loss = report
            .get("semantic_feedback")
            .and_then(|feedback| feedback.get("reconstruction_loss"))
            .or_else(|| {
                report
                    .get("loss_vector")
                    .and_then(|loss_vector| loss_vector.get("reconstruction_loss"))
            })
            .or_else(|| report.get("reconstruction_loss"))
            .and_then(|value| serde_json::from_value(value.clone()).ok());

        Self::verification_failed(
            error_type,
            Location::from_report(report),
            reconstruction_loss,
            Some(report),
        )
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn attach_to_report(report: &mut Value) {
        let feedback = Self::from_report(report);
        feedback.attach_outcome(report);
        report["structured_feedback"] = json!(feedback);
    }

    pub fn attach_outcome(&self, payload: &mut Value) {
        payload["outcome_class"] = json!(self.outcome_class);
        if let Some(reason) = &self.raw_reason {
            payload["raw_reason"] = json!(reason);
        }
    }

    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    pub fn json_schema() -> Value {
        let mut schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "MumeiStructuredFeedback",
            "description": "P9-E Loss Vector structured verification feedback for AI agents.",
            "type": "object",
            "required": [
                "status",
                "error_type",
                "location",
                "reconstruction_loss",
                "feedback_instruction"
            ],
            "properties": {
                "status": {
                    "type": "string",
                    "enum": [STATUS_VERIFICATION_FAILED, STATUS_VERIFICATION_PASSED]
                },
                "error_type": {
                    "type": ["string", "null"],
                    "description": "Verifier violation/failure type such as postcondition_violated or division_by_zero."
                },
                "location": {
                    "type": ["object", "null"],
                    "required": ["file", "line"],
                    "properties": {
                        "file": {"type": "string"},
                        "line": {"type": "integer", "minimum": 0}
                    }
                },
                "reconstruction_loss": {
                    "type": ["object", "null"],
                    "required": [
                        "schema_version",
                        "formalization",
                        "violated_property",
                        "counter_example",
                        "loss_set_size",
                        "is_zero_loss",
                        "loss_vector",
                        "loss_components"
                    ],
                    "properties": {
                        "schema_version": {"type": "string"},
                        "formalization": {
                            "type": "object",
                            "required": [
                                "specification_space",
                                "implementation_space",
                                "metric",
                                "zero_loss_condition"
                            ],
                            "properties": {
                                "specification_space": {
                                    "type": "object",
                                    "required": ["symbol", "definition"],
                                    "properties": {
                                        "symbol": {"type": "string"},
                                        "definition": {"type": "string"}
                                    }
                                },
                                "implementation_space": {
                                    "type": "object",
                                    "required": ["symbol", "definition"],
                                    "properties": {
                                        "symbol": {"type": "string"},
                                        "definition": {"type": "string"}
                                    }
                                },
                                "metric": {"type": "string"},
                                "zero_loss_condition": {"type": "string"}
                            }
                        },
                        "violated_property": {"type": "string"},
                        "counter_example": {"type": "object"},
                        "loss_set_size": {
                            "type": "integer",
                            "minimum": 0,
                            "description": "Cardinality of L_recon; zero means no counterexamples were found."
                        },
                        "is_zero_loss": {
                            "type": "boolean",
                            "description": "True iff L_recon is empty and the proof is complete."
                        },
                        "loss_vector": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": [
                                    "violated_property",
                                    "counter_example",
                                    "magnitude",
                                    "components"
                                ],
                                "properties": {
                                    "violated_property": {"type": "string"},
                                    "counter_example": {"type": "object"},
                                    "magnitude": {"type": "number"},
                                    "components": {
                                        "type": "array",
                                        "items": {
                                            "type": "object",
                                            "required": ["variable", "observed", "magnitude"],
                                            "properties": {
                                                "variable": {"type": "string"},
                                                "observed": {},
                                                "magnitude": {"type": "number"}
                                            }
                                        }
                                    }
                                }
                            }
                        },
                        "loss_components": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["variable", "observed", "magnitude"],
                                "properties": {
                                    "variable": {"type": "string"},
                                    "observed": {},
                                    "magnitude": {"type": "number"}
                                }
                            }
                        }
                    }
                },
                "feedback_instruction": {
                    "type": "string",
                    "description": "Human-readable, actionable instruction optimized for AI repair loops."
                }
            }
        });
        schema["properties"]["outcome_class"] = json!({
            "type": "string",
            "enum": [OutcomeClass::Passed, OutcomeClass::Refuted, OutcomeClass::ContradictorySpec,
                OutcomeClass::Vacuous, OutcomeClass::Timeout, OutcomeClass::ResourceLimit,
                OutcomeClass::UnsupportedFragment, OutcomeClass::EncodingError, OutcomeClass::Unknown]
        });
        schema["properties"]["raw_reason"] = json!({"type": "string"});
        schema["properties"]["violated_constraints"] =
            json!({"type": "array", "items": {"type": "object"}});
        schema["properties"]["failed_clause"] = json!({"type": "string"});
        schema["properties"]["failed_clause_label"] = json!({"type": "string"});
        schema["properties"]["failure_triage"] = json!({
            "type": "object",
            "required": ["category", "outcome_class", "requires_human_review",
                "weakening_warning", "guidance", "repair_candidates"],
            "properties": {
                "category": {"type": "string"},
                "outcome_class": schema["properties"]["outcome_class"].clone(),
                "requires_human_review": {"type": "boolean"},
                "weakening_warning": {"type": "boolean"},
                "guidance": {"type": "array", "items": {"type": "string"}},
                "repair_candidates": {"type": "array", "items": {
                    "type": "object",
                    "required": ["kind", "clause", "rationale", "weakens_contract",
                        "review_only", "validation", "original_clause"],
                    "properties": {
                        "kind": {"type": "string", "enum": ["add_precondition",
                            "add_domain_guard", "postcondition_weakening_review"]},
                        "clause": {"type": "string"},
                        "rationale": {"type": "string"},
                        "weakens_contract": {"type": "boolean"},
                        "review_only": {"type": "boolean"},
                        "validation": {"type": "string", "enum": ["validated", "rejected", "not_validated"]},
                        "original_clause": {"type": ["string", "null"]}
                    }
                }}
            }
        });
        schema
    }
}

pub fn feedback_instruction_for_error_type(error_type: &str, report: Option<&Value>) -> String {
    match error_type {
        crate::verification::FAILURE_ENCODING_ERROR => {
            crate::verification::suggestion_for_failure_type(error_type).to_string()
        }
        "division_by_zero" => {
            let divisor = report
                .and_then(|value| value.get("semantic_feedback"))
                .and_then(|feedback| feedback.get("counter_example"))
                .and_then(|counter_example| counter_example.get("divisor"))
                .and_then(Value::as_str)
                .unwrap_or("the divisor");
            format!(
                "The divisor `{divisor}` can be zero. Add `requires: <divisor_param> != 0` to the atom's precondition."
            )
        }
        "linearity_violated" => {
            "A linear resource is used more than once. Clone before the second use or restructure the code so each linear value is consumed exactly once.".to_string()
        }
        "invariant_violated" => {
            let conflicts = report
                .and_then(|value| value.get("semantic_feedback"))
                .and_then(|feedback| feedback.get("conflicting_constraints"))
                .and_then(Value::as_array)
                .map(|constraints| {
                    constraints
                        .iter()
                        .filter_map(Value::as_str)
                        .take(4)
                        .map(|constraint| format!("`{constraint}`"))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if conflicts.is_empty() {
                "The constraints are contradictory. Relax one or more conflicting constraints.".to_string()
            } else {
                format!(
                    "The constraints {} are contradictory. Relax one or more constraints so they can be simultaneously satisfied.",
                    conflicts.join(", ")
                )
            }
        }
        "postcondition_violated" => {
            let counterexample = report
                .and_then(|value| value.get("counterexample"))
                .and_then(Value::as_object);
            if let Some(counterexample) = counterexample {
                let values = counterexample
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "The `ensures` clause is not satisfied for inputs: {values}. Fix the body to satisfy `ensures`, or adjust `ensures` to match actual behaviour."
                )
            } else {
                "The `ensures` clause is not satisfied by the function body's return value. Fix the body or adjust `ensures`.".to_string()
            }
        }
        "precondition_violated" => {
            "A `requires` clause is not satisfied. Strengthen the caller's arguments or relax the precondition only if the contract is too strict.".to_string()
        }
        "temporal_effect_violated" => {
            "The effect state transitions are in the wrong order. Reorder `perform` calls to follow the declared state machine.".to_string()
        }
        "effect_not_allowed" => {
            let attempted = report
                .and_then(|value| value.get("semantic_feedback"))
                .and_then(|feedback| feedback.get("attempted_effect"))
                .and_then(Value::as_str)
                .unwrap_or("the required effect");
            format!(
                "Effect `{attempted}` is used in the body but not declared or propagated. Add the effect to the caller's effects list or remove the operation."
            )
        }
        "trait_law_violated" => {
            "A trait law does not hold for this implementation. Update the method body or trait law so the implementation satisfies the declared algebraic law.".to_string()
        }
        "exhaustiveness_failed" => {
            "A match or enum analysis is non-exhaustive. Add missing cases so every constructor/path is covered.".to_string()
        }
        "resource_conflict" => {
            "Resource acquisition can conflict or deadlock. Reorder acquisitions according to the resource hierarchy or split the critical section.".to_string()
        }
        _ => report
            .and_then(|value| value.get("suggestion"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| "Verification failed. Review the verifier report and repair the atom.".to_string()),
    }
}

pub fn format_actionable_fix_hint(report: &Value) -> String {
    let failure_type = report
        .get("failure_type")
        .and_then(Value::as_str)
        .or_else(|| {
            report
                .get("semantic_feedback")
                .and_then(|feedback| feedback.get("failure_type"))
                .and_then(Value::as_str)
        })
        .unwrap_or_default();
    let violation_type = report
        .get("violation_type")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let mut instruction = if failure_type.is_empty() && violation_type == "effect_mismatch" {
        effect_mismatch_instruction(report)
    } else if failure_type.is_empty() && violation_type == "effect_propagation" {
        effect_propagation_instruction(report)
    } else {
        feedback_instruction_for_error_type(failure_type, Some(report))
    };

    if let Some(suggestion) = report.get("suggestion").and_then(Value::as_str) {
        if is_contextual_suggestion(suggestion) && !instruction.contains(suggestion) {
            instruction.push_str("\nVerifier suggestion (contextual): ");
            instruction.push_str(suggestion);
        } else if instruction.starts_with("Verification failed.") {
            instruction = format!("Verifier suggestion: {suggestion}");
        }
    }

    instruction
}

fn effect_mismatch_instruction(report: &Value) -> String {
    let effect_violation = report.get("effect_violation");
    let required = effect_violation
        .and_then(|violation| violation.get("required_effect"))
        .and_then(Value::as_str)
        .unwrap_or("the required effect");
    format!(
        "Effect `{required}` is used in the body but not declared in the effects list. Add `{required}` to the effects list."
    )
}

fn effect_propagation_instruction(report: &Value) -> String {
    let effect_violation = report.get("effect_violation");
    let caller = effect_violation
        .and_then(|violation| violation.get("caller"))
        .and_then(Value::as_str)
        .unwrap_or("the caller");
    let callee = effect_violation
        .and_then(|violation| violation.get("callee"))
        .and_then(Value::as_str)
        .unwrap_or("the callee");
    let missing = effect_violation
        .and_then(|violation| violation.get("missing_effects"))
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    format!(
        "Caller `{caller}` calls `{callee}` but does not propagate required effects {missing}. Add the missing effects to `{caller}`'s effects list."
    )
}

fn is_contextual_suggestion(suggestion: &str) -> bool {
    const MARKERS: &[&str] = &[
        "counterexample",
        "counter-example",
        "e.g.",
        "for example",
        "value",
        "when ",
        "because ",
        "specific",
        " = ",
    ];
    let lower = suggestion.to_lowercase();
    MARKERS.iter().any(|marker| lower.contains(marker))
}

#[cfg(test)]
mod tests {
    use super::{FailureTriageCategory as Category, OutcomeClass as Outcome, StructuredFeedback};
    use serde_json::json;

    #[test]
    fn triage_uses_structured_outcomes_without_interpreting_prose() {
        for (outcome, category, review, guidance) in [
            (
                Outcome::Refuted,
                Category::ContractViolation,
                false,
                "counterexample",
            ),
            (
                Outcome::ContradictorySpec,
                Category::ContradictorySpec,
                true,
                "conflicting",
            ),
            (Outcome::Vacuous, Category::VacuousSpec, false, "reachable"),
            (
                Outcome::Timeout,
                Category::SolverInconclusive,
                false,
                "timeout",
            ),
            (
                Outcome::ResourceLimit,
                Category::SolverInconclusive,
                false,
                "resource budget",
            ),
            (
                Outcome::UnsupportedFragment,
                Category::UnsupportedFragment,
                false,
                "fragment",
            ),
            (
                Outcome::EncodingError,
                Category::EncodingOrTypeError,
                false,
                "encoding",
            ),
            (
                Outcome::Unknown,
                Category::SolverInconclusive,
                false,
                "fragment",
            ),
        ] {
            let feedback = StructuredFeedback::from_report(&json!({
                "status": "failed",
                "outcome_class": outcome,
                "reason": "timeout or division by zero",
            }));
            let triage = feedback.failure_triage.unwrap();
            assert_eq!(triage.outcome_class, outcome);
            assert_eq!(triage.category, category);
            assert_eq!(triage.requires_human_review, review);
            assert!(triage.guidance.iter().any(|item| item.contains(guidance)));
            assert!(triage.repair_candidates.is_empty());
            assert!(!triage.weakening_warning);
        }
        let success = json!(StructuredFeedback::verification_passed());
        assert!(success.get("failure_triage").is_none());
    }

    #[test]
    fn triage_recognizes_explicit_missing_guards_and_underspecified_intent() {
        for (kind, category, review) in [
            (
                "division_by_zero",
                Category::MissingPreconditionOrGuard,
                false,
            ),
            (
                "precondition_violated",
                Category::MissingPreconditionOrGuard,
                false,
            ),
            (
                "underspecified_intent",
                Category::UnderspecifiedIntent,
                true,
            ),
        ] {
            let feedback =
                StructuredFeedback::verification_failed(Some(kind.to_string()), None, None, None);
            let triage = feedback.failure_triage.unwrap();
            assert_eq!(triage.category, category);
            assert_eq!(triage.requires_human_review, review);
        }
    }

    #[test]
    fn report_failure_types_produce_specific_structured_feedback() {
        for failure_type in [
            "precondition_violated",
            "effect_not_allowed",
            "linearity_violated",
            "temporal_effect_violated",
        ] {
            let report = json!({
                "status": "failed",
                "failure_type": failure_type,
                "violation_type": "effect_mismatch",
                "effect_violation": {"required_effect": "FileWrite"}
            });

            let feedback = StructuredFeedback::from_report(&report);

            assert_eq!(feedback.error_type.as_deref(), Some(failure_type));
            assert_ne!(
                feedback.feedback_instruction,
                "Verification failed. Review the verifier report and repair the atom."
            );
        }
    }
}
