use super::{ProofCertificate, ProofEncoding};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const EVIDENCE_GENERATION_SCHEMA: &str = "mumei.evidence-generation/v1";
pub const EVIDENCE_PIN_SCHEMA: &str = "mumei.evidence-pin/v1";
pub const EXECUTION_ENVELOPE_DEFERRED_DETAIL: &str = "execution-envelope provenance is operational policy, not semantic evidence identity; solver timeout/resource bounds are not represented as semantic evidence strength in v1";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum F64ModelEvidence {
    ExactRational,
    Ieee754,
}

impl F64ModelEvidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExactRational => "exact_rational",
            Self::Ieee754 => "ieee754",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SemanticModelEvidence {
    pub integer_encoding: ProofEncoding,
    pub f64_model: F64ModelEvidence,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AdditionalCheckEvidence {
    pub fixed_width_overflow_check: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AssuranceCheckEvidence {
    pub vacuity_check: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExecutionEnvelopeEvidence {
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EvidenceGenerationMetadata {
    pub schema: String,
    pub semantic_model: SemanticModelEvidence,
    pub additional_checks: AdditionalCheckEvidence,
    pub assurance_checks: AssuranceCheckEvidence,
    pub execution_envelope: ExecutionEnvelopeEvidence,
}

impl EvidenceGenerationMetadata {
    pub fn new(
        integer_encoding: ProofEncoding,
        ieee754_f64: bool,
        fixed_width_overflow_check: bool,
        vacuity_check: bool,
    ) -> Self {
        Self {
            schema: EVIDENCE_GENERATION_SCHEMA.to_string(),
            semantic_model: SemanticModelEvidence {
                integer_encoding,
                f64_model: if ieee754_f64 {
                    F64ModelEvidence::Ieee754
                } else {
                    F64ModelEvidence::ExactRational
                },
            },
            additional_checks: AdditionalCheckEvidence {
                fixed_width_overflow_check,
            },
            assurance_checks: AssuranceCheckEvidence { vacuity_check },
            execution_envelope: ExecutionEnvelopeEvidence {
                status: "deferred".to_string(),
                detail: EXECUTION_ENVELOPE_DEFERRED_DETAIL.to_string(),
            },
        }
    }
}

/// Attach run-level effective evidence-generation metadata after the per-atom
/// `encoding` field has been finalized. The helper deliberately consumes the
/// exported encoding rather than re-deriving it so the structured metadata
/// cannot drift from the bridge-compatible field while both exist.
pub fn apply_evidence_generation_metadata(
    cert: &mut ProofCertificate,
    ieee754_f64: bool,
    fixed_width_overflow_check: bool,
    vacuity_check: bool,
) {
    for atom in &mut cert.atoms {
        atom.evidence_generation = Some(EvidenceGenerationMetadata::new(
            atom.encoding,
            ieee754_f64,
            fixed_width_overflow_check,
            vacuity_check,
        ));
    }
}

pub(crate) fn deserialize_optional_evidence_generation<'de, D>(
    deserializer: D,
) -> Result<Option<EvidenceGenerationMetadata>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Err(serde::de::Error::custom(
            "evidence_generation must be omitted rather than null",
        ));
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

pub(crate) fn validate_current_evidence_generation(cert: &ProofCertificate) -> Result<(), String> {
    for atom in &cert.atoms {
        let Some(metadata) = atom.evidence_generation.as_ref() else {
            continue;
        };
        if metadata.schema != EVIDENCE_GENERATION_SCHEMA {
            continue;
        }
        if metadata.execution_envelope.status != "deferred"
            || metadata.execution_envelope.detail.trim().is_empty()
        {
            return Err(format!(
                "atom '{}' has invalid mumei.evidence-generation/v1 execution envelope metadata",
                atom.name
            ));
        }
        if metadata.semantic_model.integer_encoding != atom.encoding {
            return Err(format!(
                "atom '{}' has inconsistent integer encoding metadata",
                atom.name
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidencePin {
    schema: String,
    defaults: EvidencePinExpectation,
    #[serde(default)]
    atoms: BTreeMap<String, EvidencePinExpectation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidencePinExpectation {
    #[serde(default)]
    semantic_model: Option<SemanticModelPin>,
    #[serde(default)]
    additional_checks: Option<AdditionalChecksPin>,
    #[serde(default)]
    assurance_checks: Option<AssuranceChecksPin>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SemanticModelPin {
    #[serde(default)]
    integer_encoding: Option<String>,
    #[serde(default)]
    f64_model: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdditionalChecksPin {
    #[serde(default)]
    fixed_width_overflow_check: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssuranceChecksPin {
    #[serde(default)]
    vacuity_check: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct EvidencePinMismatch {
    pub atom: String,
    pub dimension: &'static str,
    pub expected: Value,
    pub observed: Value,
    pub reason: &'static str,
}

impl EvidencePin {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        crate::strict_json::parse(bytes).map_err(|error| error.to_string())?;
        let canonical: Value = serde_json::from_slice(bytes)
            .map_err(|_| "invalid evidence pin JSON shape".to_string())?;
        if contains_null(&canonical) {
            return Err("invalid evidence pin JSON shape".to_string());
        }
        let pin: Self = serde_json::from_value(canonical)
            .map_err(|_| "invalid evidence pin JSON shape".to_string())?;
        if pin.schema != EVIDENCE_PIN_SCHEMA {
            return Err("unsupported evidence pin schema".to_string());
        }
        pin.defaults.validate()?;
        for expectation in pin.atoms.values() {
            expectation.validate()?;
        }
        Ok(pin)
    }

    pub fn mismatches(&self, cert: &ProofCertificate) -> Vec<EvidencePinMismatch> {
        let mut mismatches = Vec::new();
        if cert.atoms.is_empty() {
            mismatches.push(EvidencePinMismatch {
                atom: "<certificate>".to_string(),
                dimension: "atom_coverage",
                expected: Value::from("at least one certificate atom"),
                observed: Value::from(0),
                reason: "empty_certificate",
            });
            return mismatches;
        }
        let duplicate_names: BTreeSet<String> = {
            let mut seen = BTreeSet::new();
            let mut duplicates = BTreeSet::new();
            for atom in &cert.atoms {
                if !seen.insert(atom.name.clone()) {
                    duplicates.insert(atom.name.clone());
                }
            }
            duplicates
        };
        if !duplicate_names.is_empty() {
            for name in duplicate_names {
                let observed = cert.atoms.iter().filter(|atom| atom.name == name).count();
                mismatches.push(EvidencePinMismatch {
                    atom: name,
                    dimension: "atom_identity",
                    expected: Value::from("unique atom name"),
                    observed: Value::from(observed),
                    reason: "duplicate_atom_identity",
                });
            }
            return mismatches;
        }
        for atom in &cert.atoms {
            let override_expectation = self.atoms.get(&atom.name);
            let default_semantic = self.defaults.semantic_model.as_ref();
            let override_semantic =
                override_expectation.and_then(|expectation| expectation.semantic_model.as_ref());
            let default_additional = self.defaults.additional_checks.as_ref();
            let override_additional =
                override_expectation.and_then(|expectation| expectation.additional_checks.as_ref());
            let default_assurance = self.defaults.assurance_checks.as_ref();
            let override_assurance =
                override_expectation.and_then(|expectation| expectation.assurance_checks.as_ref());
            let evidence = atom.evidence_generation.as_ref();
            if !metadata_is_current(evidence) {
                mismatches.push(EvidencePinMismatch {
                    atom: atom.name.clone(),
                    dimension: "evidence_generation",
                    expected: Value::from("current mumei.evidence-generation/v1"),
                    observed: evidence.map_or(Value::Null, |_| {
                        Value::from("unsupported evidence-generation schema")
                    }),
                    reason: "unknown_generation_evidence",
                });
                continue;
            }
            if evidence
                .is_some_and(|metadata| metadata.semantic_model.integer_encoding != atom.encoding)
            {
                mismatches.push(EvidencePinMismatch {
                    atom: atom.name.clone(),
                    dimension: "semantic_model.integer_encoding",
                    expected: Value::from(atom.encoding.as_str()),
                    observed: evidence.map_or(Value::Null, |metadata| {
                        Value::from(metadata.semantic_model.integer_encoding.as_str())
                    }),
                    reason: "legacy_encoding_inconsistent",
                });
            }
            compare_semantic_dimension(
                &mut mismatches,
                &atom.name,
                "semantic_model.integer_encoding",
                override_semantic
                    .and_then(|model| model.integer_encoding.as_deref())
                    .or_else(|| {
                        default_semantic.and_then(|model| model.integer_encoding.as_deref())
                    }),
                evidence.map(|metadata| metadata.semantic_model.integer_encoding.as_str()),
                evidence,
            );
            compare_semantic_dimension(
                &mut mismatches,
                &atom.name,
                "semantic_model.f64_model",
                override_semantic
                    .and_then(|model| model.f64_model.as_deref())
                    .or_else(|| default_semantic.and_then(|model| model.f64_model.as_deref())),
                evidence.map(|metadata| metadata.semantic_model.f64_model.as_str()),
                evidence,
            );
            compare_strength_dimension(
                &mut mismatches,
                &atom.name,
                "additional_checks.fixed_width_overflow_check",
                override_additional
                    .and_then(|checks| checks.fixed_width_overflow_check.as_deref())
                    .or_else(|| {
                        default_additional
                            .and_then(|checks| checks.fixed_width_overflow_check.as_deref())
                    }),
                evidence.map(|metadata| metadata.additional_checks.fixed_width_overflow_check),
                evidence,
            );
            compare_strength_dimension(
                &mut mismatches,
                &atom.name,
                "assurance_checks.vacuity_check",
                override_assurance
                    .and_then(|checks| checks.vacuity_check.as_deref())
                    .or_else(|| {
                        default_assurance.and_then(|checks| checks.vacuity_check.as_deref())
                    }),
                evidence.map(|metadata| metadata.assurance_checks.vacuity_check),
                evidence,
            );
        }
        for name in self
            .atoms
            .keys()
            .filter(|name| !cert.atoms.iter().any(|atom| &atom.name == *name))
        {
            mismatches.push(EvidencePinMismatch {
                atom: name.clone(),
                dimension: "atom_presence",
                expected: Value::from("present"),
                observed: Value::Null,
                reason: "pinned_atom_missing",
            });
        }
        mismatches
    }
}

impl EvidencePinExpectation {
    fn validate(&self) -> Result<(), String> {
        if let Some(model) = &self.semantic_model {
            validate_semantic_value(
                "semantic_model.integer_encoding",
                model.integer_encoding.as_deref(),
                &["int", "bv64"],
            )?;
            validate_semantic_value(
                "semantic_model.f64_model",
                model.f64_model.as_deref(),
                &["exact_rational", "ieee754"],
            )?;
        }
        if let Some(checks) = &self.additional_checks {
            validate_strength_value(
                "additional_checks.fixed_width_overflow_check",
                checks.fixed_width_overflow_check.as_deref(),
            )?;
        }
        if let Some(checks) = &self.assurance_checks {
            validate_strength_value(
                "assurance_checks.vacuity_check",
                checks.vacuity_check.as_deref(),
            )?;
        }
        Ok(())
    }
}

fn contains_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(values) => values.iter().any(contains_null),
        Value::Object(fields) => fields.values().any(contains_null),
        _ => false,
    }
}

fn validate_semantic_value(
    dimension: &str,
    value: Option<&str>,
    allowed: &[&str],
) -> Result<(), String> {
    if let Some(value) = value {
        if value != "*" && !allowed.contains(&value) {
            return Err(format!("invalid evidence pin value for {dimension}"));
        }
    }
    Ok(())
}

fn validate_strength_value(dimension: &str, value: Option<&str>) -> Result<(), String> {
    if let Some(value) = value {
        if !matches!(value, "required" | "unconstrained") {
            return Err(format!("invalid evidence pin value for {dimension}"));
        }
    }
    Ok(())
}

fn metadata_is_current(evidence: Option<&EvidenceGenerationMetadata>) -> bool {
    evidence.is_some_and(|metadata| {
        metadata.schema == EVIDENCE_GENERATION_SCHEMA
            && metadata.execution_envelope.status == "deferred"
            && !metadata.execution_envelope.detail.trim().is_empty()
    })
}

fn compare_semantic_dimension(
    mismatches: &mut Vec<EvidencePinMismatch>,
    atom: &str,
    dimension: &'static str,
    expected: Option<&str>,
    observed: Option<&str>,
    evidence: Option<&EvidenceGenerationMetadata>,
) {
    let Some(expected) = expected else {
        return;
    };
    if expected == "*" {
        return;
    }
    if !metadata_is_current(evidence) {
        mismatches.push(EvidencePinMismatch {
            atom: atom.to_string(),
            dimension,
            expected: Value::from(expected),
            observed: Value::Null,
            reason: "unknown_generation_evidence",
        });
    } else if observed != Some(expected) {
        mismatches.push(EvidencePinMismatch {
            atom: atom.to_string(),
            dimension,
            expected: Value::from(expected),
            observed: observed.map_or(Value::Null, Value::from),
            reason: "semantic_model_mismatch",
        });
    }
}

fn compare_strength_dimension(
    mismatches: &mut Vec<EvidencePinMismatch>,
    atom: &str,
    dimension: &'static str,
    expected: Option<&str>,
    observed: Option<bool>,
    evidence: Option<&EvidenceGenerationMetadata>,
) {
    if expected != Some("required") {
        return;
    }
    if !metadata_is_current(evidence) {
        mismatches.push(EvidencePinMismatch {
            atom: atom.to_string(),
            dimension,
            expected: Value::from("required"),
            observed: Value::Null,
            reason: "unknown_generation_evidence",
        });
    } else if observed != Some(true) {
        mismatches.push(EvidencePinMismatch {
            atom: atom.to_string(),
            dimension,
            expected: Value::from("required"),
            observed: observed.map_or(Value::Null, Value::from),
            reason: "minimum_strength_not_met",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_pin(source: &str) -> EvidencePin {
        EvidencePin::parse(source.as_bytes()).expect("valid pin")
    }

    fn cert_with_metadata(metadata: Option<EvidenceGenerationMetadata>) -> ProofCertificate {
        let atom = super::super::AtomCertificate {
            name: "atom".to_string(),
            z3_check_result: "unsat".to_string(),
            cover_solver_unknown: false,
            content_hash: "a".repeat(64),
            status: "verified".to_string(),
            reused_from_store: false,
            verification_reuse: None,
            acceptance_path: None,
            skipped_clause_details: vec![],
            spec_validation_result: None,
            assurance_classification: None,
            proof_hash: "b".repeat(64),
            dependencies: vec![],
            dependency_hashes: None,
            effects: vec![],
            requires: "true".to_string(),
            ensures: "true".to_string(),
            assumed_clauses: vec![],
            forall_constraints: vec![],
            body_expr: "1".to_string(),
            body_summary: "1".to_string(),
            z3_result_class: "unsat".to_string(),
            encoding: ProofEncoding::Int,
            evidence_generation: metadata,
            escalation_reason: None,
            logic_fragment_tag: None,
            logic_fragment_tags: vec![],
            translator_version: String::new(),
            binder_mapping: Default::default(),
            bridge_lemma_hash: String::new(),
            manual_lemma_reason: None,
            translator_ir: Default::default(),
            lean_metadata: None,
            lean_result_metadata: None,
            escalation_evidence: Default::default(),
            lean_dual_check: None,
            counterexample_validation: None,
            reconstruction_loss: None,
            self_correction_metadata: None,
            symbol_provenance: vec![],
            unused_hypotheses: None,
            solver_process_metadata: None,
            retry_policy_fingerprint: None,
            attempt_summary: None,
            cost_success_metrics: None,
        };
        ProofCertificate {
            version: "1.1".to_string(),
            timestamp: "1970-01-01T00:00:00Z".to_string(),
            mumei_version: "test".to_string(),
            z3_version: "test".to_string(),
            file: "test.mm".to_string(),
            atoms: vec![atom],
            reconstruction_loss: None,
            self_correction_summary: None,
            package_name: None,
            package_version: None,
            certificate_hash: String::new(),
            all_verified: true,
            harness_contract: None,
            intent_fidelity: None,
            artifact_paths: None,
            budget_policy_fingerprint: None,
            verifier_policy_version: 1,
            core_build_identity: None,
            std_tree_digest: None,
            runtime_effective_configuration: None,
        }
    }

    #[test]
    fn exact_semantic_dimension_compares_equality() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"int","f64_model":"exact_rational"}}
        }"#,
        );
        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, false);
        assert!(pin
            .mismatches(&cert_with_metadata(Some(metadata)))
            .is_empty());

        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, true, false, false);
        let mismatches = pin.mismatches(&cert_with_metadata(Some(metadata)));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].dimension, "semantic_model.f64_model");
    }

    #[test]
    fn wildcard_semantic_dimension_accepts_run_wide_irrelevant_mode() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"int","f64_model":"*"}}
        }"#,
        );
        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, true, false, false);
        assert!(pin
            .mismatches(&cert_with_metadata(Some(metadata)))
            .is_empty());
    }

    #[test]
    fn missing_metadata_is_unknown_generation_not_default_mode() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"int"},"additional_checks":{"fixed_width_overflow_check":"required"}}
        }"#,
        );
        let mismatches = pin.mismatches(&cert_with_metadata(None));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].dimension, "evidence_generation");
        assert_eq!(mismatches[0].reason, "unknown_generation_evidence");
    }

    #[test]
    fn missing_metadata_fails_even_when_every_dimension_is_unconstrained() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"*","f64_model":"*"}}
        }"#,
        );
        let mismatches = pin.mismatches(&cert_with_metadata(None));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].dimension, "evidence_generation");
        assert_eq!(mismatches[0].reason, "unknown_generation_evidence");
    }

    #[test]
    fn additional_check_is_minimum_strength_not_equality() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"additional_checks":{"fixed_width_overflow_check":"unconstrained"}}
        }"#,
        );
        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, true, false);
        assert!(pin
            .mismatches(&cert_with_metadata(Some(metadata.clone())))
            .is_empty());

        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"additional_checks":{"fixed_width_overflow_check":"required"}}
        }"#,
        );
        assert!(pin
            .mismatches(&cert_with_metadata(Some(metadata)))
            .is_empty());
        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, false);
        let mismatches = pin.mismatches(&cert_with_metadata(Some(metadata)));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].reason, "minimum_strength_not_met");
    }

    #[test]
    fn atom_override_merges_leaf_by_leaf_with_run_defaults() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{
            "semantic_model":{"f64_model":"ieee754"},
            "additional_checks":{"fixed_width_overflow_check":"required"}
          },
          "atoms":{"atom":{"semantic_model":{"integer_encoding":"int"}}}
        }"#,
        );
        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, false);
        let mismatches = pin.mismatches(&cert_with_metadata(Some(metadata)));
        assert_eq!(mismatches.len(), 2);
        assert!(mismatches
            .iter()
            .any(|mismatch| mismatch.dimension == "semantic_model.f64_model"));
        assert!(mismatches.iter().any(|mismatch| {
            mismatch.dimension == "additional_checks.fixed_width_overflow_check"
        }));
    }

    #[test]
    fn legacy_encoding_and_structured_integer_encoding_must_agree() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{}
        }"#,
        );
        let metadata = EvidenceGenerationMetadata::new(ProofEncoding::Bv64, false, false, false);
        let mismatches = pin.mismatches(&cert_with_metadata(Some(metadata)));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].reason, "legacy_encoding_inconsistent");
    }

    #[test]
    fn unsupported_execution_envelope_shape_is_unknown_generation_evidence() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"int"}}
        }"#,
        );
        let mut metadata = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, false);
        metadata.execution_envelope.status = "active".to_string();
        let mismatches = pin.mismatches(&cert_with_metadata(Some(metadata)));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].reason, "unknown_generation_evidence");
    }

    #[test]
    fn duplicate_atom_names_are_ambiguous_identity_and_fail_closed() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"*"}}
        }"#,
        );
        let mut cert = cert_with_metadata(Some(EvidenceGenerationMetadata::new(
            ProofEncoding::Int,
            false,
            false,
            false,
        )));
        cert.atoms.push(cert.atoms[0].clone());
        let mismatches = pin.mismatches(&cert);
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].dimension, "atom_identity");
        assert_eq!(mismatches[0].reason, "duplicate_atom_identity");
    }

    #[test]
    fn empty_certificate_does_not_vacuously_satisfy_a_pin() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{}
        }"#,
        );
        let mut cert = cert_with_metadata(None);
        cert.atoms.clear();
        let mismatches = pin.mismatches(&cert);
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].dimension, "atom_coverage");
        assert_eq!(mismatches[0].reason, "empty_certificate");
    }

    #[test]
    fn explicitly_pinned_atom_must_be_present_in_the_certificate() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"semantic_model":{"integer_encoding":"*"}},
          "atoms":{"missing":{"semantic_model":{"integer_encoding":"int"}}}
        }"#,
        );
        let mismatches = pin.mismatches(&cert_with_metadata(Some(
            EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, false),
        )));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].atom, "missing");
        assert_eq!(mismatches[0].dimension, "atom_presence");
        assert_eq!(mismatches[0].reason, "pinned_atom_missing");
    }

    #[test]
    fn assurance_check_is_minimum_strength_and_unsupported_schema_is_unknown() {
        let pin = parse_pin(
            r#"{
          "schema":"mumei.evidence-pin/v1",
          "defaults":{"assurance_checks":{"vacuity_check":"required"}}
        }"#,
        );
        let checked = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, true);
        assert!(pin
            .mismatches(&cert_with_metadata(Some(checked)))
            .is_empty());

        let unchecked = EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, false);
        let mismatches = pin.mismatches(&cert_with_metadata(Some(unchecked)));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].dimension, "assurance_checks.vacuity_check");
        assert_eq!(mismatches[0].reason, "minimum_strength_not_met");

        let mut unsupported =
            EvidenceGenerationMetadata::new(ProofEncoding::Int, false, false, true);
        unsupported.schema = "mumei.evidence-generation/v2".to_string();
        let mismatches = pin.mismatches(&cert_with_metadata(Some(unsupported)));
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].reason, "unknown_generation_evidence");
        assert_eq!(
            mismatches[0].observed,
            Value::from("unsupported evidence-generation schema")
        );
    }

    #[test]
    fn null_is_not_an_implicitly_unconstrained_pin_value() {
        for source in [
            r#"{"schema":"mumei.evidence-pin/v1","defaults":null}"#,
            r#"{"schema":"mumei.evidence-pin/v1","defaults":{"semantic_model":null}}"#,
            r#"{"schema":"mumei.evidence-pin/v1","defaults":{"semantic_model":{"integer_encoding":null}}}"#,
            r#"{"schema":"mumei.evidence-pin/v1","defaults":{"additional_checks":{"fixed_width_overflow_check":null}}}"#,
        ] {
            assert!(EvidencePin::parse(source.as_bytes()).is_err(), "{source}");
        }
    }

    #[test]
    fn duplicate_keys_are_rejected_before_pin_evaluation() {
        let duplicate = br#"{
          "schema":"mumei.evidence-pin/v1",
          "schema":"mumei.evidence-pin/v1",
          "defaults":{}
        }"#;
        assert!(EvidencePin::parse(duplicate).is_err());
    }
}
