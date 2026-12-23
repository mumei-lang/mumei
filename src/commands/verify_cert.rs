use crate::pipeline::*;
use mumei_core::parser::Item;
use mumei_core::{parser, proof_cert, verification};
use serde_json::{json, Value};
use std::path::Path;

const MAX_PIN_BYTES: u64 = 64 * 1024;

fn display_toolchain_value(value: &Value) -> String {
    if value.is_null() {
        "unrecorded".to_owned()
    } else {
        value.to_string()
    }
}

struct ToolchainReport {
    observed: Value,
    status: &'static str,
    mismatches: Vec<proof_cert::ToolchainPinMismatch>,
    error: Option<&'static str>,
    failure: bool,
}

struct EvidencePinReport {
    status: &'static str,
    mismatches: Vec<proof_cert::EvidencePinMismatch>,
    error: Option<String>,
    failure: bool,
    consumable: bool,
    blocking_checks: Vec<&'static str>,
}

fn evaluate_toolchain(cert: &proof_cert::ProofCertificate, path: Option<&Path>) -> ToolchainReport {
    let observed = proof_cert::ObservedToolchain::from(cert);
    let pin = path.map(|path| {
        let bytes = super::input::read_regular_no_symlinks(path, MAX_PIN_BYTES).map_err(|_| {
            "cannot read toolchain pin as a regular, non-symlink file of at most 64 KiB"
        })?;
        proof_cert::ToolchainPin::parse(&bytes)
    });
    let (status, mismatches, error) = match pin {
        None => ("unchecked", Vec::new(), None),
        Some(Err(error)) => ("invalid", Vec::new(), Some(error)),
        Some(Ok(pin)) => {
            let mismatches = pin.mismatches(&observed);
            let status = if mismatches.is_empty() {
                "matched"
            } else {
                "mismatch"
            };
            (status, mismatches, None)
        }
    };
    let failure = matches!(status, "invalid" | "mismatch");
    ToolchainReport {
        observed: json!(observed),
        status,
        mismatches,
        error,
        failure,
    }
}

fn print_toolchain_human(report: &ToolchainReport) {
    println!("Observed toolchain (recorded in certificate):");
    if let Value::Object(fields) = &report.observed {
        for (field, value) in fields {
            println!("  {field}: {}", display_toolchain_value(value));
        }
    }
    println!("Toolchain pin verification: {}", report.status);
    for mismatch in &report.mismatches {
        println!(
            "  {}: expected {}, observed {}",
            mismatch.field,
            display_toolchain_value(&mismatch.expected),
            display_toolchain_value(&mismatch.observed)
        );
    }
    if let Some(error) = report.error {
        eprintln!("❌ --toolchain-pin: {error}");
    }
}

fn evaluate_evidence_pin(
    cert: &proof_cert::ProofCertificate,
    path: Option<&Path>,
) -> Option<EvidencePinReport> {
    let path = path?;
    let pin = super::input::read_regular_no_symlinks(path, MAX_PIN_BYTES)
        .map_err(|_| {
            "cannot read evidence pin as a regular, non-symlink file of at most 64 KiB".to_string()
        })
        .and_then(|bytes| proof_cert::EvidencePin::parse(&bytes));
    let (status, mismatches, error) = match pin {
        Err(error) => ("invalid", Vec::new(), Some(error)),
        Ok(pin) => {
            let mismatches = pin.mismatches(cert);
            let status = if mismatches.is_empty() {
                "matched"
            } else {
                "mismatch"
            };
            (status, mismatches, None)
        }
    };
    let failure = matches!(status, "invalid" | "mismatch");
    Some(EvidencePinReport {
        status,
        mismatches,
        error,
        failure,
        consumable: false,
        blocking_checks: Vec::new(),
    })
}

fn print_evidence_pin_human(report: &EvidencePinReport) {
    println!("Evidence pin comparison: {}", report.status);
    println!(
        "Evidence consumable under certificate verification: {}",
        report.consumable
    );
    if !report.blocking_checks.is_empty() {
        println!("  blocking_checks: [{}]", report.blocking_checks.join(", "));
    }
    for mismatch in &report.mismatches {
        println!(
            "  {} {}: expected {}, observed {} ({})",
            mismatch.atom,
            mismatch.dimension,
            mismatch.expected,
            mismatch.observed,
            mismatch.reason
        );
    }
    if let Some(error) = &report.error {
        eprintln!("❌ --evidence-pin: {error}");
    }
}

struct RuntimeReport {
    validation: mumei_core::runtime_config::RuntimeValidation,
    policy: Option<mumei_core::runtime_config::RuntimePolicyEvaluation>,
    failure: bool,
}

fn evaluate_runtime(cert: &proof_cert::ProofCertificate, path: Option<&Path>) -> RuntimeReport {
    let validation = mumei_core::runtime_config::validate_runtime_effective_configuration(cert);
    let policy = path.map(|path| {
        let runtime = if matches!(
            validation,
            mumei_core::runtime_config::RuntimeValidation::Valid
        ) {
            cert.runtime_effective_configuration.as_ref()
        } else {
            None
        };
        super::input::read_regular_no_symlinks(path, MAX_PIN_BYTES).map_or(
            mumei_core::runtime_config::RuntimePolicyEvaluation::InvalidPolicy,
            |bytes| mumei_core::runtime_config::evaluate_runtime_policy(&bytes, runtime),
        )
    });
    let failure = matches!(
        validation,
        mumei_core::runtime_config::RuntimeValidation::Invalid(_)
    ) || policy
        .as_ref()
        .is_some_and(mumei_core::runtime_config::RuntimePolicyEvaluation::failure);
    RuntimeReport {
        validation,
        policy,
        failure,
    }
}

fn print_runtime_human(report: &RuntimeReport) {
    println!(
        "Runtime effective-configuration validation: {}",
        report.validation.status()
    );
    for issue in report.validation.issues() {
        if let Some(atom_index) = issue.atom_index {
            println!("  atom[{atom_index}]: {}", issue.code);
        } else {
            println!("  {}", issue.code);
        }
    }
    if let Some(policy) = &report.policy {
        println!("Runtime policy verification: {}", policy.status());
        for failure in policy.failures() {
            if let Some(atom_index) = failure.atom_index {
                println!(
                    "  requirement[{}] atom[{atom_index}]: {}",
                    failure.requirement_index, failure.code
                );
            } else {
                println!(
                    "  requirement[{}]: {}",
                    failure.requirement_index, failure.code
                );
            }
        }
    }
}

fn runtime_json(report: &RuntimeReport) -> Value {
    let mut output = json!({
        "runtime_effective_configuration_validation": {
            "status": report.validation.status(),
            "issues": report.validation.issues().iter().map(mumei_core::runtime_config::RuntimeValidationIssue::as_json).collect::<Vec<_>>(),
        },
    });
    if let Some(policy) = &report.policy {
        output["runtime_policy_verification"] = json!({
            "status": policy.status(),
            "failures": policy.failures().iter().map(mumei_core::runtime_config::RuntimePolicyFailure::as_json).collect::<Vec<_>>(),
        });
    }
    output
}

fn print_pin_json(
    toolchain: &ToolchainReport,
    evidence: Option<&EvidencePinReport>,
    runtime: &RuntimeReport,
) {
    let mut output = json!({
        "observed_toolchain": toolchain.observed,
        "pin_verification": {
            "status": toolchain.status,
            "mismatches": toolchain.mismatches,
            "error": toolchain.error,
        },
    });
    if let Some(evidence) = evidence {
        output["evidence_pin_verification"] = json!({
            "status": evidence.status,
            "mismatches": evidence.mismatches,
            "error": evidence.error,
            "consumable": evidence.consumable,
            "blocking_checks": evidence.blocking_checks,
        });
    }
    if let Value::Object(runtime_fields) = runtime_json(runtime) {
        for (key, value) in runtime_fields {
            output[key] = value;
        }
    }
    println!("{output}");
}

pub(crate) struct VerifyCertPins<'a> {
    pub toolchain_pin: Option<&'a Path>,
    pub evidence_pin: Option<&'a Path>,
    pub runtime_policy: Option<&'a Path>,
}

pub(crate) fn cmd_verify_cert(
    cert_path: &str,
    input: &str,
    allow_lean_verified: bool,
    strict: bool,
    require_z3_match: bool,
    pins: VerifyCertPins<'_>,
    json: bool,
) {
    macro_rules! human {
        ($($arg:tt)*) => {
            if json {
                eprintln!($($arg)*)
            } else {
                println!($($arg)*)
            }
        };
    }
    human!(
        "🔍 Mumei verify-cert: checking '{}' against '{}'...",
        cert_path,
        input
    );
    if allow_lean_verified {
        human!("  ℹ️  --allow-lean-verified: lean_verified atoms will be accepted as proven");
    }

    let cert = match proof_cert::load_certificate(Path::new(cert_path)) {
        Ok(c) => c,
        Err(_) if json => {
            println!(
                "{}",
                json!({
                    "observed_toolchain": Value::Null,
                    "pin_verification": {
                        "status": "unchecked",
                        "mismatches": [],
                        "error": "could not load proof certificate",
                    },
                })
            );
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("❌ {}", e);
            std::process::exit(1);
        }
    };
    let toolchain_report = evaluate_toolchain(&cert, pins.toolchain_pin);
    let mut evidence_report = evaluate_evidence_pin(&cert, pins.evidence_pin);
    let runtime_report = evaluate_runtime(&cert, pins.runtime_policy);
    if json {
        if evidence_report.is_none() {
            print_pin_json(&toolchain_report, None, &runtime_report);
        }
    } else {
        print_toolchain_human(&toolchain_report);
    }
    let pin_failure = toolchain_report.failure;
    let evidence_pin_failure = evidence_report
        .as_ref()
        .is_some_and(|report| report.failure);
    let runtime_z3 = verification::linked_z3_version();
    let runtime_z3_string = verification::linked_z3_version_string();
    let z3_version_mismatch = match verification::parse_z3_version(&cert.z3_version) {
        Some(version) if version == (runtime_z3.0, runtime_z3.1, runtime_z3.2) => false,
        Some(_) => {
            eprintln!(
                    "⚠️  certificate was produced with Z3 {} but this verifier links Z3 {}; verdicts on solver-sensitive obligations may differ",
                    cert.z3_version, runtime_z3_string
                );
            true
        }
        None => {
            eprintln!("⚠️  certificate does not record a parseable Z3 version");
            true
        }
    };
    // Policy-version correspondence (mumei#1647): the policy version is mixed
    // into every proof hash, so a certificate written under a different policy
    // generation reflects verifier semantics that may no longer hold. This is
    // a warning, not a failure: the certificate still records exactly what was
    // proven, and --strict re-verifies hashes against the live source. Legacy
    // certificates (the field predates introduction) report 0 and are treated
    // as unknown-generation rather than matching anything.
    let current_policy = mumei_core::resolver::VERIFIER_POLICY_VERSION;
    if cert.verifier_policy_version == 0 {
        eprintln!(
            "⚠️  certificate does not record a verifier policy version (predates policy recording); its proofs reflect an unknown verifier-policy generation (current: {current_policy})"
        );
    } else if cert.verifier_policy_version != current_policy {
        eprintln!(
            "⚠️  certificate was produced under verifier policy version {} but this build uses {}; cached verdicts reflect superseded verifier semantics — regenerate with `mumei verify --proof-cert`",
            cert.verifier_policy_version, current_policy
        );
    }

    let (items, module_env, _imports, _source) =
        load_and_prepare_with_full_options(input, false, allow_lean_verified);

    let mut atom_refs: Vec<&parser::Atom> = items
        .iter()
        .filter_map(|item| {
            if let Item::Atom(a) = item {
                Some(a)
            } else {
                None
            }
        })
        .collect();
    // Also include ImplBlock methods for certificate verification (with qualified names)
    let mut qualified_methods: Vec<parser::Atom> = Vec::new();
    for item in &items {
        if let Item::ImplBlock(ib) = item {
            for method in &ib.methods {
                let mut qualified = method.clone();
                qualified.name = format!("{}::{}", ib.struct_name, method.name);
                qualified_methods.push(qualified);
            }
        }
    }
    for qm in &qualified_methods {
        atom_refs.push(qm);
    }

    let results = proof_cert::verify_certificate_in_env(
        &cert,
        &atom_refs,
        allow_lean_verified,
        Some(&module_env),
    );

    let mut proven = 0;
    let mut trusted = 0;
    let mut changed = 0;
    let mut dependency_changed = 0;
    let mut dependency_unchecked = 0;
    let mut unproven = 0;
    let mut axiom_rejected = 0;
    let mut missing = 0;

    for check in &results {
        let name = &check.name;
        let status = &check.status;
        let icon = match status.as_str() {
            proof_cert::status::CERTIFICATE_PROVEN => {
                proven += 1;
                "✅"
            }
            proof_cert::status::CERTIFICATE_TRUSTED => {
                trusted += 1;
                "🛡️"
            }
            proof_cert::status::CERTIFICATE_CHANGED => {
                changed += 1;
                "⚠️"
            }
            proof_cert::status::CERTIFICATE_DEPENDENCY_CHANGED => {
                dependency_changed += 1;
                "⚠️"
            }
            proof_cert::status::CERTIFICATE_DEPENDENCY_UNCHECKED => {
                dependency_unchecked += 1;
                "⚠️"
            }
            proof_cert::status::CERTIFICATE_UNPROVEN => {
                unproven += 1;
                "❓"
            }
            proof_cert::status::CERTIFICATE_AXIOM_REJECTED => {
                axiom_rejected += 1;
                "❌"
            }
            _ => {
                missing += 1;
                "❌"
            }
        };
        if status == proof_cert::status::CERTIFICATE_TRUSTED {
            human!("  {} {}: trusted (body not checked)", icon, name);
        } else {
            human!("  {} {}: {}", icon, name, status);
        }
        if !check.changed_dependencies.is_empty() {
            human!(
                "      changed_dependencies: [{}]",
                check.changed_dependencies.join(", ")
            );
        }
        if !check.unchecked_dependencies.is_empty() {
            human!(
                "      unchecked_dependencies: [{}]",
                check.unchecked_dependencies.join(", ")
            );
        }

        // P5-A: Print extended fields for each atom certificate
        if let Some(ac) = cert.atoms.iter().find(|a| a.name == *name) {
            if !ac.proof_hash.is_empty() {
                human!("      proof_hash: {}", ac.proof_hash);
            }
            if !ac.dependencies.is_empty() {
                human!("      dependencies: [{}]", ac.dependencies.join(", "));
            }
            if !ac.effects.is_empty() {
                human!("      effects: [{}]", ac.effects.join(", "));
            }
            if !ac.requires.is_empty() {
                human!("      requires: {}", ac.requires);
            }
            if !ac.ensures.is_empty() {
                human!("      ensures: {}", ac.ensures);
            }
            if !ac.assumed_clauses.is_empty() {
                human!(
                    "      ⚠️  assumed_clauses: [{}]",
                    ac.assumed_clauses.join(", ")
                );
            }
            if ac.z3_check_result == "lean_verified"
                || ac
                    .lean_result_metadata
                    .as_ref()
                    .or(ac.lean_metadata.as_ref())
                    .is_some()
            {
                let lean_metadata = ac
                    .lean_result_metadata
                    .as_ref()
                    .or(ac.lean_metadata.as_ref());
                if let Some(metadata) = lean_metadata {
                    if let Some(kernel_axioms) = metadata.kernel_axioms.as_ref() {
                        human!("      kernel_axioms: {:?}", kernel_axioms);
                    }
                }
                let audit = match proof_cert::lean_axiom_audit(ac) {
                    proof_cert::LeanAxiomAudit::Passed { .. } => "passed".to_string(),
                    proof_cert::LeanAxiomAudit::Rejected { disallowed } => {
                        format!("rejected (disallowed: {:?})", disallowed)
                    }
                    proof_cert::LeanAxiomAudit::Error => "error".to_string(),
                    proof_cert::LeanAxiomAudit::Unaudited => "unaudited".to_string(),
                };
                human!("      axiom_audit: {}", audit);
            }
        }
    }

    human!();
    // P5-A: Print package metadata if present
    if let Some(ref pkg) = cert.package_name {
        human!(
            "Package: {} v{}",
            pkg,
            cert.package_version.as_deref().unwrap_or("?")
        );
    }
    human!(
        "Certificate: {} (generated {} by mumei v{})",
        cert_path,
        cert.timestamp,
        cert.mumei_version
    );
    human!("Certificate hash: {}", cert.certificate_hash);
    // The stored hash is evidence only once it has been re-derived: without
    // this a hand-edited certificate is echoed back unchallenged.
    let mut tampered = false;
    let mut unhashed = false;
    let mut integrity_unestablished = false;
    match proof_cert::check_certificate_hash(&cert) {
        proof_cert::CertificateHashCheck::Match => {
            human!("  ✅ certificate_hash recomputed: match");
        }
        proof_cert::CertificateHashCheck::Absent => {
            unhashed = true;
            integrity_unestablished = true;
            human!("  ⚠️  certificate_hash absent: integrity cannot be checked");
        }
        proof_cert::CertificateHashCheck::Mismatch {
            recomputed,
            generator_version,
            comparable,
            ..
        } => {
            if comparable {
                tampered = true;
                eprintln!(
                    "  ❌ certificate_hash mismatch: recomputed {}. The certificate was modified after generation.",
                    recomputed
                );
            } else {
                integrity_unestablished = true;
                human!(
                    "  ⚠️  certificate_hash mismatch: recomputed {} (certificate written by mumei v{}, this build is v{}). Serialization may differ across versions; re-run `mumei verify --proof-cert` to refresh.",
                    recomputed,
                    generator_version,
                    env!("CARGO_PKG_VERSION")
                );
            }
        }
    }
    let all_verified_now = cert.all_verified
        && !tampered
        && !integrity_unestablished
        && results.iter().all(|check| {
            check.status == proof_cert::status::CERTIFICATE_PROVEN
                || check.status == proof_cert::status::CERTIFICATE_TRUSTED
        });
    human!("All verified: {}", all_verified_now);
    human!(
        "Results: {} proven, {} trusted (body not checked), {} changed, {} dependency_changed, {} dependency_unchecked, {} unproven, {} axiom_rejected, {} missing",
        proven, trusted, changed, dependency_changed, dependency_unchecked, unproven, axiom_rejected, missing
    );

    if changed > 0 {
        human!();
        human!("⚠️  {} atom(s) have changed since certification. Re-run `mumei verify --proof-cert` to update.", changed);
    }
    let unaudited_lean_atoms: Vec<&str> = if strict && allow_lean_verified {
        results
            .iter()
            .filter_map(|check| {
                if check.status != "proven" {
                    return None;
                }
                let atom = cert.atoms.iter().find(|atom| {
                    atom.name == check.name && atom.z3_check_result == "lean_verified"
                })?;
                if matches!(
                    proof_cert::lean_axiom_audit(atom),
                    proof_cert::LeanAxiomAudit::Unaudited
                ) {
                    Some(check.name.as_str())
                } else {
                    None
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let strict_unaudited_failure = !unaudited_lean_atoms.is_empty();
    let strict_dependency_failure = strict && dependency_unchecked > 0;
    let strict_freshness_failure =
        strict && (changed > 0 || dependency_changed > 0 || strict_dependency_failure);
    let strict_integrity_failure = strict && integrity_unestablished;
    let strict_failure =
        strict_freshness_failure || strict_integrity_failure || strict_unaudited_failure;
    if strict_unaudited_failure {
        eprintln!(
            "❌ --strict: --allow-lean-verified accepted unaudited Lean atom(s): {}. Re-run mumei-lean to attach kernel axiom audit metadata.",
            unaudited_lean_atoms.join(", ")
        );
    }
    if strict_integrity_failure {
        human!();
        let reason = if unhashed {
            "certificate_hash absent"
        } else {
            "certificate_hash cannot be compared across mumei versions"
        };
        eprintln!(
            "❌ --strict: certificate '{}' integrity is not established ({}). Re-run `mumei verify --proof-cert` with this build.",
            cert_path, reason
        );
    }
    if strict_freshness_failure {
        human!();
        eprintln!(
            "❌ --strict: certificate '{}' no longer matches '{}' ({} changed atom(s)).",
            cert_path,
            input,
            changed + dependency_changed + dependency_unchecked,
        );
    }
    let z3_version_failure = require_z3_match && z3_version_mismatch;
    if z3_version_failure {
        eprintln!(
            "❌ --require-z3-match: certificate Z3 version does not match the linked verifier"
        );
    }
    if let Some(report) = evidence_report.as_mut() {
        let mut blocking_checks = Vec::new();
        if report.status != "matched" {
            blocking_checks.push("evidence_pin");
        }
        if tampered {
            blocking_checks.push("certificate_integrity");
        }
        if integrity_unestablished {
            blocking_checks.push("certificate_integrity_unestablished");
        }
        if changed > 0 {
            blocking_checks.push("source_content_freshness");
        }
        if dependency_changed > 0 || dependency_unchecked > 0 {
            blocking_checks.push("dependency_freshness");
        }
        if !cert.all_verified || unproven > 0 || axiom_rejected > 0 || missing > 0 {
            blocking_checks.push("certificate_verdict_or_coverage");
        }
        if pin_failure {
            blocking_checks.push("toolchain_pin");
        }
        if strict_unaudited_failure {
            blocking_checks.push("strict_lean_axiom_audit");
        }
        if z3_version_failure {
            blocking_checks.push("runtime_z3_version");
        }
        if matches!(
            runtime_report.validation,
            mumei_core::runtime_config::RuntimeValidation::Invalid(_)
        ) {
            blocking_checks.push("runtime_effective_configuration");
        }
        if runtime_report
            .policy
            .as_ref()
            .is_some_and(mumei_core::runtime_config::RuntimePolicyEvaluation::failure)
        {
            blocking_checks.push("runtime_policy");
        }
        report.consumable = blocking_checks.is_empty();
        report.blocking_checks = blocking_checks;
    }
    if json {
        if evidence_report.is_some() {
            print_pin_json(&toolchain_report, evidence_report.as_ref(), &runtime_report);
        }
    } else if let Some(report) = &evidence_report {
        print_evidence_pin_human(report);
    }
    if !json {
        print_runtime_human(&runtime_report);
    }
    if tampered
        || pin_failure
        || evidence_pin_failure
        || runtime_report.failure
        || strict_failure
        || z3_version_failure
        || unproven > 0
        || axiom_rejected > 0
        || missing > 0
    {
        std::process::exit(1);
    }
}

// =============================================================================
// Emitter dispatch — routes to the correct emitter crate
// =============================================================================
