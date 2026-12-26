use super::generation::compute_atom_content_hash_for_version;
use super::models::{AtomCertificate, LeanResultMetadata, ProofCertificate, SecondCheckerOutcome};
use super::status;
use crate::verification::{self, ModuleEnv};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const LEAN_STANDARD_KERNEL_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeanAxiomAudit {
    Passed { axioms: Vec<String> },
    Rejected { disallowed: Vec<String> },
    Error,
    Unaudited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeanDualCheck {
    Absent,
    Passed,
    Stale,
    AxiomRejected,
    NotVerified,
}

pub fn lean_axiom_audit(atom: &AtomCertificate) -> LeanAxiomAudit {
    let Some(metadata) = lean_result_metadata(atom) else {
        return LeanAxiomAudit::Unaudited;
    };
    lean_axiom_audit_for_metadata(metadata)
}

fn lean_axiom_audit_for_metadata(metadata: &LeanResultMetadata) -> LeanAxiomAudit {
    let disallowed = metadata
        .kernel_axioms
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|axiom| !LEAN_STANDARD_KERNEL_AXIOMS.contains(&axiom.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if !disallowed.is_empty() {
        return LeanAxiomAudit::Rejected { disallowed };
    }

    match metadata.axiom_audit.as_deref() {
        Some("rejected") => LeanAxiomAudit::Rejected { disallowed },
        Some("error") => LeanAxiomAudit::Error,
        Some("passed") => metadata
            .kernel_axioms
            .clone()
            .map(|axioms| LeanAxiomAudit::Passed { axioms })
            .unwrap_or(LeanAxiomAudit::Error),
        Some(_) => LeanAxiomAudit::Error,
        None => metadata
            .kernel_axioms
            .clone()
            .map(|axioms| LeanAxiomAudit::Passed { axioms })
            .unwrap_or(LeanAxiomAudit::Unaudited),
    }
}

fn lean_result_metadata(atom: &AtomCertificate) -> Option<&LeanResultMetadata> {
    atom.lean_result_metadata
        .as_ref()
        .or(atom.lean_metadata.as_ref())
}

pub(crate) fn compute_certificate_hash(cert: &ProofCertificate) -> String {
    // Serialize with empty certificate_hash for deterministic hashing.
    // Hashing goes through `serde_json::Value`, whose object keys are sorted,
    // so any `HashMap` reachable from the certificate (e.g. an atom's
    // `spec_metadata`) hashes the same however its iteration order came out.
    let mut hashable = cert.clone();
    hashable.certificate_hash = String::new();
    let json = serde_json::to_value(&hashable)
        .map(|value| value.to_string())
        .unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(json.as_bytes());
    hex::encode(hasher.finalize())
}

/// Outcome of re-deriving `certificate_hash` from a loaded certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertificateHashCheck {
    /// The stored hash matches the recomputed one.
    Match,
    /// The certificate stores no hash (pre-P5-A certificates).
    Absent,
    /// The stored hash disagrees with the recomputed one. `comparable` is
    /// false when the certificate was written by a different mumei version,
    /// whose serialization may legitimately differ from this build's.
    Mismatch {
        stored: String,
        recomputed: String,
        generator_version: String,
        comparable: bool,
    },
}

/// Re-derives `certificate_hash` and compares it against the stored value, so
/// that hand-edited certificates are detected instead of being echoed back.
pub fn check_certificate_hash(cert: &ProofCertificate) -> CertificateHashCheck {
    if cert.certificate_hash.is_empty() {
        return CertificateHashCheck::Absent;
    }
    let recomputed = compute_certificate_hash(cert);
    if recomputed == cert.certificate_hash {
        return CertificateHashCheck::Match;
    }
    CertificateHashCheck::Mismatch {
        stored: cert.certificate_hash.clone(),
        recomputed,
        generator_version: cert.mumei_version.clone(),
        comparable: cert.mumei_version == env!("CARGO_PKG_VERSION"),
    }
}

pub fn refresh_certificate_integrity(cert: &mut ProofCertificate) {
    cert.all_verified = cert.atoms.iter().all(|ac| {
        (ac.status == status::TRUSTED
            || (ac.status == status::VERIFIED
                && (ac.z3_check_result == status::Z3_UNSAT
                    || (ac.z3_check_result == status::Z3_LEAN_VERIFIED
                        && lean_certificate_metadata_is_current(ac)))))
            && ac
                .spec_validation_result
                .as_ref()
                .map(|validation| validation.is_satisfiable)
                .unwrap_or(true)
    });
    cert.certificate_hash = String::new();
    cert.certificate_hash = compute_certificate_hash(cert);
}

pub(crate) fn parse_unsat_core_labels(z3_result: &str) -> Option<Vec<String>> {
    let (_, labels) = z3_result.split_once("unsat_core=")?;
    let labels = labels.trim();
    let labels = labels
        .strip_prefix('[')
        .and_then(|labels| labels.split_once(']').map(|(labels, _)| labels))
        .unwrap_or(labels);
    let labels = labels
        .split(',')
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(|label| label.trim_matches('"').trim_matches('\'').to_string())
        .collect::<Vec<_>>();
    Some(labels)
}

/// Verify a proof certificate against the current source file.
/// Returns a list of (atom_name, status) where status is:
/// - "proven" if content_hash matches and z3_check_result was "unsat", or
///   `"lean_verified"` when `allow_lean_verified` is enabled.
/// - "trusted" if content_hash matches and status is `TRUSTED`.
/// - "changed" if content_hash differs (re-verification needed). The hash is
///   recomputed with the algorithm the certificate's `version` declares
///   (`"1.0"` legacy name/requires/ensures/body, `"1.1"` full signature and
///   spec metadata), so older certificates stay verifiable until regenerated.
///   A `version` this build does not know marks every atom "changed".
/// - "unproven" if the matching entry does not establish the contract.
///
/// `allow_lean_verified` controls how `z3_check_result == "lean_verified"`
/// values are treated. mumei-lean (the external Lean 4 proof backend) emits
/// `"lean_verified"` for atoms it has discharged itself (Z3 returned
/// `unknown`, but a Lean tactic proof completed). For backwards
/// compatibility the default is `false`, which treats `"lean_verified"` as
/// `"unproven"`. Callers that have explicitly opted in to the cross-project
/// Proof Certificate Chain (e.g. via the `--allow-lean-verified` CLI flag)
/// should pass `true` to recognise those atoms as `"proven"`.
pub fn verify_certificate(
    cert: &ProofCertificate,
    atoms: &[&crate::parser::Atom],
    allow_lean_verified: bool,
) -> Vec<(String, String)> {
    verify_certificate_in_env(cert, atoms, allow_lean_verified, None)
        .into_iter()
        .map(|check| (check.name, check.status))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateAtomCheck {
    pub name: String,
    pub status: String,
    pub changed_dependencies: Vec<String>,
    pub unchecked_dependencies: Vec<String>,
}

pub fn verify_certificate_in_env(
    cert: &ProofCertificate,
    atoms: &[&crate::parser::Atom],
    allow_lean_verified: bool,
    env: Option<&ModuleEnv>,
) -> Vec<CertificateAtomCheck> {
    let mut atoms_by_name = HashMap::with_capacity(atoms.len());
    let current_hashes: HashMap<String, Option<String>> = atoms
        .iter()
        .map(|atom| {
            atoms_by_name.insert(atom.name.clone(), *atom);
            (
                atom.name.clone(),
                compute_atom_content_hash_for_version(&cert.version, atom),
            )
        })
        .collect();

    cert.atoms
        .iter()
        .map(|ac| {
            let mut status = if let Some(current_hash) = current_hashes.get(&ac.name) {
                if current_hash.as_deref() != Some(ac.content_hash.as_str()) {
                    status::CERTIFICATE_CHANGED.to_string()
                } else if ac.status == status::TRUSTED {
                    status::CERTIFICATE_TRUSTED.to_string()
                } else if ac.z3_check_result == status::Z3_UNSAT {
                    status::CERTIFICATE_PROVEN.to_string()
                } else if allow_lean_verified && ac.z3_check_result == status::Z3_LEAN_VERIFIED {
                    if !lean_translator_metadata_is_current(ac) {
                        status::CERTIFICATE_STALE_TRANSLATOR.to_string()
                    } else if matches!(
                        lean_axiom_audit(ac),
                        LeanAxiomAudit::Rejected { .. } | LeanAxiomAudit::Error
                    ) {
                        status::CERTIFICATE_AXIOM_REJECTED.to_string()
                    } else {
                        status::CERTIFICATE_PROVEN.to_string()
                    }
                } else if allow_lean_verified
                    && matches!(
                        lean_axiom_audit(ac),
                        LeanAxiomAudit::Rejected { .. } | LeanAxiomAudit::Error
                    )
                {
                    status::CERTIFICATE_AXIOM_REJECTED.to_string()
                } else {
                    status::CERTIFICATE_UNPROVEN.to_string()
                }
            } else {
                status::CERTIFICATE_MISSING.to_string()
            };
            let mut changed_dependencies = Vec::new();
            let mut unchecked_dependencies = Vec::new();
            if status == status::CERTIFICATE_PROVEN {
                if let Some(env) = env {
                    if let Some(expected) = &ac.dependency_hashes {
                        if let Some(atom) = atoms_by_name.get(&ac.name) {
                            let mut current = crate::resolver::compute_dependency_hashes(atom, env);
                            if expected
                                .keys()
                                .any(|key| key.starts_with("atom:") && !current.contains_key(key))
                            {
                                for (key, hash) in
                                    crate::resolver::compute_legacy_dependency_hashes(atom, env)
                                {
                                    current.entry(key).or_insert(hash);
                                }
                            }
                            for key in expected.keys() {
                                if !current.contains_key(key) {
                                    if let Some(name) = key.strip_prefix("resource:") {
                                        if let Some(hash) =
                                            crate::resolver::resource_dependency_hash(name, env)
                                        {
                                            current.insert(key.clone(), hash);
                                        }
                                    }
                                }
                            }
                            for (key, hash) in expected {
                                match current.get(key) {
                                    Some(current_hash) if current_hash != hash => {
                                        changed_dependencies.push(key.clone())
                                    }
                                    Some(_) => {}
                                    None => unchecked_dependencies.push(key.clone()),
                                }
                            }
                            unchecked_dependencies.extend(
                                current
                                    .keys()
                                    .filter(|key| {
                                        (key.starts_with("atom_ref:")
                                            || key.starts_with("effect:")
                                            || key.starts_with("enum:")
                                            || key.starts_with("resource:")
                                            || key.starts_with("struct:")
                                            || key.starts_with("type:"))
                                            && !expected.contains_key(*key)
                                    })
                                    .cloned(),
                            );
                        } else {
                            unchecked_dependencies.push(format!("atom:{}", ac.name));
                        }
                    } else {
                        unchecked_dependencies.push("dependency_hashes".to_string());
                    }
                    if !changed_dependencies.is_empty() {
                        status = status::CERTIFICATE_DEPENDENCY_CHANGED.to_string();
                    } else if !unchecked_dependencies.is_empty() {
                        status = status::CERTIFICATE_DEPENDENCY_UNCHECKED.to_string();
                    }
                }
            }
            CertificateAtomCheck {
                name: ac.name.clone(),
                status,
                changed_dependencies,
                unchecked_dependencies,
            }
        })
        .collect()
}

pub(crate) fn manual_lemma_reason_for_atom(
    atom: &crate::parser::Atom,
    logic_fragment_tags: &[String],
) -> Option<String> {
    if atom.body_expr.contains("match ")
        || logic_fragment_tags
            .iter()
            .any(|tag| tag == "inductive_data_type")
    {
        Some("inductive_or_pattern_translation_requires_manual_lemma".to_string())
    } else if verification::fragment::text_has_regex_semantics(&atom.requires)
        || verification::fragment::text_has_regex_semantics(&atom.ensures)
    {
        // P10-B: `matches`/`match_regex`/`re_match` calls whose pattern
        // compiles to Z3 RegLan are decided by Z3 directly and no longer
        // require a manual Lean lemma; the tag only survives for regex
        // constructs outside the decidable fragment.
        Some("regex_semantics_require_manual_lemma".to_string())
    } else {
        None
    }
}

/// Whether a `lean_verified` entry is backed by a Lean result this build
/// accepts: current translator/bridge identifiers on the atom and a verified
/// result record with a theorem name and the same identifiers. This is the
/// predicate behind `verify_certificate`'s `proven` vs `stale_translator`.
pub fn lean_certificate_metadata_is_current(atom: &AtomCertificate) -> bool {
    lean_translator_metadata_is_current(atom)
        && matches!(
            lean_axiom_audit(atom),
            LeanAxiomAudit::Passed { .. } | LeanAxiomAudit::Unaudited
        )
}

pub fn lean_translator_metadata_is_current(atom: &AtomCertificate) -> bool {
    if atom.translator_version != verification::LEAN_TRANSLATOR_VERSION
        || atom.bridge_lemma_hash != verification::LEAN_BRIDGE_LEMMA_HASH
    {
        return false;
    }
    let Some(metadata) = lean_result_metadata(atom) else {
        return false;
    };
    lean_result_metadata_is_current(metadata)
}

fn lean_result_metadata_is_current(metadata: &LeanResultMetadata) -> bool {
    metadata.status == status::LEAN_STATUS_VERIFIED
        && !metadata.theorem_name.is_empty()
        && lean_result_translator_is_current(metadata)
}

pub(crate) fn lean_result_translator_is_current(metadata: &LeanResultMetadata) -> bool {
    metadata.translator_version == verification::LEAN_TRANSLATOR_VERSION
        && metadata.bridge_lemma_hash == verification::LEAN_BRIDGE_LEMMA_HASH
}

pub(crate) fn lean_dual_check_audit_passed(metadata: &LeanResultMetadata) -> bool {
    metadata.axiom_audit.as_deref() == Some("passed")
        && matches!(
            lean_axiom_audit_for_metadata(metadata),
            LeanAxiomAudit::Passed { .. }
        )
}

pub fn lean_dual_check_status(atom: &AtomCertificate) -> LeanDualCheck {
    let Some(metadata) = atom.lean_dual_check.as_ref() else {
        return LeanDualCheck::Absent;
    };
    if matches!(
        metadata.outcome,
        Some(SecondCheckerOutcome::Refuted | SecondCheckerOutcome::Nondecision)
    ) || metadata.status != status::LEAN_STATUS_VERIFIED
        || metadata.theorem_name.is_empty()
    {
        return LeanDualCheck::NotVerified;
    }
    if !lean_result_metadata_is_current(metadata)
        || match &metadata.obligation_binding {
            Some(binding) => !binding.matches(atom),
            None => metadata.outcome == Some(SecondCheckerOutcome::Discharged),
        }
    {
        return LeanDualCheck::Stale;
    }
    if lean_dual_check_audit_passed(metadata) {
        LeanDualCheck::Passed
    } else {
        LeanDualCheck::AxiomRejected
    }
}

/// Validate that an atom certificate matches the expected Lean translator bridge.
pub fn validate_translator_version(
    cert: &AtomCertificate,
    expected_version: &str,
    expected_hash: &str,
) -> Result<(), String> {
    let mut issues = Vec::new();
    if cert.translator_version != expected_version {
        issues.push(format!(
            "translator_version '{}' does not match expected '{}'",
            cert.translator_version, expected_version
        ));
    }
    if cert.bridge_lemma_hash != expected_hash {
        issues.push(format!(
            "bridge_lemma_hash '{}' does not match expected '{}'",
            cert.bridge_lemma_hash, expected_hash
        ));
    }

    if let Some(metadata) = cert
        .lean_result_metadata
        .as_ref()
        .or(cert.lean_metadata.as_ref())
    {
        if metadata.translator_version != expected_version {
            issues.push(format!(
                "lean_metadata.translator_version '{}' does not match expected '{}'",
                metadata.translator_version, expected_version
            ));
        }
        if metadata.bridge_lemma_hash != expected_hash {
            issues.push(format!(
                "lean_metadata.bridge_lemma_hash '{}' does not match expected '{}'",
                metadata.bridge_lemma_hash, expected_hash
            ));
        }
    }

    if issues.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "atom '{}': Lean translator metadata validation failed: {}",
            cert.name,
            issues.join("; ")
        ))
    }
}

/// Validate that an atom certificate matches the expected Lean translator bridge
/// and carries semantic-gap lowering metadata required by its logic fragment.
pub fn validate_translator_version_with_semantics(
    cert: &AtomCertificate,
    expected_version: &str,
    expected_hash: &str,
    required_lowering_rules: &[String],
) -> Result<(), String> {
    let mut issues = Vec::new();
    if let Err(err) = validate_translator_version(cert, expected_version, expected_hash) {
        issues.push(err);
    }

    let missing_rules: Vec<&String> = required_lowering_rules
        .iter()
        .filter(|rule| !cert.translator_ir.lowering_rules.contains(*rule))
        .collect();
    if !missing_rules.is_empty() {
        issues.push(format!(
            "missing required lowering rules: {}",
            missing_rules
                .iter()
                .map(|rule| rule.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    if issues.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "atom '{}': Lean translator metadata validation failed: {}",
            cert.name,
            issues.join("; ")
        ))
    }
}

/// Get required TranslatorIR lowering rules from logic-fragment tags.
pub fn get_required_lowering_rules(logic_fragment_tags: &[String]) -> Vec<String> {
    let mut rules = vec![
        "type_system_mapping".to_string(),
        "contract_lowering".to_string(),
    ];

    for tag in logic_fragment_tags {
        match tag.as_str() {
            "array_operations" | "array_without_bounds" => {
                rules.push("array_bounds_bridge".to_string());
            }
            "string_operations" => {
                rules.push("string_regex_bridge".to_string());
            }
            "integer_arithmetic" | "nonlinear_arithmetic" => {
                rules.push("integer_overflow_bridge".to_string());
            }
            "quantifiers" | "quantifier_alternation" | "trigger_sensitive_quantifier" => {
                rules.push("refinement_predicate_lowering".to_string());
            }
            "finite_field" => {
                rules.push("finite_field_lowering".to_string());
                rules.push("mathlib4_bridge".to_string());
            }
            "group_theory" => {
                rules.push("group_theory_lowering".to_string());
                rules.push("mathlib4_bridge".to_string());
            }
            _ => {}
        }
    }

    rules.sort();
    rules.dedup();
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{self, Item};
    use std::collections::BTreeSet;

    #[test]
    fn expected_resource_keys_are_resolved_from_the_environment() {
        let mut atom = parser::parse_module(
            "atom c_fn() -> i64\n\
             requires: true;\n\
             ensures: true;\n\
             body: 0;",
        )
        .into_iter()
        .find_map(|item| match item {
            Item::Atom(atom) => Some(atom),
            _ => None,
        })
        .expect("parse C atom");
        atom.spec_metadata
            .insert("source_file".to_string(), "/c.mm".to_string());

        let resource = parser::parse_module(
            "resource counter { value: i64 } priority: 1 mode: exclusive invariant: counter.value >= 0;",
        )
        .into_iter()
        .find_map(|item| match item {
            Item::ResourceDef(resource) => Some(resource),
            _ => None,
        })
        .expect("parse B resource");
        let mut env = ModuleEnv::default();
        env.register_resource_with_origin(&resource, Some("/b.mm"));
        env.import_closure
            .insert("/c.mm".to_string(), BTreeSet::new());

        let resource_hash =
            crate::resolver::resource_dependency_hash("counter", &env).expect("resource hash");
        let content_hash = compute_atom_content_hash_for_version(
            super::super::generation::CERTIFICATE_VERSION,
            &atom,
        )
        .expect("current atom hash");
        let certificate = |hash: &str| {
            serde_json::from_value(serde_json::json!({
                "version": super::super::generation::CERTIFICATE_VERSION,
                "timestamp": "",
                "z3_version": "",
                "file": "/c.mm",
                "atoms": [{
                    "name": "c_fn",
                    "z3_check_result": "unsat",
                    "content_hash": content_hash,
                    "status": "verified",
                    "dependency_hashes": {
                        "resource:counter": hash
                    }
                }]
            }))
            .expect("deserialize certificate")
        };

        let matching = certificate(&resource_hash);
        let matching_check = verify_certificate_in_env(&matching, &[&atom], false, Some(&env));
        assert_eq!(matching_check[0].status, status::CERTIFICATE_PROVEN);

        let changed = certificate("changed-resource-hash");
        let changed_check = verify_certificate_in_env(&changed, &[&atom], false, Some(&env));
        assert_eq!(
            changed_check[0].status,
            status::CERTIFICATE_DEPENDENCY_CHANGED
        );
        assert_eq!(
            changed_check[0].changed_dependencies,
            vec!["resource:counter".to_string()]
        );

        let missing: ProofCertificate = serde_json::from_value(serde_json::json!({
            "version": super::super::generation::CERTIFICATE_VERSION,
            "timestamp": "",
            "z3_version": "",
            "file": "/c.mm",
            "atoms": [{
                "name": "c_fn",
                "z3_check_result": "unsat",
                "content_hash": content_hash,
                "status": "verified",
                "dependency_hashes": {
                    "resource:missing": "expected-hash"
                }
            }]
        }))
        .expect("deserialize certificate with unknown resource");
        let missing_check = verify_certificate_in_env(&missing, &[&atom], false, Some(&env));
        assert_eq!(
            missing_check[0].status,
            status::CERTIFICATE_DEPENDENCY_UNCHECKED
        );
        assert_eq!(
            missing_check[0].unchecked_dependencies,
            vec!["resource:missing".to_string()]
        );
    }
}

pub fn validate_certificate_translator_versions(cert: &ProofCertificate) -> Result<(), String> {
    let issues: Vec<String> = cert
        .atoms
        .iter()
        .filter_map(|atom| {
            validate_translator_version(
                atom,
                verification::LEAN_TRANSLATOR_VERSION,
                verification::LEAN_BRIDGE_LEMMA_HASH,
            )
            .err()
        })
        .collect();

    if issues.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Lean translator metadata validation failed: {}",
            issues.join("; ")
        ))
    }
}
