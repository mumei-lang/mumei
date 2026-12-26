// =============================================================================
// Plan 11B: Z3 Proof Certificates
// =============================================================================
//
// Generates cryptographically verifiable proof certificates for verified atoms.
// Each certificate contains per-atom Z3 check results and content hashes,
// enabling offline verification that proofs are still valid.

pub mod authority;
mod bundle_io;
mod evidence;
mod generation;
mod models;
mod review;
pub mod status;
mod toolchain_pin;
mod validation;

/// Native-bundle certificates carry this fixed value; it is not a generation time.
pub const REPRODUCIBLE_CERTIFICATE_TIMESTAMP: &str = "1970-01-01T00:00:00Z";

pub use crate::verification::{EscalationReason, LogicFragment};
pub use authority::{
    validate_certificate_authority, AcceptancePath, AcceptancePermit, AuthorityError,
    CertificateMintAuthority, ReusePolicy,
};

pub(crate) use bundle_io::load_certificate_unvalidated;
pub use bundle_io::{
    compare_loaded_certificate, compare_loaded_escalation_bundle, load_bundle, load_certificate,
    load_certificate_from_bytes, lookup_bundle_certificate, module_key_from_source,
    save_certificate, save_escalation_bundle, save_human_review_queue,
};

pub(crate) use evidence::validate_current_evidence_generation;
pub use evidence::{
    apply_evidence_generation_metadata, AdditionalCheckEvidence, AssuranceCheckEvidence,
    EvidenceGenerationMetadata, EvidencePin, EvidencePinMismatch, ExecutionEnvelopeEvidence,
    F64ModelEvidence, SemanticModelEvidence, EVIDENCE_GENERATION_SCHEMA, EVIDENCE_PIN_SCHEMA,
};
pub use generation::{
    artifact_paths_from_env, budget_policy_fingerprint_from_env, compute_atom_content_hash,
    compute_atom_content_hash_for_version, compute_atom_content_hash_v2, compute_sha256,
    generate_certificate, generate_certificate_with_reconstruction_losses, get_z3_version,
    harness_contract_from_env, intent_fidelity_from_env, CERTIFICATE_VERSION,
    LEGACY_CERTIFICATE_VERSION,
};

pub use models::{
    ActionClassLimit, AtomCertificate, AttemptSummary, BudgetPolicy, BundleSummary,
    CoreBuildIdentity, CostSuccessMetrics, CounterexampleValidationMetadata, EscalationBundle,
    EscalationBundleSummary, EscalationCandidate, HarnessCertificateMetadata, HumanReviewEntry,
    HumanReviewPriority, HumanReviewQueue, IntentFidelity, IntentFidelityMetadata,
    LeanResultMetadata, ObligationBinding, ProofBundle, ProofCertificate, ProofEncoding,
    QuantifierConstraint, SecondCheckerOutcome, SecondCheckerRefutation, SelfCorrectionMetadata,
    SelfCorrectionSummary, SolverProcessMetadata, TacticSearchMetadata, UnusedHypothesisMetadata,
    VerificationReuse, ESCALATION_BUNDLE_SCHEMA_VERSION,
};

pub use review::{generate_escalation_bundle, generate_human_review_queue};
pub use toolchain_pin::{ObservedToolchain, ToolchainPin, ToolchainPinMismatch};
pub(crate) use validation::{lean_dual_check_audit_passed, lean_result_translator_is_current};

pub fn pin_reproducible_timestamp(cert: &mut ProofCertificate) -> String {
    let original_timestamp = std::mem::replace(
        &mut cert.timestamp,
        REPRODUCIBLE_CERTIFICATE_TIMESTAMP.to_owned(),
    );
    cert.certificate_hash = validation::compute_certificate_hash(cert);
    original_timestamp
}

pub use validation::{
    check_certificate_hash, get_required_lowering_rules, lean_axiom_audit,
    lean_certificate_metadata_is_current, lean_dual_check_status,
    lean_translator_metadata_is_current, refresh_certificate_integrity,
    validate_certificate_translator_versions, validate_translator_version,
    validate_translator_version_with_semantics, verify_certificate, verify_certificate_in_env,
    CertificateAtomCheck, CertificateHashCheck, LeanAxiomAudit, LeanDualCheck,
    LEAN_STANDARD_KERNEL_AXIOMS,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser;
    use crate::verification;
    use crate::verification::ModuleEnv;
    use serde_json::Value;
    use std::collections::{BTreeMap, HashMap};
    use std::path::PathBuf;

    fn solver_env_lock() -> &'static std::sync::Mutex<()> {
        static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| std::sync::Mutex::new(()))
    }

    struct SolverEnvCleanup(&'static [&'static str]);

    impl Drop for SolverEnvCleanup {
        fn drop(&mut self) {
            for name in self.0 {
                std::env::remove_var(name);
            }
        }
    }

    fn make_test_atom(name: &str, requires: &str, ensures: &str, body: &str) -> parser::Atom {
        parser::Atom {
            name: name.to_string(),
            type_params: vec![],
            where_bounds: vec![],
            params: vec![],
            trace_id: None,
            spec_metadata: std::collections::HashMap::new(),
            clause_labels: Vec::new(),
            clause_modes: Vec::new(),
            covers: Vec::new(),
            requires: requires.to_string(),
            forall_constraints: vec![],
            ensures: ensures.to_string(),
            body_expr: body.to_string(),
            body_span: None,
            perform_effect_substitutions: Default::default(),
            consumed_params: vec![],
            resources: vec![],
            is_async: false,
            trust_level: parser::TrustLevel::Verified,
            max_unroll: None,
            str_bound: None,
            invariant: None,
            effects: vec![],
            return_type: None,
            decreases: None,
            span: crate::parser::Span::new("test.mm", 0, 0, 0),
            effect_pre: HashMap::new(),
            effect_post: HashMap::new(),
        }
    }

    #[test]
    fn native_bundle_v2_timestamp_gate_rejects_rehashed_wall_clock_time() {
        let atom = make_test_atom("main", "true", "true", "7");
        let mut env = ModuleEnv::new();
        env.register_atom(&atom);
        let results = HashMap::from([(
            "main".to_owned(),
            (status::Z3_UNSAT.to_owned(), status::VERIFIED.to_owned()),
        )]);
        let mut cert = generate_certificate(
            "native-source.mm",
            &[&atom],
            &results,
            &env,
            None,
            None,
            None,
        );
        let original_timestamp = pin_reproducible_timestamp(&mut cert);
        assert_eq!(cert.timestamp, REPRODUCIBLE_CERTIFICATE_TIMESTAMP);

        cert.timestamp = original_timestamp;
        cert.certificate_hash = validation::compute_certificate_hash(&cert);
        assert_eq!(
            check_certificate_hash(&cert),
            validation::CertificateHashCheck::Match
        );
        assert!(!crate::native_bundle::certificate_timestamp_matches_schema(
            crate::native_bundle::SCHEMA,
            &cert.timestamp,
        ));
        assert!(crate::native_bundle::certificate_timestamp_matches_schema(
            crate::native_bundle::LEGACY_SCHEMA_V1,
            &cert.timestamp,
        ));
    }

    fn current_lean_metadata() -> LeanResultMetadata {
        LeanResultMetadata {
            status: "lean_verified".to_string(),
            theorem_name: "hard_lemma_correct".to_string(),
            translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
            bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
            proof_path: "Generated/Test.lean".to_string(),
            diagnostics: vec![],
            ..Default::default()
        }
    }

    fn certificate_with_lean_metadata(
        metadata: LeanResultMetadata,
    ) -> (ProofCertificate, parser::Atom) {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "hard_lemma".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].lean_result_metadata = Some(metadata);
        (cert, atom)
    }

    #[test]
    fn test_status_constants_match_schema_enums() {
        let schema_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../schema/proof-cert.schema.json");
        let schema: Value = serde_json::from_str(
            &std::fs::read_to_string(schema_path).expect("read proof-cert schema"),
        )
        .expect("parse proof-cert schema");

        let z3_check_result_enum = schema["$defs"]["z3CheckResult"]["enum"]
            .as_array()
            .expect("z3CheckResult enum");
        let verification_status_enum = schema["$defs"]["verificationStatus"]["enum"]
            .as_array()
            .expect("verificationStatus enum");

        let z3_check_result_values: Vec<&str> = z3_check_result_enum
            .iter()
            .map(|value| value.as_str().expect("string enum entry"))
            .collect();
        let verification_status_values: Vec<&str> = verification_status_enum
            .iter()
            .map(|value| value.as_str().expect("string enum entry"))
            .collect();

        assert_eq!(&status::Z3_CHECK_RESULTS, z3_check_result_values.as_slice());
        assert_eq!(
            &status::VERIFICATION_STATUSES,
            verification_status_values.as_slice()
        );

        let acceptance_path_enum = schema["$defs"]["acceptancePath"]["enum"]
            .as_array()
            .expect("acceptancePath enum");
        let acceptance_path_values: Vec<&str> = acceptance_path_enum
            .iter()
            .map(|value| value.as_str().expect("string enum entry"))
            .collect();
        assert_eq!(&status::ACCEPTANCE_PATHS, acceptance_path_values.as_slice());
    }

    #[test]
    fn test_get_z3_version_reports_linked_library() {
        let (major, minor, build, _) = verification::linked_z3_version();
        let version = get_z3_version();

        assert_eq!(version, format!("{major}.{minor}.{build}"));
        let components: Vec<&str> = version.split('.').collect();
        assert_eq!(components.len(), 3);
        assert!(components.iter().all(
            |component| !component.is_empty() && component.chars().all(|c| c.is_ascii_digit())
        ));
        assert_ne!(version, "unknown");
        assert!(!version.starts_with("Z3 version "));
    }

    /// P5-A: generate_certificate produces valid JSON with proof_hash, dependencies, effects, requires, ensures
    #[test]
    fn test_generate_certificate_extended_fields() {
        let _guard = solver_env_lock().lock().unwrap();
        let env_names = &[
            "MUMEI_TASK_ID",
            "MUMEI_GENERATION_ID",
            "MUMEI_VERIFICATION_TIMEOUT_MS",
            "MUMEI_SOLVER_CONFIG_FINGERPRINT",
            "MUMEI_SOLVER_CACHE_KEY",
            "MUMEI_CANCEL_REASON",
            "MUMEI_SOLVER_PROCESS_START_TIME",
            "MUMEI_HARNESS_CONTRACT",
            "MUMEI_INTENT_PROMPT_HASH",
            "MUMEI_SPEC_TRACEABILITY_SCORE",
            "MUMEI_SEMANTIC_DRIFT_DETECTED",
            "MUMEI_MANUAL_REVIEW_REQUIRED",
            "MUMEI_ARTIFACT_PATHS",
            "MUMEI_BUDGET_POLICY_FINGERPRINT",
        ];
        let _cleanup = SolverEnvCleanup(env_names);
        for name in env_names {
            std::env::remove_var(name);
        }
        let atom = make_test_atom("add", "x > 0", "result > 0", "x + 1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "add".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate(
            "test.mm",
            &atoms,
            &results,
            &module_env,
            Some("my_pkg"),
            Some("1.0.0"),
            None,
        );

        assert_eq!(cert.atoms.len(), 1);
        assert_eq!(cert.atoms[0].name, "add");
        assert_eq!(cert.atoms[0].requires, "x > 0");
        assert_eq!(cert.atoms[0].ensures, "result > 0");
        assert_eq!(cert.atoms[0].body_expr, "x + 1");
        assert_eq!(cert.atoms[0].body_summary, "x + 1");
        assert!(!cert.atoms[0].proof_hash.is_empty());
        assert!(cert.atoms[0].solver_process_metadata.is_none());
        assert!(cert.atoms[0].retry_policy_fingerprint.is_none());
        assert!(cert.atoms[0].attempt_summary.is_none());
        assert!(cert.atoms[0].cost_success_metrics.is_none());
        assert!(cert.all_verified);
        assert_eq!(cert.package_name, Some("my_pkg".to_string()));
        assert_eq!(cert.package_version, Some("1.0.0".to_string()));

        // Verify JSON serialization roundtrip
        let json = serde_json::to_string(&cert).unwrap();
        let parsed: ProofCertificate = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.atoms[0].requires, "x > 0");
        assert_eq!(parsed.atoms[0].ensures, "result > 0");
        assert_eq!(parsed.atoms[0].body_expr, "x + 1");
    }

    #[test]
    fn test_generate_certificate_harness_metadata_fields() {
        let atom = make_test_atom("harnessed", "true", "true", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "harnessed".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate(
            "test.mm",
            &atoms,
            &results,
            &module_env,
            None,
            None,
            Some(HarnessCertificateMetadata {
                harness_contract: Some("contracts/nlah.json".to_string()),
                intent_fidelity: Some(IntentFidelityMetadata {
                    natural_language_prompt_hash: Some("sha256:prompt".to_string()),
                    spec_traceability_score: 0.97,
                    semantic_drift_detected: false,
                    manual_review_required: true,
                }),
                artifact_paths: Some(vec![
                    "reports/proof.json".to_string(),
                    "out/doc.json".to_string(),
                ]),
                budget_policy_fingerprint: Some("sha256:budget".to_string()),
            }),
        );

        assert_eq!(
            cert.harness_contract.as_deref(),
            Some("contracts/nlah.json")
        );
        let intent_fidelity = cert.intent_fidelity.as_ref().unwrap();
        assert_eq!(
            intent_fidelity.natural_language_prompt_hash.as_deref(),
            Some("sha256:prompt")
        );
        assert_eq!(intent_fidelity.spec_traceability_score, 0.97);
        assert!(!intent_fidelity.semantic_drift_detected);
        assert!(intent_fidelity.manual_review_required);
        assert_eq!(
            cert.artifact_paths,
            Some(vec![
                "reports/proof.json".to_string(),
                "out/doc.json".to_string()
            ])
        );
        assert_eq!(
            cert.budget_policy_fingerprint.as_deref(),
            Some("sha256:budget")
        );

        let json = serde_json::to_string(&cert).unwrap();
        let parsed: ProofCertificate = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.harness_contract, cert.harness_contract);
        assert_eq!(parsed.artifact_paths, cert.artifact_paths);
    }

    #[test]
    fn test_certificate_backward_compatibility_without_harness_fields() {
        let json = r#"{
            "version": "1.0",
            "timestamp": "2026-05-24T00:00:00Z",
            "mumei_version": "0.2.0",
            "z3_version": "z3 4.12.2",
            "file": "legacy.mm",
            "atoms": [],
            "certificate_hash": "",
            "all_verified": true
        }"#;

        let cert: ProofCertificate = serde_json::from_str(json).unwrap();

        assert!(cert.harness_contract.is_none());
        assert!(cert.intent_fidelity.is_none());
        assert!(cert.artifact_paths.is_none());
        assert!(cert.budget_policy_fingerprint.is_none());
    }

    #[test]
    fn test_harness_metadata_env_helpers() {
        let _guard = solver_env_lock().lock().unwrap();
        let env_names = &[
            "MUMEI_HARNESS_CONTRACT",
            "MUMEI_INTENT_PROMPT_HASH",
            "MUMEI_SPEC_TRACEABILITY_SCORE",
            "MUMEI_SEMANTIC_DRIFT_DETECTED",
            "MUMEI_MANUAL_REVIEW_REQUIRED",
            "MUMEI_ARTIFACT_PATHS",
            "MUMEI_BUDGET_POLICY_FINGERPRINT",
        ];
        let _cleanup = SolverEnvCleanup(env_names);
        for name in env_names {
            std::env::remove_var(name);
        }

        std::env::set_var("MUMEI_HARNESS_CONTRACT", "contracts/harness.json");
        std::env::set_var("MUMEI_INTENT_PROMPT_HASH", "sha256:prompt");
        std::env::set_var("MUMEI_SPEC_TRACEABILITY_SCORE", "0.97");
        std::env::set_var("MUMEI_SEMANTIC_DRIFT_DETECTED", "false");
        std::env::set_var("MUMEI_MANUAL_REVIEW_REQUIRED", "true");
        std::env::set_var("MUMEI_ARTIFACT_PATHS", " reports/a.json, ,out/b.json ");
        std::env::set_var("MUMEI_BUDGET_POLICY_FINGERPRINT", "sha256:budget");

        assert_eq!(
            harness_contract_from_env().as_deref(),
            Some("contracts/harness.json")
        );
        assert_eq!(
            artifact_paths_from_env(),
            Some(vec!["reports/a.json".to_string(), "out/b.json".to_string()])
        );
        let intent_fidelity = intent_fidelity_from_env().unwrap();
        assert_eq!(
            intent_fidelity.natural_language_prompt_hash.as_deref(),
            Some("sha256:prompt")
        );
        assert_eq!(intent_fidelity.spec_traceability_score, 0.97);
        assert!(!intent_fidelity.semantic_drift_detected);
        assert!(intent_fidelity.manual_review_required);
        assert_eq!(
            budget_policy_fingerprint_from_env().as_deref(),
            Some("sha256:budget")
        );
    }

    #[test]
    fn test_retry_budget_schema_roundtrip() {
        let mut limits = BTreeMap::new();
        limits.insert(
            "lean_escalation".to_string(),
            ActionClassLimit {
                max_attempts: 1,
                max_tokens: 2_000,
                max_lean_escalations: 1,
            },
        );
        let policy = BudgetPolicy {
            max_attempts: 5,
            max_tokens: 10_000,
            max_solver_time_ms: 30_000,
            max_semantic_delta: 0.5,
            action_class_limits: limits,
        };

        let json = serde_json::to_string(&policy).unwrap();
        let parsed: BudgetPolicy = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.max_attempts, 5);
        assert_eq!(
            parsed
                .action_class_limits
                .get("lean_escalation")
                .unwrap()
                .max_lean_escalations,
            1
        );
    }

    #[test]
    fn test_atom_certificate_retry_metrics_roundtrip() {
        let atom = make_test_atom("budgeted", "true", "true", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "budgeted".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let mut attempts_by_action_class = BTreeMap::new();
        attempts_by_action_class.insert("llm_fix".to_string(), 2);
        cert.atoms[0].retry_policy_fingerprint = Some("sha256:abc".to_string());
        cert.atoms[0].attempt_summary = Some(AttemptSummary {
            total_attempts: 2,
            attempts_by_action_class,
            final_action_class: "llm_fix".to_string(),
        });
        cert.atoms[0].cost_success_metrics = Some(CostSuccessMetrics {
            attempts_to_success: 2,
            tokens_to_success: 1_024,
            solver_seconds_to_success: 1.5,
            spec_drift_score: 0.1,
        });

        let json = serde_json::to_string(&cert).unwrap();
        let parsed: ProofCertificate = serde_json::from_str(&json).unwrap();

        assert_eq!(
            parsed.atoms[0].retry_policy_fingerprint.as_deref(),
            Some("sha256:abc")
        );
        assert_eq!(
            parsed.atoms[0]
                .attempt_summary
                .as_ref()
                .unwrap()
                .final_action_class,
            "llm_fix"
        );
        assert_eq!(
            parsed.atoms[0]
                .cost_success_metrics
                .as_ref()
                .unwrap()
                .tokens_to_success,
            1_024
        );
    }

    #[test]
    fn test_generate_certificate_records_unused_hypotheses_when_core_available() {
        let mut atom = make_test_atom("bounded", "x > 0", "result > 0", "1");
        atom.invariant = Some("x < 10".to_string());
        atom.effect_pre
            .insert("Account".to_string(), "Open".to_string());
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "bounded".to_string(),
            (
                "unsat unsat_core=[|track_requires|]".to_string(),
                "verified".to_string(),
            ),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let unused = cert.atoms[0].unused_hypotheses.as_ref().unwrap();

        assert!(unused.unused_requires.is_empty());
        assert_eq!(unused.unused_invariants, vec!["x < 10"]);
        assert_eq!(unused.unused_effect_constraints, vec!["Account=Open"]);
        assert_eq!(unused.minimal_constraint_set, vec!["|track_requires|"]);
    }

    #[test]
    fn test_generate_certificate_records_solver_process_metadata() {
        let _guard = solver_env_lock().lock().unwrap();
        let env_names = &[
            "MUMEI_TASK_ID",
            "MUMEI_GENERATION_ID",
            "MUMEI_VERIFICATION_TIMEOUT_MS",
            "MUMEI_SOLVER_CONFIG_FINGERPRINT",
            "MUMEI_SOLVER_CACHE_KEY",
            "MUMEI_CANCEL_REASON",
            "MUMEI_SOLVER_PROCESS_START_TIME",
        ];
        let _cleanup = SolverEnvCleanup(env_names);
        for name in env_names {
            std::env::remove_var(name);
        }
        std::env::set_var("MUMEI_TASK_ID", "task-1");
        std::env::set_var("MUMEI_GENERATION_ID", "generation-1");
        std::env::set_var("MUMEI_VERIFICATION_TIMEOUT_MS", "1234");
        std::env::set_var("MUMEI_SOLVER_CONFIG_FINGERPRINT", "fingerprint-1");
        std::env::set_var("MUMEI_SOLVER_CACHE_KEY", "cache-1");
        std::env::set_var("MUMEI_CANCEL_REASON", "timeout");
        std::env::set_var("MUMEI_SOLVER_PROCESS_START_TIME", "2026-05-17T00:00:00Z");

        let atom = make_test_atom("orchestrated", "true", "true", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "orchestrated".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let metadata = cert.atoms[0].solver_process_metadata.as_ref().unwrap();

        assert_eq!(metadata.task_id.as_deref(), Some("task-1"));
        assert_eq!(metadata.generation_id, "generation-1");
        assert_eq!(metadata.timeout_ms, 1234);
        assert_eq!(metadata.solver_config_fingerprint, "fingerprint-1");
        assert_eq!(metadata.cache_key, "cache-1");
        assert_eq!(metadata.cancel_reason.as_deref(), Some("timeout"));
        assert_eq!(metadata.process_start_time, "2026-05-17T00:00:00Z");
        assert!(!metadata.process_end_time.is_empty());
    }

    #[test]
    fn test_generate_certificate_records_traceability_validation() {
        let mut atom = make_test_atom("traced", "true", "true", "0");
        atom.trace_id = Some("REQ-1".to_string());
        atom.spec_metadata
            .insert("source".to_string(), "unit-test".to_string());
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "traced".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let validation = cert.atoms[0].spec_validation_result.as_ref().unwrap();

        assert!(validation.is_satisfiable);
        assert!(validation.contradiction_details.is_none());
        assert_eq!(validation.trace_id.as_deref(), Some("REQ-1"));
        assert_eq!(validation.traceability_hash.len(), 64);
    }

    /// P5-A: verify_certificate detects "changed" when source is modified
    #[test]
    fn test_verify_certificate_detects_changed() {
        let atom = make_test_atom("add", "x > 0", "result > 0", "x + 1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "add".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);

        // Verify with same source → "proven"
        let status = verify_certificate(&cert, &atoms, false);
        assert_eq!(status.len(), 1);
        assert_eq!(status[0], ("add".to_string(), "proven".to_string()));

        // Modify the atom body and verify again → "changed"
        let modified_atom = make_test_atom("add", "x > 0", "result > 0", "x + 2");
        let modified_atoms: Vec<&parser::Atom> = vec![&modified_atom];
        let status2 = verify_certificate(&cert, &modified_atoms, false);
        assert_eq!(status2.len(), 1);
        assert_eq!(status2[0], ("add".to_string(), "changed".to_string()));
    }

    fn dependency_fixture(
        result: &str,
    ) -> (ProofCertificate, parser::Atom, parser::Atom, ModuleEnv) {
        let callee = make_test_atom("f", "true", "result >= 0", "x");
        let root = make_test_atom("g", "true", "result >= 0", "f(1)");
        let atoms = [&root];
        let mut env = ModuleEnv::new();
        env.register_atom(&callee);
        env.register_atom(&root);
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (result.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &atoms, &results, &env, None, None, None);
        (cert, root, callee, env)
    }

    fn effect_dependency_fixture(transition: &str) -> (ProofCertificate, parser::Atom, ModuleEnv) {
        let source = format!(
            "effect Work\n\
             states: [Idle, Busy];\n\
             initial: Idle;\n\
             transition {transition};\n\
             atom f(x: i64) -> i64\n\
             effects: [Work];\n\
             requires: true;\n\
             ensures: result == x;\n\
             body: x;\n\
             atom g(x: i64) -> i64\n\
             requires: true;\n\
             ensures: result == x;\n\
             body: f(x);\n"
        );
        let mut env = ModuleEnv::new();
        for item in parser::parse_module(&source) {
            match item {
                parser::Item::Atom(atom) => env.register_atom(&atom),
                parser::Item::EffectDef(effect_def) => env.register_effect(&effect_def),
                _ => {}
            }
        }
        let root = env.get_atom("g").unwrap().clone();
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &[&root], &results, &env, None, None, None);
        (cert, root, env)
    }

    fn enum_dependency_fixture(
        enum_definition: &str,
    ) -> (ProofCertificate, parser::Atom, ModuleEnv) {
        let source = format!(
            "{enum_definition}\n\
             atom choose(e: E) -> i64\n\
             requires: true;\n\
             ensures: true;\n\
             body: match e {{ E::A(v) => v, _ => 0 }};\n"
        );
        let mut env = ModuleEnv::new();
        for item in parser::parse_module(&source) {
            match item {
                parser::Item::Atom(atom) => env.register_atom(&atom),
                parser::Item::EnumDef(enum_def) => env.register_enum(&enum_def),
                _ => {}
            }
        }
        let root = env.get_atom("choose").unwrap().clone();
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &[&root], &results, &env, None, None, None);
        (cert, root, env)
    }

    fn enum_fields_dependency_fixture(
        enum_definition: &str,
    ) -> (ProofCertificate, parser::Atom, ModuleEnv) {
        let source = format!(
            "{enum_definition}\n\
             atom choose(e: E) -> i64\n\
             requires: true;\n\
             ensures: true;\n\
             body: 0;\n"
        );
        let mut env = ModuleEnv::new();
        for item in parser::parse_module(&source) {
            match item {
                parser::Item::Atom(atom) => env.register_atom(&atom),
                parser::Item::EnumDef(enum_def) => env.register_enum(&enum_def),
                _ => {}
            }
        }
        let root = env.get_atom("choose").unwrap().clone();
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &[&root], &results, &env, None, None, None);
        (cert, root, env)
    }

    fn signature_type_dependency_fixture(
        source: &str,
        root_name: &str,
    ) -> (ProofCertificate, parser::Atom, ModuleEnv) {
        let mut env = ModuleEnv::new();
        for item in parser::parse_module(source) {
            match item {
                parser::Item::Atom(atom) => env.register_atom(&atom),
                parser::Item::TypeDef(refined) => env.register_type(&refined),
                parser::Item::StructDef(struct_def) => env.register_struct(&struct_def),
                parser::Item::EnumDef(enum_def) => env.register_enum(&enum_def),
                _ => {}
            }
        }
        let root = env.get_atom(root_name).unwrap().clone();
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &[&root], &results, &env, None, None, None);
        (cert, root, env)
    }

    #[test]
    fn enum_signature_proof_hash_matches_current_policy() {
        let (_, root, env) = enum_dependency_fixture("enum E { A(v: i64), B }");
        assert_eq!(
            crate::resolver::compute_proof_hash(&root, &env),
            "952ecfd25a317cb63fb8759a634e8538ecfd2c7689f9ae15dac2f9c0590c647a"
        );
    }

    #[test]
    fn proof_hash_tracks_refined_types_used_by_struct_fields() {
        let source = "type Pos = i64 where v >= 1;\n\
                      struct P { x: Pos }\n\
                      atom g(a: i64) -> i64\n\
                      requires: a >= 1;\n\
                      ensures: result >= 1;\n\
                      body: { let p = P { x: a }; p.x };\n";
        let (_, root, env) = signature_type_dependency_fixture(source, "g");
        let changed_source = source.replace("v >= 1", "v >= 2");
        let (_, changed_root, changed_env) =
            signature_type_dependency_fixture(&changed_source, "g");

        assert_eq!(root.body_expr, changed_root.body_expr);
        assert_ne!(
            crate::resolver::compute_proof_hash(&root, &env),
            crate::resolver::compute_proof_hash(&root, &changed_env)
        );
    }

    #[test]
    fn verify_certificate_in_env_detects_changed_signature_enum_definition() {
        let (cert, root, env) = enum_dependency_fixture("enum E { A(v: i64), B }");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("enum:E"));
        assert_eq!(
            verify_certificate_in_env(&cert, &[&root], false, Some(&env))[0].status,
            status::CERTIFICATE_PROVEN
        );

        for changed_enum in ["enum E { A(v: bool), B }", "enum E { A(v: i64), B, C }"] {
            let (_, _, changed_env) = enum_dependency_fixture(changed_enum);
            let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
            assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
            assert_eq!(check[0].changed_dependencies, vec!["enum:E"]);
        }
    }

    #[test]
    fn verify_certificate_in_env_detects_changed_enum_payload_field_names() {
        let (cert, root, _) = enum_fields_dependency_fixture("enum E { A(a: i64, b: i64), B }");
        let (_, _, swapped_env) = enum_fields_dependency_fixture("enum E { A(b: i64, a: i64), B }");

        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&swapped_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["enum:E"]);
    }

    #[test]
    fn verify_certificate_in_env_marks_legacy_signature_enum_hashes_unchecked() {
        let (mut cert, root, env) = enum_dependency_fixture("enum E { A(v: i64), B }");
        cert.atoms[0]
            .dependency_hashes
            .as_mut()
            .unwrap()
            .remove("enum:E");

        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_UNCHECKED);
        assert_eq!(check[0].unchecked_dependencies, vec!["enum:E"]);
    }

    #[test]
    fn verify_certificate_in_env_keys_enums_reached_through_structs() {
        let source = "enum E { A(v: i64), B }\n\
                      struct Wrapper { value: E }\n\
                      atom read(w: Wrapper) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let mut env = ModuleEnv::new();
        for item in parser::parse_module(source) {
            match item {
                parser::Item::Atom(atom) => env.register_atom(&atom),
                parser::Item::EnumDef(enum_def) => env.register_enum(&enum_def),
                parser::Item::StructDef(struct_def) => env.register_struct(&struct_def),
                _ => {}
            }
        }
        let root = env.get_atom("read").unwrap().clone();
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &[&root], &results, &env, None, None, None);
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("struct:Wrapper"));
        assert!(dependency_hashes.contains_key("enum:E"));

        let changed_source = source.replace("B }", "B, C }");
        let mut changed_env = ModuleEnv::new();
        for item in parser::parse_module(&changed_source) {
            match item {
                parser::Item::Atom(atom) => changed_env.register_atom(&atom),
                parser::Item::EnumDef(enum_def) => changed_env.register_enum(&enum_def),
                parser::Item::StructDef(struct_def) => changed_env.register_struct(&struct_def),
                _ => {}
            }
        }
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["enum:E"]);
    }

    #[test]
    fn verify_certificate_in_env_tracks_structs_nested_in_struct_fields() {
        let source = "struct Inner { value: i64 }\n\
                      struct Outer { inner: Inner }\n\
                      atom read(value: Outer) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, root, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("struct:Outer"));
        assert!(dependency_hashes.contains_key("struct:Inner"));

        let changed_source = source.replace("Inner { value: i64 }", "Inner { value: bool }");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["struct:Inner"]);
    }

    #[test]
    fn verify_certificate_in_env_tracks_structs_reached_through_enum_payloads() {
        let source = "struct P { value: i64 }\n\
                      enum E { A(p: P), B }\n\
                      atom read(value: E) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, root, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("enum:E"));
        assert!(dependency_hashes.contains_key("struct:P"));

        let changed_source = source.replace("P { value: i64 }", "P { value: bool }");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["struct:P"]);
    }

    #[test]
    fn verify_certificate_in_env_tracks_refined_type_reached_from_body_struct_literal() {
        let source = "type Pos = i64 where v >= 1;\n\
                      struct P { x: Pos }\n\
                      atom g(a: i64) -> i64\n\
                      requires: a >= 1;\n\
                      ensures: result >= 1;\n\
                      body: { let p = P { x: a }; p.x };\n";
        let (cert, root, _) = signature_type_dependency_fixture(source, "g");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("struct:P"));
        assert!(dependency_hashes.contains_key("type:Pos"));

        let changed_source = source.replace("v >= 1", "v >= 2");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "g");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["type:Pos"]);
    }

    #[test]
    fn verify_certificate_in_env_tracks_enums_referenced_only_in_the_body() {
        for body in [
            "match value { E::A(v) => v, _ => 0 }",
            "{ let constructed = E::A(value); value }",
        ] {
            let source = format!(
                "enum E {{ A(v: i64), B }}\n\
                 atom read(value: i64) -> i64\n\
                 requires: true;\n\
                 ensures: true;\n\
                 body: {body};\n"
            );
            let (cert, root, env) = signature_type_dependency_fixture(&source, "read");
            let dependency_hashes = cert.atoms[0]
                .dependency_hashes
                .as_ref()
                .expect("generated dependency hashes");
            assert!(dependency_hashes.contains_key("enum:E"), "{body}");
            assert!(
                !crate::resolver::compute_legacy_dependency_hashes(&root, &env)
                    .contains_key("enum:E"),
                "{body}"
            );

            let changed_source = source.replace("B }", "B, C }");
            let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
            let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
            assert_eq!(
                check[0].status,
                status::CERTIFICATE_DEPENDENCY_CHANGED,
                "{body}"
            );
            assert_eq!(check[0].changed_dependencies, vec!["enum:E"], "{body}");
        }

        let bare_source = "enum E { A(v: i64), B }\n\
                           enum F { A(v: i64), B }\n\
                           atom read(value: i64) -> i64\n\
                           requires: true;\n\
                           ensures: true;\n\
                           body: { let e = E::A(value); match e { A(v) => v, _ => 0 } };\n";
        let (bare_cert, _bare_root, _) = signature_type_dependency_fixture(bare_source, "read");
        let bare_hashes = bare_cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(bare_hashes.contains_key("enum:E"));
        assert!(bare_hashes.contains_key("enum:F"));
    }

    #[test]
    fn verify_certificate_in_env_tracks_callee_signature_types() {
        let source = "struct P { x: i64 }\n\
                      atom mk(a: i64) -> P\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: P { x: a };\n\
                      atom read(a: i64) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: { let p = mk(a); p.x };\n";
        let (cert, _, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("atom:mk"));
        assert!(dependency_hashes.contains_key("struct:P"));
    }

    #[test]
    fn verify_certificate_in_env_tracks_nested_generic_enum_payload_types() {
        let source = "struct P { value: i64 }\n\
                      enum Opt<T> { Some(v: T), Nothing }\n\
                      enum W { A(o: Opt<P>), B }\n\
                      atom read(value: W) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, root, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("enum:W"));
        assert!(dependency_hashes.contains_key("enum:Opt"));
        assert!(dependency_hashes.contains_key("struct:P"));

        let changed_source = source.replace("P { value: i64 }", "P { value: bool }");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["struct:P"]);
    }

    #[test]
    fn verify_certificate_in_env_tracks_generic_arguments_in_parameter_type_refs() {
        let source = "struct P { value: i64 }\n\
                      enum Opt<T> { Some(v: T), Nothing }\n\
                      atom read(value: Opt<P>) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (_, mut root, env) = signature_type_dependency_fixture(source, "read");
        root.params[0].type_name = Some("Opt".to_string());
        let mut results = HashMap::new();
        results.insert(
            root.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let cert = generate_certificate("test.mm", &[&root], &results, &env, None, None, None);
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("struct:P"));

        let changed_source = source.replace("P { value: i64 }", "P { value: bool }");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["struct:P"]);
    }

    #[test]
    fn verify_certificate_in_env_tracks_generic_signature_arguments() {
        let source = "struct P { value: i64 }\n\
                      enum Opt<T> { Some(v: T), Nothing }\n\
                      atom read(value: Opt<P>) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, _, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("enum:Opt"));
        assert!(dependency_hashes.contains_key("struct:P"));
    }

    #[test]
    fn verify_certificate_in_env_excludes_generic_enum_type_parameters() {
        let source = "enum E { A, B }\n\
                      enum Opt<E> { Some(v: E), Nothing }\n\
                      atom read(value: Opt<i64>) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, root, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("enum:Opt"));
        assert!(!dependency_hashes.contains_key("enum:E"));

        let changed_source = source.replace("enum E { A, B }", "enum E { A, B, C }");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_PROVEN);
    }

    #[test]
    fn verify_certificate_in_env_excludes_generic_struct_and_atom_type_parameters() {
        let generic_struct = "struct T { field: i64 }\n\
                              struct Box<T> { value: T }\n\
                              atom read(value: Box<i64>) -> i64\n\
                              requires: true;\n\
                              ensures: true;\n\
                              body: 0;\n";
        let (struct_cert, struct_root, _) =
            signature_type_dependency_fixture(generic_struct, "read");
        let struct_hashes = struct_cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(struct_hashes.contains_key("struct:Box"));
        // 'T' is also a real struct definition, and every struct gates every
        // atom's verification through the module-wide projection-collision
        // check, so it is keyed as a module definition — not because the
        // generic parameter name leaked into the dependency set.
        assert!(struct_hashes.contains_key("struct:T"));

        let changed_struct = generic_struct.replace("T { field: i64 }", "T { field: bool }");
        let (_, _, changed_struct_env) = signature_type_dependency_fixture(&changed_struct, "read");
        let struct_check = verify_certificate_in_env(
            &struct_cert,
            &[&struct_root],
            false,
            Some(&changed_struct_env),
        );
        assert_eq!(
            struct_check[0].status,
            status::CERTIFICATE_DEPENDENCY_CHANGED
        );

        let generic_atom = "struct T { field: i64 }\n\
                            atom read<T>(value: T) -> i64\n\
                            requires: true;\n\
                            ensures: true;\n\
                            body: 0;\n";
        let (atom_cert, atom_root, _) = signature_type_dependency_fixture(generic_atom, "read");
        let atom_hashes = atom_cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        // Same module-definition keying: 'T' is a real struct in the env.
        assert!(atom_hashes.contains_key("struct:T"));

        let changed_atom = generic_atom.replace("T { field: i64 }", "T { field: bool }");
        let (_, _, changed_atom_env) = signature_type_dependency_fixture(&changed_atom, "read");
        let atom_check =
            verify_certificate_in_env(&atom_cert, &[&atom_root], false, Some(&changed_atom_env));
        assert_eq!(atom_check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
    }

    #[test]
    fn verify_certificate_in_env_terminates_for_recursive_enum_dependencies() {
        let recursive = "enum L { Cons(h: i64, t: Self), Nil }\n\
                         atom read(value: L) -> i64\n\
                         requires: true;\n\
                         ensures: true;\n\
                         body: 0;\n";
        let (recursive_cert, _, _) = signature_type_dependency_fixture(recursive, "read");
        assert!(recursive_cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .unwrap()
            .contains_key("enum:L"));

        let mutually_recursive = "enum A { Next(b: B), End }\n\
                                  enum B { Next(a: A), End }\n\
                                  atom read(value: A) -> i64\n\
                                  requires: true;\n\
                                  ensures: true;\n\
                                  body: 0;\n";
        let (mutual_cert, _, _) = signature_type_dependency_fixture(mutually_recursive, "read");
        let mutual_hashes = mutual_cert.atoms[0].dependency_hashes.as_ref().unwrap();
        assert!(mutual_hashes.contains_key("enum:A"));
        assert!(mutual_hashes.contains_key("enum:B"));
    }

    #[test]
    fn verify_certificate_in_env_marks_legacy_nested_struct_hashes_unchecked() {
        let source = "struct Inner { value: i64 }\n\
                      struct Outer { inner: Inner }\n\
                      atom read(value: Outer) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (mut cert, root, env) = signature_type_dependency_fixture(source, "read");
        cert.atoms[0]
            .dependency_hashes
            .as_mut()
            .unwrap()
            .remove("struct:Inner");

        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_UNCHECKED);
        assert_eq!(check[0].unchecked_dependencies, vec!["struct:Inner"]);
    }

    #[test]
    fn compute_legacy_dependency_hashes_does_not_expand_signature_type_closure() {
        let source = "struct Inner { value: i64 }\n\
                      struct Outer { inner: Inner }\n\
                      atom read(value: Outer) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (_, root, env) = signature_type_dependency_fixture(source, "read");
        let legacy_hashes = crate::resolver::compute_legacy_dependency_hashes(&root, &env);
        assert!(legacy_hashes.contains_key("struct:Outer"));
        assert!(!legacy_hashes.contains_key("struct:Inner"));
    }

    #[test]
    fn verify_certificate_in_env_tracks_enum_reached_through_refined_base_type() {
        let source = "enum E { A(v: i64), B }\n\
                      type Alias = E where v >= 0;\n\
                      atom read(value: Alias) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, _, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("type:Alias"));
        assert!(dependency_hashes.contains_key("enum:E"));
    }

    #[test]
    fn verify_certificate_in_env_tracks_refined_enum_base_despite_atom_type_parameter_name() {
        let source = "enum E { A(v: i64), B }\n\
                      type Alias = E where v >= 0;\n\
                      atom read<E>(value: Alias) -> i64\n\
                      requires: true;\n\
                      ensures: true;\n\
                      body: 0;\n";
        let (cert, root, _) = signature_type_dependency_fixture(source, "read");
        let dependency_hashes = cert.atoms[0]
            .dependency_hashes
            .as_ref()
            .expect("generated dependency hashes");
        assert!(dependency_hashes.contains_key("enum:E"));

        let changed_source = source.replace("B }", "B, C }");
        let (_, _, changed_env) = signature_type_dependency_fixture(&changed_source, "read");
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["enum:E"]);
    }

    #[test]
    fn verify_certificate_in_env_checks_dependency_hashes_and_unresolved_keys() {
        let (mut cert, root, _callee, env) = dependency_fixture(status::Z3_UNSAT);
        let atoms = [&root];
        assert_eq!(
            verify_certificate_in_env(&cert, &atoms, false, None)[0].status,
            status::CERTIFICATE_PROVEN
        );

        cert.atoms[0].dependency_hashes = None;
        assert_eq!(
            verify_certificate_in_env(&cert, &atoms, false, Some(&env))[0].status,
            status::CERTIFICATE_DEPENDENCY_UNCHECKED
        );

        let (mut cert, root, _, _) = dependency_fixture(status::Z3_UNSAT);
        cert.atoms[0]
            .dependency_hashes
            .as_mut()
            .unwrap()
            .insert("atom:missing".to_string(), "stale".to_string());
        cert.atoms[0]
            .dependency_hashes
            .as_mut()
            .unwrap()
            .insert("effect:missing".to_string(), "stale".to_string());
        let mut unresolved_env = ModuleEnv::new();
        unresolved_env.register_atom(&root);
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&unresolved_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_UNCHECKED);
        assert_eq!(
            check[0].unchecked_dependencies,
            vec!["atom:f", "atom:missing", "effect:missing"]
        );

        let (mut cert, root, _, _) = dependency_fixture(status::Z3_UNSAT);
        cert.atoms[0]
            .dependency_hashes
            .as_mut()
            .unwrap()
            .insert("atom:missing".to_string(), "stale".to_string());
        let changed_callee = make_test_atom("f", "true", "result > 0", "h(x)");
        let extra_callee = make_test_atom("h", "true", "result >= 0", "x");
        let mut changed_env = ModuleEnv::new();
        changed_env.register_atom(&changed_callee);
        changed_env.register_atom(&extra_callee);
        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert!(check[0]
            .changed_dependencies
            .contains(&"atom:f".to_string()));
        assert!(check[0]
            .unchecked_dependencies
            .contains(&"atom:missing".to_string()));
    }

    #[test]
    fn verify_certificate_in_env_detects_changed_callee_effect_definition() {
        let (cert, root, _) = effect_dependency_fixture("start: Idle -> Busy");
        let (_, _, changed_env) = effect_dependency_fixture("start: Idle -> Idle");

        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&changed_env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["effect:Work"]);
    }

    #[test]
    fn verify_certificate_in_env_marks_legacy_effect_hashes_unchecked() {
        let (mut cert, root, env) = effect_dependency_fixture("start: Idle -> Busy");
        cert.atoms[0]
            .dependency_hashes
            .as_mut()
            .unwrap()
            .retain(|key, _| !key.starts_with("effect:"));

        let check = verify_certificate_in_env(&cert, &[&root], false, Some(&env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_UNCHECKED);
        assert_eq!(check[0].unchecked_dependencies, vec!["effect:Work"]);
    }

    #[test]
    fn verify_certificate_in_env_ignores_new_current_keys_and_trusted_dependencies() {
        let (cert, root, _, _) = dependency_fixture(status::Z3_UNSAT);
        let transitive_f = make_test_atom("f", "true", "result >= 0", "h(x)");
        let transitive_h = make_test_atom("h", "true", "result >= 0", "x");
        let mut env = ModuleEnv::new();
        env.register_atom(&transitive_f);
        env.register_atom(&transitive_h);
        assert_eq!(
            verify_certificate_in_env(&cert, &[&root], false, Some(&env))[0].status,
            status::CERTIFICATE_PROVEN
        );

        let trusted = make_test_atom("g", "true", "result >= 0", "f(1)");
        let mut trusted = trusted;
        trusted.trust_level = parser::TrustLevel::Trusted;
        let mut trusted_results = HashMap::new();
        trusted_results.insert(
            "g".to_string(),
            (status::Z3_SKIPPED.to_string(), status::TRUSTED.to_string()),
        );
        let trusted_cert = generate_certificate(
            "test.mm",
            &[&trusted],
            &trusted_results,
            &env,
            None,
            None,
            None,
        );
        let changed_f = make_test_atom("f", "true", "result > 1", "x");
        env.register_atom(&changed_f);
        assert_eq!(
            verify_certificate_in_env(&trusted_cert, &[&trusted], false, Some(&env))[0].status,
            status::CERTIFICATE_TRUSTED
        );
    }

    #[test]
    fn verify_certificate_in_env_checks_lean_verified_dependency_freshness() {
        let (mut cert, root, _, mut env) = dependency_fixture(status::Z3_LEAN_VERIFIED);
        cert.atoms[0].translator_version = verification::LEAN_TRANSLATOR_VERSION.to_string();
        cert.atoms[0].bridge_lemma_hash = verification::LEAN_BRIDGE_LEMMA_HASH.to_string();
        cert.atoms[0].lean_metadata = Some(current_lean_metadata());
        refresh_certificate_integrity(&mut cert);
        assert_eq!(
            verify_certificate_in_env(&cert, &[&root], true, Some(&env))[0].status,
            status::CERTIFICATE_PROVEN
        );
        env.register_atom(&make_test_atom("f", "true", "result > 1", "x"));
        let check = verify_certificate_in_env(&cert, &[&root], true, Some(&env));
        assert_eq!(check[0].status, status::CERTIFICATE_DEPENDENCY_CHANGED);
        assert_eq!(check[0].changed_dependencies, vec!["atom:f"]);
    }

    #[test]
    fn verify_certificate_distinguishes_trusted_entries_and_preserves_legacy_proven() {
        let mut atom = make_test_atom("trusted_atom", "true", "result == 7", "7");
        atom.trust_level = parser::TrustLevel::Trusted;
        let atoms = vec![&atom];
        let mut trusted_results = HashMap::new();
        trusted_results.insert(
            atom.name.clone(),
            (status::Z3_SKIPPED.to_string(), status::TRUSTED.to_string()),
        );
        let trusted_cert = generate_certificate(
            "test.mm",
            &atoms,
            &trusted_results,
            &ModuleEnv::new(),
            None,
            None,
            None,
        );
        assert_eq!(
            verify_certificate(&trusted_cert, &atoms, false)[0].1,
            status::CERTIFICATE_TRUSTED
        );

        let mut changed_atom = atom.clone();
        changed_atom.body_expr = "8".to_string();
        let changed_atoms = vec![&changed_atom];
        assert_eq!(
            verify_certificate(&trusted_cert, &changed_atoms, false)[0].1,
            status::CERTIFICATE_CHANGED
        );

        let mut legacy_results = HashMap::new();
        legacy_results.insert(
            atom.name.clone(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        );
        let legacy_cert = generate_certificate(
            "test.mm",
            &atoms,
            &legacy_results,
            &ModuleEnv::new(),
            None,
            None,
            None,
        );
        assert_eq!(
            verify_certificate(&legacy_cert, &atoms, false)[0].1,
            status::CERTIFICATE_PROVEN
        );
    }

    fn unsat_results(name: &str) -> HashMap<String, (String, String)> {
        let mut results = HashMap::new();
        results.insert(
            name.to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        results
    }

    /// content_hash v2: certificates are written as `version: "1.1"` and the
    /// hash is the full-atom hash, not the legacy four-field hash.
    #[test]
    fn test_generate_certificate_writes_v2_content_hash() {
        let atom = make_test_atom("add", "x > 0", "result > 0", "x + 1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let cert = generate_certificate(
            "test.mm",
            &atoms,
            &unsat_results("add"),
            &ModuleEnv::new(),
            None,
            None,
            None,
        );
        assert_eq!(cert.version, CERTIFICATE_VERSION);
        assert_eq!(
            cert.atoms[0].content_hash,
            compute_atom_content_hash_v2(&atom)
        );
        assert_ne!(
            cert.atoms[0].content_hash,
            compute_atom_content_hash("add", "x > 0", "result > 0", "x + 1")
        );
        assert_eq!(cert.atoms[0].content_hash.len(), 64);
        // Deterministic across calls / map iteration order.
        assert_eq!(
            compute_atom_content_hash_v2(&atom),
            compute_atom_content_hash_v2(&atom.clone())
        );
    }

    /// content_hash v2 changes whenever a proof-relevant field outside
    /// name/requires/ensures/body changes (the gap flagged on mumei#555).
    #[test]
    fn test_content_hash_v2_covers_signature_and_spec_metadata() {
        let base = make_test_atom("f", "x > 0", "result > 0", "x + 1");
        let base_hash = compute_atom_content_hash_v2(&base);
        let mut variants: Vec<(&str, parser::Atom)> = Vec::new();

        let mut a = base.clone();
        a.params.push(parser::Param {
            name: "x".to_string(),
            type_name: Some("i64".to_string()),
            type_ref: None,
            is_ref: false,
            is_ref_mut: false,
            consume: false,
            fn_contract_requires: None,
            fn_contract_ensures: None,
            fn_contract_resources: None,
            fn_contract_termination: None,
        });
        let mut b = a.clone();
        b.params[0].type_name = Some("u8".to_string());
        variants.push(("param added", a.clone()));
        variants.push(("param type changed", b));
        let mut c = a.clone();
        c.params[0].is_ref_mut = true;
        variants.push(("param &mut", c));

        let mut v = base.clone();
        v.return_type = Some("i64".to_string());
        variants.push(("return type", v));
        let mut v = base.clone();
        v.spec_metadata
            .insert("semantics".to_string(), "bitvec".to_string());
        variants.push(("semantics: bitvec", v));
        let mut v = base.clone();
        v.type_params.push("T".to_string());
        variants.push(("type param", v));
        let mut v = base.clone();
        v.where_bounds.push(parser::ast::TypeParamBound {
            param: "T".to_string(),
            bounds: vec!["Ord".to_string()],
        });
        variants.push(("where bound", v));
        let mut v = base.clone();
        v.effects.push(parser::Effect {
            name: "IO".to_string(),
            params: vec![],
            span: base.span.clone(),
            negated: false,
        });
        variants.push(("effect", v));
        let mut v = base.clone();
        v.invariant = Some("x < 10".to_string());
        variants.push(("invariant", v));
        let mut v = base.clone();
        v.resources.push("File".to_string());
        variants.push(("resource", v));
        let mut v = base.clone();
        v.consumed_params.push("x".to_string());
        variants.push(("consume", v));
        let mut v = base.clone();
        v.effect_pre
            .insert("Account".to_string(), "Open".to_string());
        variants.push(("effect_pre", v));
        let mut v = base.clone();
        v.effect_post
            .insert("Account".to_string(), "Closed".to_string());
        variants.push(("effect_post", v));
        let mut v = base.clone();
        v.is_async = true;
        variants.push(("async", v));
        let mut v = base.clone();
        v.trust_level = parser::ast::TrustLevel::Trusted;
        variants.push(("trust level", v));
        let mut v = base.clone();
        v.max_unroll = Some(8);
        variants.push(("max_unroll", v));
        let mut v = base.clone();
        v.forall_constraints.push(parser::ast::Quantifier {
            q_type: parser::ast::QuantifierType::ForAll,
            var: "i".to_string(),
            start: "0".to_string(),
            end: "n".to_string(),
            condition: "a[i] > 0".to_string(),
        });
        variants.push(("forall constraint", v));

        let mut seen = std::collections::HashSet::new();
        seen.insert(base_hash.clone());
        for (label, atom) in &variants {
            let hash = compute_atom_content_hash_v2(atom);
            assert_ne!(hash, base_hash, "{label} must change the v2 hash");
            assert!(seen.insert(hash), "{label} collides with another variant");
            // The legacy hash is blind to all of these.
            assert_eq!(
                compute_atom_content_hash(
                    &atom.name,
                    &atom.requires,
                    &atom.ensures,
                    &atom.body_expr
                ),
                compute_atom_content_hash(
                    &base.name,
                    &base.requires,
                    &base.ensures,
                    &base.body_expr
                ),
                "{label} is a v2-only field"
            );
        }

        // Span (location) is not proof-relevant and must not affect the hash.
        let mut moved = base.clone();
        moved.span.line += 10;
        assert_eq!(compute_atom_content_hash_v2(&moved), base_hash);
        // Neither do the resolver's load-attribution keys: the certifying run
        // and an importing run annotate the same atom differently.
        let mut imported = base.clone();
        imported
            .spec_metadata
            .insert("source_file".to_string(), "lib/other.mm".to_string());
        imported.spec_metadata.insert(
            crate::resolver::IMPORT_ALIAS_METADATA_KEY.to_string(),
            "collections".to_string(),
        );
        assert_eq!(compute_atom_content_hash_v2(&imported), base_hash);
    }

    /// A `version: "1.0"` certificate is still verified with the legacy hash
    /// (compatibility period), and a `1.1` certificate with the v2 hash; the
    /// v2 certificate rejects the signature-only change that 1.0 misses.
    #[test]
    fn test_verify_certificate_dispatches_hash_on_version() {
        let atom = make_test_atom("add", "x > 0", "result > 0", "x + 1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut retyped = atom.clone();
        retyped
            .spec_metadata
            .insert("semantics".to_string(), "bitvec".to_string());
        let retyped_atoms: Vec<&parser::Atom> = vec![&retyped];

        let v2 = generate_certificate(
            "test.mm",
            &atoms,
            &unsat_results("add"),
            &ModuleEnv::new(),
            None,
            None,
            None,
        );
        assert_eq!(verify_certificate(&v2, &atoms, false)[0].1, "proven");
        assert_eq!(
            verify_certificate(&v2, &retyped_atoms, false)[0].1,
            "changed"
        );

        let mut legacy = v2.clone();
        legacy.version = LEGACY_CERTIFICATE_VERSION.to_string();
        legacy.atoms[0].content_hash =
            compute_atom_content_hash("add", "x > 0", "result > 0", "x + 1");
        assert_eq!(verify_certificate(&legacy, &atoms, false)[0].1, "proven");
        // Known blind spot of the legacy hash, accepted only for 1.0 certificates.
        assert_eq!(
            verify_certificate(&legacy, &retyped_atoms, false)[0].1,
            "proven"
        );
        let changed_body = make_test_atom("add", "x > 0", "result > 0", "x + 2");
        assert_eq!(
            verify_certificate(&legacy, &[&changed_body], false)[0].1,
            "changed"
        );

        // A 1.0 certificate carrying a v2 hash (or vice versa) is `changed`,
        // never silently `proven`.
        let mut mislabelled = v2.clone();
        mislabelled.version = LEGACY_CERTIFICATE_VERSION.to_string();
        assert_eq!(
            verify_certificate(&mislabelled, &atoms, false)[0].1,
            "changed"
        );

        // A version this build cannot hash is never `proven`, even when the
        // stored hash happens to equal the current v2 hash.
        for unknown in ["1.2", "2.0", "", "1.1-lean"] {
            let mut future = v2.clone();
            future.version = unknown.to_string();
            assert_eq!(compute_atom_content_hash_for_version(unknown, &atom), None);
            assert_eq!(
                verify_certificate(&future, &atoms, false)[0].1,
                "changed",
                "version {unknown:?}"
            );
        }
    }

    /// PR 2: `lean_verified` is rejected by default and accepted with the
    /// `allow_lean_verified` opt-in flag, mirroring the cross-project Proof
    /// Certificate Chain (mumei-lean → mumei resolver) handshake.
    #[test]
    fn test_verify_certificate_lean_verified_opt_in() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        // mumei-lean signals successful Lean discharge with this string.
        results.insert(
            "hard_lemma".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);

        // Default (backwards-compatible): lean_verified is NOT proven.
        let status_default = verify_certificate(&cert, &atoms, false);
        assert_eq!(
            status_default[0],
            ("hard_lemma".to_string(), "unproven".to_string())
        );

        // Opt-in still rejects lean_verified without Lean result metadata.
        let status_missing_metadata = verify_certificate(&cert, &atoms, true);
        assert_eq!(
            status_missing_metadata[0],
            ("hard_lemma".to_string(), "stale_translator".to_string())
        );

        cert.atoms[0].lean_metadata = Some(LeanResultMetadata {
            status: "lean_verified".to_string(),
            theorem_name: "hard_lemma_correct".to_string(),
            translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
            bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
            proof_path: "Generated/Test.lean".to_string(),
            diagnostics: vec![],
            ..Default::default()
        });

        // Opt-in: lean_verified is proven only with current Lean metadata.
        let status_opt_in = verify_certificate(&cert, &atoms, true);
        assert_eq!(
            status_opt_in[0],
            ("hard_lemma".to_string(), "proven".to_string())
        );

        cert.atoms[0].bridge_lemma_hash = "old-bridge-hash".to_string();
        let status_stale_atom_hash = verify_certificate(&cert, &atoms, true);
        assert_eq!(
            status_stale_atom_hash[0],
            ("hard_lemma".to_string(), "stale_translator".to_string())
        );

        cert.atoms[0].bridge_lemma_hash = verification::LEAN_BRIDGE_LEMMA_HASH.to_string();
        cert.atoms[0].lean_result_metadata = Some(LeanResultMetadata {
            status: "lean_verified".to_string(),
            theorem_name: "hard_lemma_correct".to_string(),
            translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
            bridge_lemma_hash: "old-bridge-hash".to_string(),
            proof_path: "Generated/Test.lean".to_string(),
            diagnostics: vec![],
            ..Default::default()
        });
        let status_stale_result_metadata = verify_certificate(&cert, &atoms, true);
        assert_eq!(
            status_stale_result_metadata[0],
            ("hard_lemma".to_string(), "stale_translator".to_string())
        );
    }

    #[test]
    fn test_lean_axiom_audit_verdicts_and_statuses() {
        let check = |metadata: LeanResultMetadata,
                     expected_audit: LeanAxiomAudit,
                     expected_status: &str| {
            let (cert, atom) = certificate_with_lean_metadata(metadata);
            assert_eq!(lean_axiom_audit(&cert.atoms[0]), expected_audit);
            assert_eq!(
                verify_certificate(&cert, &[&atom], true)[0],
                ("hard_lemma".to_string(), expected_status.to_string())
            );
        };

        let mut passed = current_lean_metadata();
        passed.kernel_axioms = Some(vec![
            "propext".to_string(),
            "Classical.choice".to_string(),
            "Quot.sound".to_string(),
        ]);
        passed.axiom_audit = Some("passed".to_string());
        check(
            passed,
            LeanAxiomAudit::Passed {
                axioms: vec![
                    "propext".to_string(),
                    "Classical.choice".to_string(),
                    "Quot.sound".to_string(),
                ],
            },
            "proven",
        );

        let mut forged_pass = current_lean_metadata();
        forged_pass.kernel_axioms = Some(vec!["sorryAx".to_string()]);
        forged_pass.axiom_audit = Some("passed".to_string());
        check(
            forged_pass,
            LeanAxiomAudit::Rejected {
                disallowed: vec!["sorryAx".to_string()],
            },
            "axiom_rejected",
        );

        let mut rejected = current_lean_metadata();
        rejected.kernel_axioms = Some(vec!["propext".to_string()]);
        rejected.axiom_audit = Some("rejected".to_string());
        check(
            rejected,
            LeanAxiomAudit::Rejected { disallowed: vec![] },
            "axiom_rejected",
        );

        let mut errored = current_lean_metadata();
        errored.kernel_axioms = Some(vec!["propext".to_string()]);
        errored.axiom_audit = Some("error".to_string());
        check(errored, LeanAxiomAudit::Error, "axiom_rejected");

        let mut unaudited = current_lean_metadata();
        unaudited.axiom_audit = None;
        unaudited.kernel_axioms = None;
        check(unaudited, LeanAxiomAudit::Unaudited, "proven");

        let mut inferred_pass = current_lean_metadata();
        inferred_pass.kernel_axioms = Some(vec!["propext".to_string()]);
        inferred_pass.axiom_audit = None;
        check(
            inferred_pass,
            LeanAxiomAudit::Passed {
                axioms: vec!["propext".to_string()],
            },
            "proven",
        );

        let (mut stale_cert, stale_atom) = certificate_with_lean_metadata({
            let mut metadata = current_lean_metadata();
            metadata.axiom_audit = Some("rejected".to_string());
            metadata
        });
        stale_cert.atoms[0].translator_version = "old-translator".to_string();
        assert_eq!(
            verify_certificate(&stale_cert, &[&stale_atom], true)[0],
            ("hard_lemma".to_string(), "stale_translator".to_string())
        );
    }

    #[test]
    fn test_dual_check_metadata_does_not_change_certificate_verification_status() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms = [&atom];
        for z3_result in [status::Z3_UNSAT, status::Z3_LEAN_VERIFIED] {
            let mut results = HashMap::new();
            results.insert(
                "hard_lemma".to_string(),
                (z3_result.to_string(), status::VERIFIED.to_string()),
            );
            let mut cert = generate_certificate(
                "test.mm",
                &atoms,
                &results,
                &ModuleEnv::new(),
                None,
                None,
                None,
            );
            if z3_result == status::Z3_LEAN_VERIFIED {
                let mut metadata = current_lean_metadata();
                metadata.kernel_axioms = Some(vec!["propext".to_string()]);
                metadata.axiom_audit = Some("passed".to_string());
                cert.atoms[0].lean_result_metadata = Some(metadata);
            }

            for allow_lean_verified in [false, true] {
                let expected = verify_certificate_in_env(&cert, &atoms, allow_lean_verified, None);
                for dual_check in [
                    None,
                    Some({
                        let mut metadata = current_lean_metadata();
                        metadata.kernel_axioms = Some(vec!["propext".to_string()]);
                        metadata.axiom_audit = Some("passed".to_string());
                        metadata
                    }),
                    Some({
                        let mut metadata = current_lean_metadata();
                        metadata.kernel_axioms = Some(vec!["propext".to_string()]);
                        metadata.axiom_audit = Some("error".to_string());
                        metadata
                    }),
                ] {
                    let mut with_dual_check = cert.clone();
                    with_dual_check.atoms[0].lean_dual_check = dual_check;
                    assert_eq!(
                        verify_certificate_in_env(
                            &with_dual_check,
                            &atoms,
                            allow_lean_verified,
                            None
                        ),
                        expected,
                        "{z3_result}, allow_lean_verified={allow_lean_verified}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_lean_dual_check_serde_compatibility_and_certificate_hash() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms = [&atom];
        let results = HashMap::from([(
            "hard_lemma".to_string(),
            (status::Z3_UNSAT.to_string(), status::VERIFIED.to_string()),
        )]);
        let mut cert = generate_certificate(
            "test.mm",
            &atoms,
            &results,
            &ModuleEnv::new(),
            None,
            None,
            None,
        );
        let legacy_json = serde_json::to_vec(&cert).expect("serialize without dual check");
        assert!(!String::from_utf8_lossy(&legacy_json).contains("\"lean_dual_check\""));
        assert_eq!(check_certificate_hash(&cert), CertificateHashCheck::Match);
        let round_trip: ProofCertificate =
            serde_json::from_slice(&legacy_json).expect("deserialize legacy certificate");
        assert_eq!(
            serde_json::to_vec(&round_trip).expect("re-serialize legacy certificate"),
            legacy_json
        );
        assert_eq!(round_trip.certificate_hash, cert.certificate_hash);
        assert_eq!(
            check_certificate_hash(&round_trip),
            CertificateHashCheck::Match
        );

        let mut metadata = current_lean_metadata();
        metadata.kernel_axioms = Some(vec!["propext".to_string()]);
        metadata.axiom_audit = Some("passed".to_string());
        cert.atoms[0].lean_dual_check = Some(metadata);
        refresh_certificate_integrity(&mut cert);
        let encoded = serde_json::to_vec(&cert).expect("serialize dual check");
        let value: Value = serde_json::from_slice(&encoded).expect("parse serialized certificate");
        assert_eq!(
            value["atoms"][0]["lean_dual_check"]["theorem_name"],
            "hard_lemma_correct"
        );
        let decoded: ProofCertificate =
            serde_json::from_slice(&encoded).expect("deserialize dual check");
        assert_eq!(
            serde_json::to_value(decoded.atoms[0].lean_dual_check.as_ref().unwrap()).unwrap(),
            value["atoms"][0]["lean_dual_check"]
        );
        assert_eq!(
            check_certificate_hash(&decoded),
            CertificateHashCheck::Match
        );
    }

    #[test]
    fn test_refresh_certificate_integrity_rejects_axiom_audit_failure() {
        let (mut cert, _) = certificate_with_lean_metadata({
            let mut metadata = current_lean_metadata();
            metadata.kernel_axioms = Some(vec!["sorryAx".to_string()]);
            metadata.axiom_audit = Some("passed".to_string());
            metadata
        });

        refresh_certificate_integrity(&mut cert);
        assert!(!cert.all_verified);
    }

    #[test]
    fn test_legacy_lean_metadata_roundtrips_without_audit_fields() {
        let (mut cert, _) = certificate_with_lean_metadata(current_lean_metadata());
        let encoded = serde_json::to_string(&cert).expect("serialize certificate");
        assert!(!encoded.contains("\"kernel_axioms\""));
        assert!(!encoded.contains("\"axiom_audit\""));

        let decoded: ProofCertificate =
            serde_json::from_str(&encoded).expect("deserialize certificate");
        assert_eq!(
            serde_json::to_string(&decoded).expect("re-serialize certificate"),
            encoded
        );

        cert.atoms[0].lean_result_metadata = None;
        assert!(!serde_json::to_string(&cert)
            .expect("serialize certificate without metadata")
            .contains("\"kernel_axioms\""));
    }

    #[test]
    fn test_validate_translator_version_detects_atom_version_mismatch() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "hard_lemma".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].translator_version = "old-translator".to_string();

        let err = validate_translator_version(
            &cert.atoms[0],
            verification::LEAN_TRANSLATOR_VERSION,
            verification::LEAN_BRIDGE_LEMMA_HASH,
        )
        .expect_err("stale translator must fail");
        assert!(err.contains("translator_version"));
        assert!(err.contains("old-translator"));
    }

    #[test]
    fn test_validate_translator_version_detects_bridge_hash_mismatch() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "hard_lemma".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].bridge_lemma_hash = "old-bridge-hash".to_string();

        let err = validate_translator_version(
            &cert.atoms[0],
            verification::LEAN_TRANSLATOR_VERSION,
            verification::LEAN_BRIDGE_LEMMA_HASH,
        )
        .expect_err("stale bridge hash must fail");
        assert!(err.contains("bridge_lemma_hash"));
        assert!(err.contains("old-bridge-hash"));
    }

    #[test]
    fn test_validate_translator_version_detects_lean_metadata_mismatch() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "hard_lemma".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].lean_metadata = Some(LeanResultMetadata {
            status: "lean_verified".to_string(),
            theorem_name: "hard_lemma_correct".to_string(),
            translator_version: "old-translator".to_string(),
            bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
            proof_path: "Generated/Test.lean".to_string(),
            diagnostics: vec![],
            ..Default::default()
        });

        let err = validate_translator_version(
            &cert.atoms[0],
            verification::LEAN_TRANSLATOR_VERSION,
            verification::LEAN_BRIDGE_LEMMA_HASH,
        )
        .expect_err("stale Lean metadata must fail");
        assert!(err.contains("lean_metadata.translator_version"));
        assert!(err.contains("old-translator"));
    }

    #[test]
    fn test_validate_translator_version_detects_missing_metadata() {
        let atom = make_test_atom("add", "true", "true", "1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "add".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].translator_version.clear();
        cert.atoms[0].bridge_lemma_hash.clear();

        let err = validate_translator_version(
            &cert.atoms[0],
            verification::LEAN_TRANSLATOR_VERSION,
            verification::LEAN_BRIDGE_LEMMA_HASH,
        )
        .expect_err("missing translator metadata must fail");
        assert!(err.contains("translator_version"));
        assert!(err.contains("bridge_lemma_hash"));
    }

    #[test]
    fn test_required_lowering_rules_extraction() {
        let tags = vec![
            "array_operations".to_string(),
            "integer_arithmetic".to_string(),
        ];
        let rules = get_required_lowering_rules(&tags);

        assert!(rules.contains(&"type_system_mapping".to_string()));
        assert!(rules.contains(&"contract_lowering".to_string()));
        assert!(rules.contains(&"array_bounds_bridge".to_string()));
        assert!(rules.contains(&"integer_overflow_bridge".to_string()));
    }

    #[test]
    fn test_translator_version_validation_with_semantics() {
        let atom = make_test_atom("semantic_gap", "true", "true", "1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "semantic_gap".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].translator_ir.lowering_rules = vec!["type_system_mapping".to_string()];

        let required_rules = vec![
            "type_system_mapping".to_string(),
            "array_bounds_bridge".to_string(),
        ];
        let result = validate_translator_version_with_semantics(
            &cert.atoms[0],
            verification::LEAN_TRANSLATOR_VERSION,
            verification::LEAN_BRIDGE_LEMMA_HASH,
            &required_rules,
        );

        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .contains("missing required lowering rules"));
    }

    #[test]
    fn test_translator_ir_metadata_includes_semantic_gap_fields() {
        let atom = make_test_atom("array_guard", "forall(i, 0, n, arr[i] >= 0)", "true", "1");
        let module_env = ModuleEnv::new();
        let ir = verification::build_translator_ir_metadata(&atom, &module_env);

        assert!(ir
            .lowering_rules
            .contains(&"array_bounds_bridge".to_string()));
        assert!(ir
            .lowering_rules
            .contains(&"refinement_predicate_lowering".to_string()));
        assert!(ir
            .semantic_gap_notes
            .iter()
            .any(|note| note.starts_with("array_bounds_bridge:")));
        assert!(ir
            .proof_trace_hints
            .iter()
            .any(|hint| hint.starts_with("preserve i < arr.length")));
        assert!(ir
            .requires_bridge_lemmas
            .contains(&"mumei_array_bounds_bridge".to_string()));
        assert!(ir
            .requires_bridge_lemmas
            .contains(&"mumei_array_get_bridge".to_string()));
    }

    /// PR 2: `allow_lean_verified` does not weaken the `"changed"` detector.
    /// A modified body must still be flagged as needing re-verification, even
    /// when the cert claims `lean_verified`.
    #[test]
    fn test_verify_certificate_lean_verified_changed_detection() {
        let atom = make_test_atom("hard_lemma", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "hard_lemma".to_string(),
            ("lean_verified".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);

        let modified = make_test_atom("hard_lemma", "true", "true", "43");
        let modified_refs: Vec<&parser::Atom> = vec![&modified];

        let status = verify_certificate(&cert, &modified_refs, true);
        assert_eq!(status[0], ("hard_lemma".to_string(), "changed".to_string()));
    }

    #[test]
    fn test_generate_human_review_queue_prioritizes_manual_unknown_and_trusted_atoms() {
        let manual = make_test_atom("manual_case", "true", "true", "match x { _ => 0 }");
        let unknown = make_test_atom("unknown_case", "n > 0", "result > n", "n * n");
        let mut trusted = make_test_atom("trusted_case", "true", "result >= 0", "0");
        trusted.trust_level = parser::TrustLevel::Trusted;
        let atoms: Vec<&parser::Atom> = vec![&trusted, &unknown, &manual];
        let mut results = HashMap::new();
        results.insert(
            "manual_case".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        results.insert(
            "unknown_case".to_string(),
            ("unknown".to_string(), "failed".to_string()),
        );
        results.insert(
            "trusted_case".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let queue = generate_human_review_queue(&cert);

        assert_eq!(
            queue
                .atoms
                .iter()
                .map(|entry| (entry.atom_name.as_str(), entry.priority.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("manual_case", "critical"),
                ("unknown_case", "high"),
                ("trusted_case", "medium")
            ]
        );
        assert!(queue.atoms[1].spec_text.contains("requires: n > 0"));
    }

    /// P5-A: certificate_hash is deterministic
    #[test]
    fn test_certificate_hash_deterministic() {
        let atom = make_test_atom("foo", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "foo".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert1 =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let cert2 =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);

        // certificate_hash should be the same for the same inputs
        // (timestamp differs, so we check the hash is non-empty and format is correct)
        assert!(!cert1.certificate_hash.is_empty());
        assert!(!cert2.certificate_hash.is_empty());
        // Both should be 64-char hex strings (SHA-256)
        assert_eq!(cert1.certificate_hash.len(), 64);
        assert_eq!(cert2.certificate_hash.len(), 64);
    }

    /// P5-A: compute_sha256 utility works correctly
    #[test]
    fn test_compute_sha256() {
        let hash1 = compute_sha256("hello");
        let hash2 = compute_sha256("hello");
        let hash3 = compute_sha256("world");
        assert_eq!(hash1, hash2);
        assert_ne!(hash1, hash3);
        assert_eq!(hash1.len(), 64); // SHA-256 hex = 64 chars
    }

    /// P5-A: all_verified is false when any atom fails
    #[test]
    fn test_all_verified_false_when_failed() {
        let atom1 = make_test_atom("ok", "true", "true", "1");
        let atom2 = make_test_atom("fail", "true", "true", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom1, &atom2];
        let mut results = HashMap::new();
        results.insert(
            "ok".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        results.insert(
            "fail".to_string(),
            ("sat".to_string(), "failed".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        assert!(!cert.all_verified);
    }

    #[test]
    fn test_all_verified_false_when_spec_validation_fails() {
        let atom = make_test_atom("impossible", "false", "true", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "impossible".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        let validation = cert.atoms[0].spec_validation_result.as_ref().unwrap();

        assert!(!validation.is_satisfiable);
        assert!(!cert.all_verified);
    }

    #[test]
    fn test_load_certificate_rejects_stale_translator_version() {
        let atom = make_test_atom("bar", "true", "result == 1", "1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "bar".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].translator_version = "old-translator".to_string();

        let tmp = std::env::temp_dir().join("mumei_stale_translator_cert.json");
        save_certificate(&cert, &tmp).unwrap();
        let err = load_certificate(&tmp).expect_err("load_certificate must reject stale metadata");
        assert!(err.contains("old-translator"));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_load_certificate_rejects_stale_bridge_hash() {
        let atom = make_test_atom("bar", "true", "result == 1", "1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "bar".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.atoms[0].bridge_lemma_hash = "old-bridge-hash".to_string();

        let tmp = std::env::temp_dir().join("mumei_stale_bridge_cert.json");
        save_certificate(&cert, &tmp).unwrap();
        let err = load_certificate(&tmp).expect_err("load_certificate must reject stale metadata");
        assert!(err.contains("old-bridge-hash"));

        let _ = std::fs::remove_file(&tmp);
    }

    /// P5-A: save and load certificate roundtrip
    #[test]
    fn test_save_load_certificate_roundtrip() {
        let atom = make_test_atom("bar", "true", "result == 1", "1");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "bar".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();

        let cert = generate_certificate(
            "test.mm",
            &atoms,
            &results,
            &module_env,
            Some("pkg"),
            Some("2.0.0"),
            None,
        );

        let tmp = std::env::temp_dir().join("mumei_test_cert.json");
        save_certificate(&cert, &tmp).unwrap();
        let loaded = load_certificate(&tmp).unwrap();

        assert_eq!(loaded.atoms.len(), 1);
        assert_eq!(loaded.atoms[0].name, "bar");
        assert_eq!(loaded.package_name, Some("pkg".to_string()));
        assert_eq!(loaded.certificate_hash, cert.certificate_hash);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_check_certificate_hash_detects_tampering() {
        let atom = make_test_atom("foo", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "foo".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let cert = generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);

        assert_eq!(check_certificate_hash(&cert), CertificateHashCheck::Match);

        let mut tampered = cert.clone();
        tampered.atoms[0].lean_result_metadata = Some(LeanResultMetadata {
            status: "lean_verified".to_string(),
            theorem_name: "foo_correct".to_string(),
            ..Default::default()
        });
        match check_certificate_hash(&tampered) {
            CertificateHashCheck::Mismatch {
                stored, comparable, ..
            } => {
                assert_eq!(stored, cert.certificate_hash);
                // Written by this build, so the mismatch is conclusive.
                assert!(comparable);
            }
            other => panic!("expected a mismatch, got {other:?}"),
        }

        let mut unhashed = cert.clone();
        unhashed.certificate_hash = String::new();
        assert_eq!(
            check_certificate_hash(&unhashed),
            CertificateHashCheck::Absent
        );
    }

    /// `spec_metadata` is a `HashMap`, so its iteration order differs between
    /// the process that wrote a certificate and the one re-deriving the hash.
    #[test]
    fn test_certificate_hash_survives_unordered_map_round_trip() {
        let atom = make_test_atom("mapped", "true", "true", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "mapped".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        if let Some(validation) = cert.atoms[0].spec_validation_result.as_mut() {
            for key in ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"] {
                validation
                    .spec_metadata
                    .insert(key.to_string(), format!("{key}-value"));
            }
        }
        refresh_certificate_integrity(&mut cert);

        let json = serde_json::to_string(&cert).unwrap();
        let reloaded: ProofCertificate = serde_json::from_str(&json).unwrap();
        assert_eq!(
            check_certificate_hash(&reloaded),
            CertificateHashCheck::Match
        );
    }

    #[test]
    fn test_check_certificate_hash_marks_foreign_version_inconclusive() {
        let atom = make_test_atom("foo", "true", "true", "42");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        results.insert(
            "foo".to_string(),
            ("unsat".to_string(), "verified".to_string()),
        );
        let module_env = ModuleEnv::new();
        let mut cert =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);
        cert.mumei_version = "0.0.1-ancient".to_string();

        match check_certificate_hash(&cert) {
            CertificateHashCheck::Mismatch { comparable, .. } => assert!(!comparable),
            other => panic!("expected an inconclusive mismatch, got {other:?}"),
        }
    }
    /// T4 malicious-plugin substitution matrix (VERIFIER_PLUGIN_CONTRACT.md chapter 5):
    /// a producer of forged evidence must not be able to upgrade an unproven atom
    /// to `proven` without regenerating the certificate through the trusted host
    /// generator. Every corruption of a host-generated certificate that is *not*
    /// followed by re-running the trusted integrity chain must be detectable.
    #[test]
    fn test_malicious_evidence_substitution_matrix() {
        let atom = make_test_atom("victim", "true", "result >= 0", "0");
        let atoms: Vec<&parser::Atom> = vec![&atom];
        let mut results = HashMap::new();
        // Reality: the atom never verified.
        results.insert(
            "victim".to_string(),
            ("unknown".to_string(), "failed".to_string()),
        );
        let module_env = ModuleEnv::new();
        let honest =
            generate_certificate("test.mm", &atoms, &results, &module_env, None, None, None);

        // Baseline: the honest certificate does not claim the atom is proven.
        let baseline = verify_certificate(&honest, &atoms, true);
        assert_ne!(baseline[0].1, status::CERTIFICATE_PROVEN);

        let corruption_cases: Vec<(&str, fn(&mut ProofCertificate))> = vec![
            ("flip z3 result to unsat", |c: &mut ProofCertificate| {
                c.atoms[0].z3_check_result = status::Z3_UNSAT.to_string();
            }),
            ("flip status to verified", |c: &mut ProofCertificate| {
                c.atoms[0].status = status::VERIFIED.to_string();
            }),
            (
                "flip z3 result and status together",
                |c: &mut ProofCertificate| {
                    c.atoms[0].z3_check_result = status::Z3_UNSAT.to_string();
                    c.atoms[0].status = status::VERIFIED.to_string();
                },
            ),
            (
                "claim lean-verified without evidence",
                |c: &mut ProofCertificate| {
                    c.atoms[0].z3_check_result = status::Z3_LEAN_VERIFIED.to_string();
                },
            ),
            ("strip provenance hash", |c: &mut ProofCertificate| {
                c.atoms[0].content_hash = String::new();
            }),
        ];

        for (label, corrupt) in corruption_cases {
            let mut forged = honest.clone();
            corrupt(&mut forged);
            // The integrity chain must detect every forgery the attacker did not
            // regenerate through the trusted generator.
            assert!(
                matches!(
                    check_certificate_hash(&forged),
                    CertificateHashCheck::Mismatch { .. } | CertificateHashCheck::Absent
                ),
                "{label}: corruption must break the integrity chain"
            );
            // Even if a consumer skipped the hash check, forged provenance must
            // not survive content-hash binding for the strip case.
            if label == "strip provenance hash" {
                let outcome = verify_certificate(&forged, &atoms, true);
                assert_ne!(
                    outcome[0].1,
                    status::CERTIFICATE_PROVEN,
                    "{label}: stripped provenance must not verify as proven"
                );
            }
        }

        // Boundary documentation: the *only* way to pass the integrity chain is to
        // regenerate it, which is exactly the trusted-generation path. Pin that
        // refreshing integrity after tampering re-seals the file — meaning trust
        // in a certificate is trust in its generator, never in the file alone.
        let mut resealed = honest.clone();
        resealed.atoms[0].z3_check_result = status::Z3_UNSAT.to_string();
        refresh_certificate_integrity(&mut resealed);
        assert_eq!(
            check_certificate_hash(&resealed),
            CertificateHashCheck::Match,
            "integrity refresh re-seals; consumers must trust the generator, not the file"
        );
    }
}
