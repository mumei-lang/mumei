use super::models::{EscalationBundle, HumanReviewQueue, ProofBundle, ProofCertificate};
use super::validation::{
    check_certificate_hash, validate_certificate_translator_versions, CertificateHashCheck,
};
use serde_json::Value;
use std::path::Path;

fn parse_error(path: &Path, artifact: &str, error: &serde_json::Error) -> String {
    // serde data errors can quote the offending input. Certificates are local
    // trust-boundary artifacts, so report position without echoing content.
    format!(
        "Failed to parse {artifact} {}: invalid JSON or schema at line {}, column {}",
        path.display(),
        error.line(),
        error.column()
    )
}

pub(crate) fn load_certificate_unvalidated(path: &Path) -> Result<ProofCertificate, String> {
    let contents = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    serde_json::from_str(&contents).map_err(|e| parse_error(path, "certificate", &e))
}

/// Load a proof certificate from a JSON file.
pub fn load_certificate(path: &Path) -> Result<ProofCertificate, String> {
    let cert = load_certificate_unvalidated(path)?;
    validate_loaded_certificate(path, &cert)?;
    Ok(cert)
}

/// Parse and validate proof-certificate bytes using the normal loader checks.
pub fn load_certificate_from_bytes(
    path: &Path,
    contents: &[u8],
) -> Result<ProofCertificate, String> {
    let cert =
        serde_json::from_slice(contents).map_err(|e| parse_error(path, "certificate", &e))?;
    validate_loaded_certificate(path, &cert)?;
    Ok(cert)
}

fn validate_loaded_certificate(path: &Path, cert: &ProofCertificate) -> Result<(), String> {
    validate_certificate_translator_versions(cert)
        .map_err(|e| format!("Failed to validate {}: {}", path.display(), e))?;
    super::validate_current_evidence_generation(cert)
        .map_err(|e| format!("Failed to validate {}: {}", path.display(), e))
}

/// Save a proof certificate to a JSON file.
pub fn save_certificate(cert: &ProofCertificate, path: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(cert)
        .map_err(|e| format!("Failed to serialize certificate: {}", e))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

pub fn save_escalation_bundle(bundle: &EscalationBundle, path: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(bundle)
        .map_err(|e| format!("Failed to serialize escalation bundle: {}", e))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

fn certificate_identity(cert: &ProofCertificate) -> Result<Value, String> {
    if !matches!(check_certificate_hash(cert), CertificateHashCheck::Match) {
        return Err("certificate integrity mismatch".into());
    }
    let mut cert = cert.clone();
    cert.timestamp.clear();
    cert.certificate_hash.clear();
    for atom in &mut cert.atoms {
        if let Some(process) = &mut atom.solver_process_metadata {
            process.process_start_time.clear();
            process.process_end_time.clear();
        }
        if let Some(validation) = &mut atom.counterexample_validation {
            validation.validated_at.clear();
        }
    }
    serde_json::to_value(cert).map_err(|_| "cannot normalize certificate".into())
}

/// Compare a complete loaded certificate to an independently generated reference.
/// This is a regeneration check, not an alternative to source verification.
pub fn compare_loaded_certificate(path: &Path, fresh: &ProofCertificate) -> Result<(), String> {
    let loaded = load_regenerated_identity(path, "certificate")?;
    validate_loaded_certificate(path, &loaded)?;
    if certificate_identity(&loaded)? != certificate_identity(fresh)? {
        return Err("certificate evidence identity mismatch".into());
    }
    Ok(())
}

fn escalation_identity(bundle: &EscalationBundle) -> Result<Value, String> {
    let mut bundle = bundle.clone();
    bundle.timestamp.clear();
    serde_json::to_value(bundle).map_err(|_| "cannot normalize escalation bundle".into())
}

/// Compare the entire candidate set, obligations, translation inputs and summary.
pub fn compare_loaded_escalation_bundle(
    path: &Path,
    fresh: &EscalationBundle,
) -> Result<(), String> {
    let loaded = load_regenerated_identity(path, "escalation bundle")?;
    if escalation_identity(&loaded)? != escalation_identity(fresh)? {
        return Err("escalation bundle evidence identity mismatch".into());
    }
    Ok(())
}

fn load_regenerated_identity<T: serde::de::DeserializeOwned + serde::Serialize>(
    path: &Path,
    artifact: &str,
) -> Result<T, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("Failed to read {artifact} {}: {e}", path.display()))?;
    crate::strict_json::decode_generated(&bytes)
        .map_err(|_| format!("invalid {artifact} identity representation"))
}

pub fn save_human_review_queue(queue: &HumanReviewQueue, path: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(queue)
        .map_err(|e| format!("Failed to serialize human review queue: {}", e))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

/// Load a proof bundle JSON produced by `bundle_std_certs.py`.
pub fn load_bundle(path: &Path) -> Result<ProofBundle, String> {
    let contents = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read bundle {}: {}", path.display(), e))?;
    serde_json::from_str(&contents).map_err(|e| parse_error(path, "bundle", &e))
}

/// Derive the canonical bundle module key from a source file path.
///
/// Looks for the last `std/` segment in the path and returns
/// `std/<rest-without-extension>`. Returns `None` if the path does not
/// contain a `std/` segment — the bundle only carries `std/` modules.
pub fn module_key_from_source(source_file: &Path) -> Option<String> {
    let mut segments: Vec<&str> = Vec::new();
    let mut seen_std = false;
    for comp in source_file.components() {
        if let std::path::Component::Normal(os_str) = comp {
            let s = os_str.to_str()?;
            if !seen_std {
                if s == "std" {
                    seen_std = true;
                    segments.push("std");
                }
            } else {
                segments.push(s);
            }
        }
    }
    if !seen_std || segments.len() < 2 {
        return None;
    }
    // Strip the .mm extension on the final segment.
    let last = segments.last_mut()?;
    if let Some(stem) = last.strip_suffix(".mm") {
        *last = stem;
    }
    Some(segments.join("/"))
}

/// Look up a certificate for `source_file` in the bundle. The lookup
/// is keyed by [`module_key_from_source`].
pub fn lookup_bundle_certificate<'a>(
    bundle: &'a ProofBundle,
    source_file: &Path,
) -> Option<&'a ProofCertificate> {
    let key = module_key_from_source(source_file)?;
    bundle.modules.get(&key)
}
