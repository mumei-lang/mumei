use crate::canonical_contract::{
    canonical_contract_atom, CANONICAL_CONTRACT_HASH_ALGORITHM, CANONICAL_CONTRACT_HASH_SCOPE,
};
use crate::parser::Atom;
use crate::proof_cert::status;
use crate::verification::{ModuleEnv, SpecValidationResult, VerificationAssuranceMetadata};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ASSURANCE_CLASSIFICATION_SCHEMA_V1: &str = "mumei.assurance-classification/v1";
pub const ASSURANCE_CLASSIFICATION_BOUNDARY_V1: &str = "evidence classification only; it does not upgrade solver verdicts, prove termination, establish semantic equivalence, validate certificates, or model runtime resource exhaustion and panic/abort behavior";
pub const ASSURANCE_CLASSIFICATION_SCHEMA: &str = "mumei.assurance-classification/v2";
pub const ASSURANCE_CLASSIFICATION_BOUNDARY: &str = "evidence classification only; it does not upgrade solver verdicts, establish semantic equivalence, validate certificates, or model runtime resource exhaustion and panic/abort behavior; termination=proven is limited to schema-versioned structural loop-free non-recursive static-call closure evidence and excludes OS/runtime/time/resource behavior";

#[derive(Debug, Clone, Copy, Default)]
pub struct AssuranceEvidence<'a> {
    pub cover_results: &'a [Value],
    pub verification_metadata: Option<&'a VerificationAssuranceMetadata>,
    pub failure_message: Option<&'a str>,
    pub failure_type: Option<&'a str>,
    pub vacuity_check_enabled: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
pub struct AssuranceSubject<'a> {
    pub atom: &'a Atom,
    pub module_env: &'a ModuleEnv,
    pub content_hash: &'a str,
    pub proof_hash: &'a str,
    pub z3_result: &'a str,
    pub verification_status: &'a str,
    pub spec_validation: Option<&'a SpecValidationResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssuranceClassification {
    pub schema: String,
    pub boundary: String,
    pub atom_identity: AssuranceAtomIdentity,
    pub partial_correctness: AssuranceAttribute,
    pub termination: AssuranceAttribute,
    pub success_witness: AssuranceAttribute,
    pub vacuity: AssuranceAttribute,
    pub resource_exhaustion: AssuranceAttribute,
    pub panic_abort: AssuranceAttribute,
    pub covers: Vec<CoverAssurance>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssuranceAtomIdentity {
    pub name: String,
    pub content_hash: String,
    pub proof_hash: String,
    pub canonical_contract_hash: String,
    pub canonical_contract_hash_algorithm: String,
    pub canonical_contract_hash_scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssuranceAttribute {
    pub status: String,
    pub basis: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoverAssurance {
    pub clause: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub status: String,
    pub basis: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

fn attribute(status: &str, basis: &str, detail: Option<String>) -> AssuranceAttribute {
    AssuranceAttribute {
        status: status.to_string(),
        basis: basis.to_string(),
        detail,
    }
}

fn contains_ascii_case_insensitive(message: &str, needle: &str) -> bool {
    message
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

fn spec_validation_is_contradictory(validation: &SpecValidationResult) -> bool {
    !validation.is_satisfiable
        && matches!(
            validation.contradiction_kind.as_deref(),
            Some("requires_unsat" | "ensures_unsat" | "ensures_conflict" | "refinement_unsat")
        )
}

fn spec_validation_requires_unsat(validation: &SpecValidationResult) -> bool {
    !validation.is_satisfiable && validation.contradiction_kind.as_deref() == Some("requires_unsat")
}

fn partial_correctness(z3_result: &str, verification_status: &str) -> AssuranceAttribute {
    if matches!(
        z3_result,
        status::Z3_TIMEOUT | status::Z3_RESOURCE_LIMIT | status::Z3_UNKNOWN
    ) {
        return attribute(
            "unknown",
            "solver_inconclusive",
            Some("an inconclusive solver result is not a counterexample and must not be read as proof rejection".to_string()),
        );
    }
    match verification_status {
        status::VERIFIED => attribute("proven", "existing_verification_status", None),
        status::FAILED if z3_result == status::Z3_SAT => {
            attribute("rejected", "solver_counterexample", None)
        }
        status::FAILED => attribute("unknown", "failure_without_counterexample", None),
        status::TRUSTED => attribute("trusted", "existing_verification_status", None),
        status::SKIPPED | status::UNVERIFIABLE => {
            attribute("not_checked", "existing_verification_status", None)
        }
        _ => attribute("unknown", "existing_verification_status", None),
    }
}

fn partial_correctness_with_failure_context(
    z3_result: &str,
    verification_status: &str,
    spec_validation: Option<&SpecValidationResult>,
    failure_message: Option<&str>,
    failure_type: Option<&str>,
) -> AssuranceAttribute {
    if verification_status == status::FAILED {
        if let Some(kind) = spec_validation.and_then(|validation| {
            validation
                .contradiction_kind
                .as_deref()
                .filter(|_| !validation.is_satisfiable)
        }) {
            if spec_validation.is_some_and(spec_validation_is_contradictory) {
                return attribute(
                    "not_checked",
                    "contradictory_spec_before_proof",
                    Some("the verifier stopped at specification contradiction before a partial-correctness proof attempt; this is not a postcondition counterexample".to_string()),
                );
            }
            if kind.ends_with("_unknown") {
                return attribute(
                    "unknown",
                    "spec_validation_inconclusive_before_proof",
                    Some("specification validation was inconclusive before a partial-correctness proof attempt; this is not a postcondition counterexample".to_string()),
                );
            }
            return attribute(
                "not_checked",
                "spec_validation_failed_before_proof",
                Some("the verifier stopped during specification validation before a partial-correctness proof attempt; this is not a postcondition counterexample".to_string()),
            );
        }
    }
    if verification_status == status::FAILED
        && failure_message.is_some_and(|message| message.contains("Specification is vacuous"))
    {
        return attribute(
            "not_checked",
            "vacuity_control_failed_before_proof",
            Some("the mutation vacuity control stopped the run before a partial-correctness proof attempt; this is not a postcondition counterexample".to_string()),
        );
    }
    if verification_status == status::FAILED
        && failure_message.is_some_and(|message| {
            message.contains(" is unreachable: no execution satisfying requires")
        })
    {
        return attribute(
            "unknown",
            "progress_failure_without_postcondition_counterexample",
            Some("an unreachable cover is progress evidence, not by itself a partial-correctness counterexample".to_string()),
        );
    }
    if verification_status == status::FAILED
        && (failure_type == Some(crate::verification::FAILURE_TERMINATION_MEASURE_VIOLATED)
            || failure_message.is_some_and(|message| {
                contains_ascii_case_insensitive(message, "termination measure")
            }))
    {
        return attribute(
            "unknown",
            "termination_obligation_inconclusive",
            Some("a termination-measure failure does not by itself provide a partial-correctness counterexample".to_string()),
        );
    }
    partial_correctness(z3_result, verification_status)
}

fn termination(
    atom: &Atom,
    module_env: &ModuleEnv,
    failure_message: Option<&str>,
    failure_type: Option<&str>,
) -> AssuranceAttribute {
    if failure_type == Some(crate::verification::FAILURE_TERMINATION_MEASURE_VIOLATED)
        || failure_message
            .is_some_and(|message| contains_ascii_case_insensitive(message, "termination measure"))
    {
        return attribute(
            "unknown",
            "termination_check_inconclusive_or_rejected",
            Some(
                "the existing check rejected or could not establish the termination measure; this is not a total termination verdict"
                    .to_string(),
            ),
        );
    }
    let assessment = crate::structural_termination::assess_structural_termination(atom, module_env);
    if assessment.proven {
        return attribute(
            "proven",
            crate::structural_termination::STRUCTURAL_TERMINATION_BASIS,
            Some(crate::structural_termination::positive_evidence_detail(
                &assessment.closure,
            )),
        );
    }
    let reasons = if assessment.reasons.is_empty() {
        "outside_profile".to_string()
    } else {
        assessment.reasons.join(";")
    };
    attribute(
        "not_claimed",
        "structural_termination_outside_profile",
        Some(format!(
            "outside {}; reasons={reasons}",
            crate::structural_termination::STRUCTURAL_TERMINATION_BASIS
        )),
    )
}

fn cover_result_matches(result: &Value, clause: &str, label: Option<&str>) -> bool {
    if result.get("clause").and_then(Value::as_str) != Some(clause) {
        return false;
    }
    match label {
        Some(label) => result.get("label").and_then(Value::as_str) == Some(label),
        None => result.get("label").is_none_or(Value::is_null),
    }
}

fn cover_unreachable_in_failure(
    failure_message: Option<&str>,
    clause: &str,
    label: Option<&str>,
) -> bool {
    let Some(message) = failure_message else {
        return false;
    };
    let name = label.unwrap_or(clause);
    message.contains(&format!("cover \"{name}\" is unreachable"))
}

fn cover_unknown_in_message(message: Option<&str>, clause: &str, label: Option<&str>) -> bool {
    let Some(message) = message else {
        return false;
    };
    let name = label.unwrap_or(clause);
    let quoted = format!("{name:?}");
    message.contains(&format!("unknown while checking cover clause {quoted}"))
        || message.contains(&format!("reachability of cover clause {quoted} is unknown"))
}

fn cover_statuses(atom: &Atom, evidence: AssuranceEvidence<'_>) -> Vec<CoverAssurance> {
    atom.covers
        .iter()
        .map(|cover| {
            let clause = cover.clause.clone();
            let label = cover.label.clone();
            let (status, basis, detail) = if cover_unreachable_in_failure(
                evidence.failure_message,
                &cover.clause,
                cover.label.as_deref(),
            ) {
                (
                    "unreachable",
                    "solver_unsat_reachability",
                    Some("no execution satisfying the checked requires clauses reaches this cover".to_string()),
                )
            } else if let Some(result) = evidence
                .cover_results
                .iter()
                .find(|result| cover_result_matches(result, &cover.clause, cover.label.as_deref()))
            {
                match result.get("status").and_then(Value::as_str) {
                    Some("covered") => (
                        "reached",
                        "solver_model_witness",
                        Some("the witness is a solver model, not a runtime execution proof".to_string()),
                    ),
                    Some("unknown") => (
                        "unknown",
                        "solver_or_lowering_inconclusive",
                        None,
                    ),
                    _ => ("unknown", "unrecognized_cover_result", None),
                }
            } else if cover_unknown_in_message(
                evidence.failure_message,
                &cover.clause,
                cover.label.as_deref(),
            ) {
                ("unknown", "solver_or_lowering_inconclusive", None)
            } else {
                (
                    "not_checked",
                    "no_cover_evidence",
                    Some("the cover clause was absent, trusted, skipped, or verification stopped before reachability checking".to_string()),
                )
            };
            CoverAssurance {
                clause,
                label,
                status: status.to_string(),
                basis: basis.to_string(),
                detail,
            }
        })
        .collect()
}

fn success_witness(
    spec_validation: Option<&SpecValidationResult>,
    covers: &[CoverAssurance],
    partial_correctness_proven: bool,
) -> AssuranceAttribute {
    if spec_validation.is_some_and(spec_validation_is_contradictory) {
        return attribute(
            "impossible",
            "spec_validation_unsatisfiable",
            Some("the checked precondition/specification is contradictory, so no success witness exists".to_string()),
        );
    }
    if let Some(kind) = spec_validation.and_then(|validation| {
        validation
            .contradiction_kind
            .as_deref()
            .filter(|_| !validation.is_satisfiable)
    }) {
        if kind.ends_with("_unknown") {
            return attribute("unknown", "spec_validation_inconclusive", None);
        }
        return attribute(
            "not_checked",
            "spec_validation_failed_before_reachability",
            None,
        );
    }
    if covers.iter().any(|cover| cover.status == "reached") {
        if partial_correctness_proven {
            return attribute(
                "exists",
                "solver_cover_witness",
                Some("at least one declared cover has a solver-model witness and partial correctness is proven; this is finite evidence, not runtime execution, termination, or total correctness".to_string()),
            );
        }
        return attribute(
            "unknown",
            "cover_witness_without_partial_correctness",
            Some("a cover witness exists, but without proven partial correctness it does not establish a success witness".to_string()),
        );
    }
    if covers.iter().any(|cover| cover.status == "unknown") {
        return attribute("unknown", "cover_reachability_inconclusive", None);
    }
    attribute("not_checked", "no_positive_reachability_evidence", None)
}

fn vacuity(
    spec_validation: Option<&SpecValidationResult>,
    evidence: AssuranceEvidence<'_>,
) -> AssuranceAttribute {
    if spec_validation.is_some_and(spec_validation_requires_unsat) {
        return attribute(
            "vacuous",
            "contradictory_requires",
            Some("unsatisfiable preconditions make postcondition evidence vacuous".to_string()),
        );
    }
    if let Some(kind) = spec_validation.and_then(|validation| {
        validation
            .contradiction_kind
            .as_deref()
            .filter(|_| !validation.is_satisfiable)
    }) {
        if kind.ends_with("_unknown") {
            return attribute("unknown", "spec_validation_inconclusive", None);
        }
        return attribute("not_checked", "spec_validation_failed_before_vacuity", None);
    }
    if evidence
        .failure_message
        .is_some_and(|message| message.contains("Specification is vacuous"))
    {
        return attribute(
            "vacuous",
            "mutation_negative_control",
            Some("at least one behavior mutant still satisfied the specification".to_string()),
        );
    }
    if let Some(summary) = evidence
        .verification_metadata
        .and_then(|metadata| metadata.vacuity.as_ref())
    {
        if summary.total_mutations_tested == 0 {
            return attribute(
                "not_checked",
                "no_mutation_sites",
                Some("the mutation control found no behavior mutation sites, so it provides no non-vacuity evidence".to_string()),
            );
        }
        if summary.survived_mutations > 0 {
            return attribute(
                "vacuous",
                "mutation_negative_control",
                Some(format!(
                    "{} behavior mutant(s) survived the specification",
                    summary.survived_mutations
                )),
            );
        }
        if summary.unanalyzable_mutations > 0 {
            return attribute(
                "unknown",
                "mutation_analysis_incomplete",
                Some(format!(
                    "{} mutation result(s) were unanalyzable, so non-vacuity is not established",
                    summary.unanalyzable_mutations
                )),
            );
        }
        return attribute(
            "not_vacuous",
            "mutation_negative_control",
            Some(format!(
                "all {} tested mutant(s) were killed; this is mutation evidence within the checked operators, not a universal non-vacuity proof",
                summary.total_mutations_tested
            )),
        );
    }
    let basis = match evidence.vacuity_check_enabled {
        Some(true) => "vacuity_check_requested_but_no_machine_readable_summary",
        Some(false) => "vacuity_check_not_requested",
        None => "vacuity_check_status_unavailable",
    };
    attribute("not_checked", basis, None)
}

pub fn classify_atom_assurance(
    subject: AssuranceSubject<'_>,
    evidence: AssuranceEvidence<'_>,
) -> AssuranceClassification {
    let AssuranceSubject {
        atom,
        module_env,
        content_hash,
        proof_hash,
        z3_result,
        verification_status,
        spec_validation,
    } = subject;
    let canonical = canonical_contract_atom(atom, module_env);
    let covers = cover_statuses(atom, evidence);
    let partial_correctness = partial_correctness_with_failure_context(
        z3_result,
        verification_status,
        spec_validation,
        evidence.failure_message,
        evidence.failure_type,
    );
    let success_witness = success_witness(
        spec_validation,
        &covers,
        partial_correctness.status == "proven",
    );
    let noreturn_ffi_names = crate::noreturn_ffi::noreturn_ffi_in_closure(atom, module_env);
    let mut success_witness = success_witness;
    if !noreturn_ffi_names.is_empty() && success_witness.status == "exists" {
        success_witness = attribute(
            "unknown",
            "cover_witness_assumes_ffi_return",
            Some(format!(
                "cover witness evidence assumes the known no-return extern call(s) return: {}",
                noreturn_ffi_names.join(", ")
            )),
        );
    }
    let panic_abort = if noreturn_ffi_names.is_empty() {
        attribute(
            "outside_model",
            "panic_abort_not_modeled",
            Some("panic and abort behavior are outside the current verification model".to_string()),
        )
    } else {
        attribute(
            "allowed",
            "known_noreturn_ffi_call",
            Some(format!(
                "known no-return extern call(s): {}; extern contracts cannot express non-return",
                noreturn_ffi_names.join(", ")
            )),
        )
    };
    AssuranceClassification {
        schema: ASSURANCE_CLASSIFICATION_SCHEMA.to_string(),
        boundary: ASSURANCE_CLASSIFICATION_BOUNDARY.to_string(),
        atom_identity: AssuranceAtomIdentity {
            name: atom.name.clone(),
            content_hash: content_hash.to_string(),
            proof_hash: proof_hash.to_string(),
            canonical_contract_hash: canonical.canonical_contract_hash,
            canonical_contract_hash_algorithm: CANONICAL_CONTRACT_HASH_ALGORITHM.to_string(),
            canonical_contract_hash_scope: CANONICAL_CONTRACT_HASH_SCOPE.to_string(),
        },
        partial_correctness,
        termination: termination(
            atom,
            module_env,
            evidence.failure_message,
            evidence.failure_type,
        ),
        success_witness,
        vacuity: vacuity(spec_validation, evidence),
        resource_exhaustion: attribute(
            "outside_model",
            "runtime_resources_not_modeled",
            Some("time, memory, and other runtime resource exhaustion are not modeled by the verifier".to_string()),
        ),
        panic_abort,
        covers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::VacuityAssuranceMetadata;
    use serde_json::json;

    fn atom(source: &str) -> Atom {
        crate::parser::parse_atom(source)
    }

    fn subject<'a>(atom: &'a Atom, module_env: &'a ModuleEnv) -> AssuranceSubject<'a> {
        AssuranceSubject {
            atom,
            module_env,
            content_hash: "content",
            proof_hash: "proof",
            z3_result: status::Z3_UNSAT,
            verification_status: status::VERIFIED,
            spec_validation: None,
        }
    }

    fn module_env_with_extern(name: &str, param_types: &[&str], return_type: &str) -> ModuleEnv {
        let function = crate::parser::ExternFn {
            name: name.to_string(),
            param_names: (0..param_types.len())
                .map(|index| format!("arg{index}"))
                .collect(),
            param_types: param_types
                .iter()
                .map(|param| (*param).to_string())
                .collect(),
            return_type: return_type.to_string(),
            requires: None,
            ensures: None,
            span: crate::parser::Span::default(),
        };
        let block = crate::parser::ExternBlock {
            language: "C".to_string(),
            functions: vec![function.clone()],
            span: crate::parser::Span::default(),
        };
        let mut module_env = ModuleEnv::new();
        module_env.register_extern_block(&block);
        module_env.register_atom(&crate::trust_boundary::extern_fn_as_trusted_atom(&function));
        module_env
    }

    #[test]
    fn strong_mutation_summary_is_not_vacuous_but_scoped() {
        let atom =
            atom("atom add(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let module_env = ModuleEnv::new();
        let metadata = VerificationAssuranceMetadata {
            vacuity: Some(VacuityAssuranceMetadata {
                total_mutations_tested: 1,
                killed_mutations: 1,
                survived_mutations: 0,
                unanalyzable_mutations: 0,
            }),
        };
        let classification = classify_atom_assurance(
            subject(&atom, &module_env),
            AssuranceEvidence {
                verification_metadata: Some(&metadata),
                vacuity_check_enabled: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(classification.vacuity.status, "not_vacuous");
        assert!(classification
            .vacuity
            .detail
            .expect("detail")
            .contains("not a universal"));
    }

    #[test]
    fn unanalyzable_mutants_do_not_become_non_vacuity() {
        let atom =
            atom("atom add(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let module_env = ModuleEnv::new();
        let metadata = VerificationAssuranceMetadata {
            vacuity: Some(VacuityAssuranceMetadata {
                total_mutations_tested: 2,
                killed_mutations: 1,
                survived_mutations: 0,
                unanalyzable_mutations: 1,
            }),
        };
        let classification = classify_atom_assurance(
            subject(&atom, &module_env),
            AssuranceEvidence {
                verification_metadata: Some(&metadata),
                vacuity_check_enabled: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(classification.vacuity.status, "unknown");
    }

    #[test]
    fn zero_mutants_do_not_establish_non_vacuity() {
        let atom =
            atom("atom id(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let module_env = ModuleEnv::new();
        let metadata = VerificationAssuranceMetadata {
            vacuity: Some(VacuityAssuranceMetadata::default()),
        };
        let classification = classify_atom_assurance(
            subject(&atom, &module_env),
            AssuranceEvidence {
                verification_metadata: Some(&metadata),
                vacuity_check_enabled: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(classification.vacuity.status, "not_checked");
        assert_eq!(classification.vacuity.basis, "no_mutation_sites");
    }

    #[test]
    fn cover_witness_implies_success_witness_existence_only() {
        let atom = atom(
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\ncover \"positive\": x > 0;\nbody: x;\n",
        );
        let module_env = ModuleEnv::new();
        let covers = vec![json!({
            "clause": "x > 0",
            "label": "positive",
            "status": "covered",
            "witness": {"x": 1}
        })];
        let classification = classify_atom_assurance(
            subject(&atom, &module_env),
            AssuranceEvidence {
                cover_results: &covers,
                ..Default::default()
            },
        );
        assert_eq!(classification.covers[0].status, "reached");
        assert_eq!(classification.success_witness.status, "exists");
        assert_eq!(classification.termination.status, "proven");
        assert_eq!(
            classification.termination.basis,
            crate::structural_termination::STRUCTURAL_TERMINATION_BASIS
        );
        assert_eq!(classification.resource_exhaustion.status, "outside_model");
    }

    #[test]
    fn known_noreturn_ffi_marks_panic_allowed_and_downgrades_a_reached_cover() {
        let atom = atom(
            "atom f(x: i64) -> i64\nrequires: x >= 0;\nensures: result == x;\ncover \"positive\": x > 0;\nbody: { abort(); x };\n",
        );
        let module_env = module_env_with_extern("abort", &[], "void");
        let covers = vec![json!({
            "clause": "x > 0",
            "label": "positive",
            "status": "covered",
            "witness": {"x": 1}
        })];

        let classification = classify_atom_assurance(
            subject(&atom, &module_env),
            AssuranceEvidence {
                cover_results: &covers,
                ..Default::default()
            },
        );

        assert_eq!(classification.panic_abort.status, "allowed");
        assert_eq!(classification.panic_abort.basis, "known_noreturn_ffi_call");
        let panic_detail = classification
            .panic_abort
            .detail
            .as_deref()
            .unwrap_or_default();
        assert!(panic_detail.contains("abort"));
        assert!(panic_detail.contains("extern contracts cannot express non-return"));
        assert_eq!(classification.success_witness.status, "unknown");
        assert_eq!(
            classification.success_witness.basis,
            "cover_witness_assumes_ffi_return"
        );
    }

    #[test]
    fn puts_extern_does_not_change_panic_or_reached_cover_assurance() {
        let atom = atom(
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\ncover \"positive\": x > 0;\nbody: { puts(\"message\"); x };\n",
        );
        let module_env = module_env_with_extern("puts", &["Str"], "i64");
        let covers = vec![json!({
            "clause": "x > 0",
            "label": "positive",
            "status": "covered",
            "witness": {"x": 1}
        })];

        let classification = classify_atom_assurance(
            subject(&atom, &module_env),
            AssuranceEvidence {
                cover_results: &covers,
                ..Default::default()
            },
        );

        assert_eq!(classification.panic_abort.status, "outside_model");
        assert_eq!(classification.panic_abort.basis, "panic_abort_not_modeled");
        assert_eq!(classification.success_witness.status, "exists");
        assert_eq!(classification.success_witness.basis, "solver_cover_witness");
    }

    #[test]
    fn cover_witness_without_partial_correctness_does_not_establish_success() {
        let atom = atom(
            "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\ncover \"positive\": x > 0;\nbody: x;\n",
        );
        let module_env = ModuleEnv::new();
        let covers = vec![json!({
            "clause": "x > 0",
            "label": "positive",
            "status": "covered"
        })];
        let mut subject = subject(&atom, &module_env);
        subject.verification_status = status::FAILED;
        subject.z3_result = status::Z3_UNKNOWN;
        let classification = classify_atom_assurance(
            subject,
            AssuranceEvidence {
                cover_results: &covers,
                ..Default::default()
            },
        );
        assert_eq!(classification.success_witness.status, "unknown");
        assert_eq!(
            classification.success_witness.basis,
            "cover_witness_without_partial_correctness"
        );
    }

    #[test]
    fn missing_producer_context_does_not_claim_vacuity_check_was_not_requested() {
        let atom =
            atom("atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let module_env = ModuleEnv::new();
        let classification =
            classify_atom_assurance(subject(&atom, &module_env), AssuranceEvidence::default());
        assert_eq!(classification.vacuity.status, "not_checked");
        assert_eq!(
            classification.vacuity.basis,
            "vacuity_check_status_unavailable"
        );
    }

    #[test]
    fn solver_timeout_and_resource_limit_are_inconclusive_not_rejection_or_termination_refutation()
    {
        let atom =
            atom("atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n");
        let module_env = ModuleEnv::new();
        for z3_result in [status::Z3_TIMEOUT, status::Z3_RESOURCE_LIMIT] {
            let mut subject = subject(&atom, &module_env);
            subject.z3_result = z3_result;
            subject.verification_status = status::FAILED;
            let classification = classify_atom_assurance(subject, AssuranceEvidence::default());
            assert_eq!(classification.partial_correctness.status, "unknown");
            assert_eq!(
                classification.partial_correctness.basis,
                "solver_inconclusive"
            );
            assert_eq!(classification.termination.status, "proven");
            assert_ne!(classification.success_witness.status, "exists");
            assert!(classification.covers.is_empty());
            assert_eq!(classification.resource_exhaustion.status, "outside_model");
            assert_eq!(classification.panic_abort.status, "outside_model");
        }
    }
}
