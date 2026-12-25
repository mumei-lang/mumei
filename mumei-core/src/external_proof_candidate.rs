//! Non-promoting diagnostic for an external proof candidate bundle.
//!
//! The diagnostic compares a candidate's bytes with the obligation that Core
//! derives from the current source. It deliberately returns only a serializable
//! report: no `AcceptancePermit`, certificate, Evidence, cache entry, trust entry
//! or grade can be built from it.

use crate::correspondence_export::{
    self, CorrespondenceBundle, CONTRACT_MEMBER, CONTRACT_SCHEMA, MANIFEST_MEMBER, MANIFEST_SCHEMA,
    MAX_CONTRACT_BYTES, MAX_MANIFEST_BYTES, MAX_SOLVER_INPUT_BYTES, MAX_SOURCE_BYTES, PROFILE,
    SOLVER_INPUT_MEMBER, SOURCE_MEMBER,
};
use crate::strict_json;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const DIAGNOSTIC_SCHEMA: &str = "mumei.external-proof-candidate-diagnostic/v1";

/// The closed member set of a candidate directory with each member's byte limit.
pub const MEMBERS: [(&str, usize); 4] = [
    (MANIFEST_MEMBER, MAX_MANIFEST_BYTES),
    (SOURCE_MEMBER, MAX_SOURCE_BYTES),
    (CONTRACT_MEMBER, MAX_CONTRACT_BYTES),
    (SOLVER_INPUT_MEMBER, MAX_SOLVER_INPUT_BYTES),
];

const PROMOTION_REQUIREMENTS_NOT_ESTABLISHED: &[&str] = &[
    "independent_correspondence_validation",
    "proof_artifact_recheck",
    "consumer_evidence_acceptance",
    "backend_adoption_review",
    "per_invocation_opt_in",
    "core_typed_acceptance",
];

const OBLIGATIONS_NOT_COVERED: &[&str] = &[
    "specification_validation",
    "specification_coverage",
    "vacuity",
    "effects",
    "termination",
    "native_obligations",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every byte and identity check matched; the obligation itself stays open.
    IdentityMatched,
    NotMatched,
    CurrentSourceUnsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Matched,
    Mismatched,
    NotEvaluated,
}

impl CheckStatus {
    fn from_match(matched: bool) -> Self {
        if matched {
            Self::Matched
        } else {
            Self::Mismatched
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Matched => "matched",
            Self::Mismatched => "mismatched",
            Self::NotEvaluated => "not_evaluated",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Checks {
    pub manifest_representation: CheckStatus,
    pub contract_representation: CheckStatus,
    pub manifest_member_digests: CheckStatus,
    pub source_bytes: CheckStatus,
    pub atom_identity: CheckStatus,
    pub specification_identity: CheckStatus,
    pub implementation_identity: CheckStatus,
    pub obligation_identity: CheckStatus,
    pub contract_content: CheckStatus,
    pub solver_input_bytes: CheckStatus,
    pub manifest_content: CheckStatus,
}

impl Checks {
    pub fn entries(&self) -> [(&'static str, CheckStatus); 11] {
        [
            ("manifest_representation", self.manifest_representation),
            ("contract_representation", self.contract_representation),
            ("manifest_member_digests", self.manifest_member_digests),
            ("source_bytes", self.source_bytes),
            ("atom_identity", self.atom_identity),
            ("specification_identity", self.specification_identity),
            ("implementation_identity", self.implementation_identity),
            ("obligation_identity", self.obligation_identity),
            ("contract_content", self.contract_content),
            ("solver_input_bytes", self.solver_input_bytes),
            ("manifest_content", self.manifest_content),
        ]
    }

    fn all_matched(&self) -> bool {
        self.entries()
            .iter()
            .all(|(_, status)| *status == CheckStatus::Matched)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateDigests {
    pub manifest_sha256: String,
    pub source_sha256: String,
    pub semantic_contract_sha256: String,
    pub solver_input_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CurrentObligation {
    pub kind: &'static str,
    pub source_sha256: String,
    pub specification_sha256: String,
    pub implementation_sha256: String,
    pub solver_input_sha256: String,
    pub closure: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Coverage {
    /// Absent when the current source is outside the profile; never read as
    /// "nothing left to prove".
    pub current_obligation: Option<CurrentObligation>,
    pub obligations_not_covered: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorityEffect {
    pub verdict: &'static str,
    pub proof_certificate: &'static str,
    pub claim_book: &'static str,
    pub trust_inventory: &'static str,
    pub proof_reuse: &'static str,
    pub seal_grade: &'static str,
    pub default_routing: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateDiagnostic {
    pub schema_version: &'static str,
    pub profile: &'static str,
    pub outcome: Outcome,
    pub promotion: &'static str,
    pub checks: Checks,
    pub candidate: CandidateDigests,
    pub coverage: Coverage,
    pub promotion_requirements_not_established: &'static [&'static str],
    pub authority_effect: AuthorityEffect,
}

/// Compare one candidate with the obligation re-derived from `current_source`.
///
/// Values declared by the candidate are only ever compared; they never select a
/// profile, a source, an obligation or an expected digest.
pub fn diagnose(current_source: &[u8], candidate: &CorrespondenceBundle) -> CandidateDiagnostic {
    let manifest = strict_document(&candidate.manifest, MAX_MANIFEST_BYTES);
    let contract = strict_document(&candidate.semantic_contract, MAX_CONTRACT_BYTES);
    let digests = CandidateDigests {
        manifest_sha256: digest(&candidate.manifest),
        source_sha256: digest(&candidate.source),
        semantic_contract_sha256: digest(&candidate.semantic_contract),
        solver_input_sha256: digest(&candidate.solver_input),
    };
    let current = std::str::from_utf8(current_source)
        .ok()
        .and_then(|source| correspondence_export::export_source(source).ok())
        .and_then(Current::new);

    let expected = current.as_ref();
    let contract_field = |key: &str| {
        compare(
            contract.as_ref().map(|value| value.get(key)),
            expected.map(|current| current.contract.get(key)),
        )
    };
    let checks = Checks {
        manifest_representation: CheckStatus::from_match(declares(
            manifest.as_ref(),
            MANIFEST_SCHEMA,
            "source_profile",
        )),
        contract_representation: CheckStatus::from_match(declares(
            contract.as_ref(),
            CONTRACT_SCHEMA,
            "profile",
        )),
        manifest_member_digests: manifest
            .as_ref()
            .map_or(CheckStatus::NotEvaluated, |manifest| {
                CheckStatus::from_match(
                    [
                        ("source", &candidate.source),
                        ("semantic_contract", &candidate.semantic_contract),
                        ("solver_input", &candidate.solver_input),
                    ]
                    .into_iter()
                    .all(|(key, bytes)| {
                        manifest.get(key)
                            == Some(&serde_json::json!({
                                "sha256": digest(bytes),
                                "size_bytes": bytes.len(),
                            }))
                    }),
                )
            }),
        source_bytes: compare(
            Some(Some(candidate.source.as_slice())),
            expected.map(|_| Some(current_source)),
        ),
        atom_identity: contract_field("atom"),
        specification_identity: contract_field("specification_sha256"),
        implementation_identity: contract_field("implementation_sha256"),
        obligation_identity: contract_field("obligation_id"),
        contract_content: compare(
            contract.as_ref().map(Some),
            expected.map(|current| Some(&current.contract)),
        ),
        solver_input_bytes: compare(
            Some(Some(candidate.solver_input.as_slice())),
            expected.map(|current| Some(current.bundle.solver_input.as_slice())),
        ),
        // The contract digest is excluded because JSON key order is producer
        // detail; `manifest_member_digests` binds it to the candidate's bytes.
        manifest_content: compare(
            manifest.as_ref().map(|value| Some(without_contract(value))),
            expected.map(|current| Some(without_contract(&current.manifest))),
        ),
    };
    let outcome = if current.is_none() {
        Outcome::CurrentSourceUnsupported
    } else if checks.all_matched() {
        Outcome::IdentityMatched
    } else {
        Outcome::NotMatched
    };

    CandidateDiagnostic {
        schema_version: DIAGNOSTIC_SCHEMA,
        profile: PROFILE,
        outcome,
        promotion: "not_eligible",
        checks,
        candidate: digests,
        coverage: Coverage {
            current_obligation: current.map(|current| CurrentObligation {
                kind: "postcondition",
                source_sha256: digest(current_source),
                specification_sha256: current.specification_sha256,
                implementation_sha256: current.implementation_sha256,
                solver_input_sha256: digest(&current.bundle.solver_input),
                closure: "not_established",
            }),
            obligations_not_covered: OBLIGATIONS_NOT_COVERED,
        },
        promotion_requirements_not_established: PROMOTION_REQUIREMENTS_NOT_ESTABLISHED,
        authority_effect: AuthorityEffect {
            verdict: "unchanged",
            proof_certificate: "unchanged",
            claim_book: "unchanged",
            trust_inventory: "unchanged",
            proof_reuse: "unchanged",
            seal_grade: "unchanged",
            default_routing: "unchanged",
        },
    }
}

struct Current {
    bundle: CorrespondenceBundle,
    manifest: Value,
    contract: Value,
    specification_sha256: String,
    implementation_sha256: String,
}

impl Current {
    fn new(bundle: CorrespondenceBundle) -> Option<Self> {
        let manifest: Value = serde_json::from_slice(&bundle.manifest).ok()?;
        let contract: Value = serde_json::from_slice(&bundle.semantic_contract).ok()?;
        let field = |key: &str| contract.get(key)?.as_str().map(str::to_owned);
        Some(Self {
            specification_sha256: field("specification_sha256")?,
            implementation_sha256: field("implementation_sha256")?,
            bundle,
            manifest,
            contract,
        })
    }
}

/// `None` on either side means the side could not be interpreted at all; an
/// inner `None` is a missing field and never matches.
fn compare<T: PartialEq>(candidate: Option<Option<T>>, current: Option<Option<T>>) -> CheckStatus {
    match (candidate, current) {
        (Some(candidate), Some(current)) => {
            CheckStatus::from_match(candidate.is_some() && candidate == current)
        }
        _ => CheckStatus::NotEvaluated,
    }
}

fn strict_document(bytes: &[u8], limit: usize) -> Option<Value> {
    if bytes.len() > limit {
        return None;
    }
    // The strict pass rejects duplicate keys, which `Value` would silently merge.
    let strict = strict_json::parse(bytes).ok()?;
    strict_json::object(&strict).ok()?;
    serde_json::from_slice(bytes).ok()
}

fn declares(document: Option<&Value>, schema: &str, profile_key: &str) -> bool {
    document.is_some_and(|value| {
        value.get("schema_version").and_then(Value::as_str) == Some(schema)
            && value.get(profile_key).and_then(Value::as_str) == Some(PROFILE)
    })
}

fn without_contract(manifest: &Value) -> Value {
    let mut manifest = manifest.clone();
    if let Some(object) = manifest.as_object_mut() {
        object.remove("semantic_contract");
    }
    manifest
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::correspondence_export::export_source;

    const SOURCE: &str = "atom clamp(x: i64) -> i64\nrequires: true;\nensures: result >= 0;\nbody: { if x < 0 { 0 } else { x } };\n";

    fn json(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap()
    }

    /// Re-point the manifest at the mutated members, as a hostile producer would.
    fn rebind(bundle: &mut CorrespondenceBundle) {
        let mut manifest = json(&bundle.manifest);
        for (key, bytes) in [
            ("source", &bundle.source),
            ("semantic_contract", &bundle.semantic_contract),
            ("solver_input", &bundle.solver_input),
        ] {
            manifest[key] = serde_json::json!({
                "sha256": digest(bytes),
                "size_bytes": bytes.len(),
            });
        }
        bundle.manifest = serde_json::to_vec(&manifest).unwrap();
    }

    fn edit_contract(bundle: &mut CorrespondenceBundle, edit: impl FnOnce(&mut Value)) {
        let mut contract = json(&bundle.semantic_contract);
        edit(&mut contract);
        bundle.semantic_contract = serde_json::to_vec(&contract).unwrap();
        rebind(bundle);
    }

    fn mismatched(diagnostic: &CandidateDiagnostic) -> Vec<&'static str> {
        diagnostic
            .checks
            .entries()
            .into_iter()
            .filter(|(_, status)| *status == CheckStatus::Mismatched)
            .map(|(name, _)| name)
            .collect()
    }

    fn assert_non_promoting(diagnostic: &CandidateDiagnostic) {
        assert_eq!(diagnostic.promotion, "not_eligible");
        assert_eq!(
            diagnostic.promotion_requirements_not_established,
            PROMOTION_REQUIREMENTS_NOT_ESTABLISHED
        );
        assert_eq!(
            diagnostic.coverage.obligations_not_covered,
            OBLIGATIONS_NOT_COVERED
        );
        if let Some(obligation) = &diagnostic.coverage.current_obligation {
            assert_eq!(obligation.closure, "not_established");
        }
        let effect = serde_json::to_value(&diagnostic.authority_effect).unwrap();
        assert!(effect
            .as_object()
            .unwrap()
            .values()
            .all(|value| value == "unchanged"));
    }

    #[test]
    fn matching_candidate_stays_open_and_non_promoting() {
        let diagnostic = diagnose(SOURCE.as_bytes(), &export_source(SOURCE).unwrap());
        assert_eq!(diagnostic.outcome, Outcome::IdentityMatched);
        assert!(mismatched(&diagnostic).is_empty());
        assert_non_promoting(&diagnostic);
        assert!(diagnostic.coverage.current_obligation.is_some());
    }

    #[test]
    fn a_false_postcondition_can_match_and_is_still_open() {
        let source = "atom f(x: i64) -> i64\nrequires: true;\nensures: result > x;\nbody: { x };\n";
        let diagnostic = diagnose(source.as_bytes(), &export_source(source).unwrap());
        assert_eq!(diagnostic.outcome, Outcome::IdentityMatched);
        assert_non_promoting(&diagnostic);
    }

    #[test]
    fn another_body_under_the_same_specification_is_not_the_current_obligation() {
        let other = SOURCE.replace("{ 0 }", "{ 1 }");
        let diagnostic = diagnose(SOURCE.as_bytes(), &export_source(&other).unwrap());
        assert_eq!(diagnostic.outcome, Outcome::NotMatched);
        assert_eq!(
            diagnostic.checks.obligation_identity,
            CheckStatus::Matched,
            "obligation_id carries no body identity"
        );
        assert_eq!(
            mismatched(&diagnostic),
            [
                "source_bytes",
                "implementation_identity",
                "contract_content",
                "solver_input_bytes",
                "manifest_content"
            ]
        );
        assert_non_promoting(&diagnostic);
    }

    #[test]
    fn other_atom_specification_or_layout_is_not_matched() {
        for (other, expected) in [
            (SOURCE.replace("clamp", "other"), "atom_identity"),
            (
                SOURCE.replace("result >= 0", "result > 0"),
                "specification_identity",
            ),
            (format!("{SOURCE}\n"), "source_bytes"),
            (format!("// note\n{SOURCE}"), "source_bytes"),
        ] {
            let diagnostic = diagnose(SOURCE.as_bytes(), &export_source(&other).unwrap());
            assert_eq!(diagnostic.outcome, Outcome::NotMatched, "{other}");
            assert!(mismatched(&diagnostic).contains(&expected), "{other}");
            assert_non_promoting(&diagnostic);
        }
    }

    #[test]
    fn rebound_solver_input_changes_are_rejected() {
        let original = export_source(SOURCE).unwrap();
        let text = String::from_utf8(original.solver_input.clone()).unwrap();
        for changed in [
            text.replace("bvslt", "bvult"),
            text.replace("BitVec 64", "BitVec 32"),
            text.replace("(not (bvsge", "((bvsge"),
            format!("{text}\n"),
            text.replace('\n', "\r\n"),
            String::new(),
        ] {
            let mut candidate = original.clone();
            candidate.solver_input = changed.into_bytes();
            let solver_digest = digest(&candidate.solver_input);
            edit_contract(&mut candidate, |contract| {
                contract["transformation"]["output_identity"] = solver_digest.into();
            });
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(diagnostic.outcome, Outcome::NotMatched);
            assert_eq!(
                mismatched(&diagnostic),
                ["contract_content", "solver_input_bytes", "manifest_content"]
            );
        }
    }

    #[test]
    fn unbound_member_changes_break_the_digest_chain() {
        for index in 0..3 {
            let mut candidate = export_source(SOURCE).unwrap();
            match index {
                0 => candidate.source.push(b' '),
                1 => candidate.semantic_contract.push(b' '),
                _ => candidate.solver_input.push(b' '),
            }
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(diagnostic.outcome, Outcome::NotMatched);
            assert!(mismatched(&diagnostic).contains(&"manifest_member_digests"));
        }
    }

    #[test]
    fn self_reported_success_and_unknown_fields_never_match() {
        for (key, value) in [
            ("verdict", "accepted"),
            ("status", "validated"),
            ("acceptance_path", "fresh_z3"),
            ("z3_check_result", "unsat"),
        ] {
            let mut candidate = export_source(SOURCE).unwrap();
            edit_contract(&mut candidate, |contract| contract[key] = value.into());
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(mismatched(&diagnostic), ["contract_content"], "{key}");
            assert_non_promoting(&diagnostic);

            let mut candidate = export_source(SOURCE).unwrap();
            let mut manifest = json(&candidate.manifest);
            manifest[key] = value.into();
            candidate.manifest = serde_json::to_vec(&manifest).unwrap();
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(mismatched(&diagnostic), ["manifest_content"], "{key}");
            assert_non_promoting(&diagnostic);
        }
        let mut candidate = export_source(SOURCE).unwrap();
        edit_contract(&mut candidate, |contract| {
            contract["transformation"]["validation"] = "validated".into();
        });
        let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
        assert_eq!(mismatched(&diagnostic), ["contract_content"]);
    }

    #[test]
    fn schema_profile_and_exporter_drift_is_rejected() {
        for (pointer, value, expected) in [
            (
                "/schema_version",
                "mumei.semantic-correspondence-manifest/v2",
                "manifest_representation",
            ),
            (
                "/source_profile",
                "mumei.pure-i64-comparison/v1",
                "manifest_representation",
            ),
            ("/validation_method", "self-report/v1", "manifest_content"),
            ("/exporter/version", "0.0.0", "manifest_content"),
            (
                "/exporter/configuration_fingerprint",
                "00",
                "manifest_content",
            ),
        ] {
            let mut candidate = export_source(SOURCE).unwrap();
            let mut manifest = json(&candidate.manifest);
            *manifest.pointer_mut(pointer).unwrap() = value.into();
            candidate.manifest = serde_json::to_vec(&manifest).unwrap();
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(diagnostic.outcome, Outcome::NotMatched, "{pointer}");
            assert!(mismatched(&diagnostic).contains(&expected), "{pointer}");
        }
        for key in ["schema_version", "profile"] {
            let mut candidate = export_source(SOURCE).unwrap();
            edit_contract(&mut candidate, |contract| contract[key] = "other/v1".into());
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert!(mismatched(&diagnostic).contains(&"contract_representation"));
        }
    }

    #[test]
    fn missing_identity_fields_never_match() {
        for key in [
            "atom",
            "specification_sha256",
            "implementation_sha256",
            "obligation_id",
        ] {
            let mut candidate = export_source(SOURCE).unwrap();
            edit_contract(&mut candidate, |contract| {
                contract.as_object_mut().unwrap().remove(key);
            });
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(diagnostic.outcome, Outcome::NotMatched);
            assert_eq!(mismatched(&diagnostic).len(), 2, "{key}");
        }
    }

    #[test]
    fn malformed_documents_are_mismatched_without_dependent_claims() {
        let original = export_source(SOURCE).unwrap();
        let contract = String::from_utf8(original.semantic_contract.clone()).unwrap();
        let duplicate = contract.replacen('{', r#"{"atom":"clamp","#, 1);
        let nested_duplicate = contract.replacen(
            r#""transformation":{"#,
            r#""transformation":{"from":"specification","#,
            1,
        );
        assert_ne!(nested_duplicate, contract);
        for bytes in [
            Vec::new(),
            b"null".to_vec(),
            b"[]".to_vec(),
            b"{".to_vec(),
            vec![0xff],
            duplicate.into_bytes(),
            nested_duplicate.into_bytes(),
            format!("{contract}{contract}").into_bytes(),
            vec![b' '; MAX_CONTRACT_BYTES + 1],
        ] {
            let mut candidate = original.clone();
            candidate.semantic_contract = bytes;
            rebind(&mut candidate);
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(diagnostic.outcome, Outcome::NotMatched);
            assert_eq!(mismatched(&diagnostic), ["contract_representation"]);
            assert_eq!(
                diagnostic.checks.obligation_identity,
                CheckStatus::NotEvaluated
            );
        }
        let mut candidate = original;
        candidate.manifest = b"{}{}".to_vec();
        let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
        assert_eq!(mismatched(&diagnostic), ["manifest_representation"]);
        assert_eq!(
            diagnostic.checks.manifest_member_digests,
            CheckStatus::NotEvaluated
        );
    }

    #[test]
    fn contract_key_order_is_not_an_identity() {
        let mut candidate = export_source(SOURCE).unwrap();
        edit_contract(&mut candidate, |_| {});
        assert_ne!(
            candidate.semantic_contract,
            export_source(SOURCE).unwrap().semantic_contract
        );
        let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
        assert_eq!(diagnostic.outcome, Outcome::IdentityMatched);
    }

    #[test]
    fn unsupported_current_source_reports_no_obligation_instead_of_success() {
        let candidate = export_source(SOURCE).unwrap();
        let second = SOURCE.replace("clamp", "second");
        for current in [
            Vec::new(),
            vec![0xff],
            format!("{SOURCE}{second}").into_bytes(),
            SOURCE
                .replace("requires: true", "requires: x > 0")
                .into_bytes(),
            SOURCE.replace("{ x }", "{ x + 1 }").into_bytes(),
            vec![b' '; MAX_SOURCE_BYTES + 1],
        ] {
            let diagnostic = diagnose(&current, &candidate);
            assert_eq!(diagnostic.outcome, Outcome::CurrentSourceUnsupported);
            assert!(diagnostic.coverage.current_obligation.is_none());
            assert_eq!(diagnostic.checks.source_bytes, CheckStatus::NotEvaluated);
            assert_eq!(
                diagnostic.checks.manifest_member_digests,
                CheckStatus::Matched
            );
            assert_non_promoting(&diagnostic);
        }
    }

    #[test]
    fn diagnostic_never_echoes_candidate_or_source_text() {
        let source = SOURCE.replace("clamp", "FAKE_PRIVATE_ATOM");
        let mut candidate = export_source(&source).unwrap();
        for current in [source.as_str(), SOURCE] {
            let text = serde_json::to_string(&diagnose(current.as_bytes(), &candidate)).unwrap();
            assert!(!text.contains("FAKE_PRIVATE"));
        }
        candidate.manifest = b"FAKE_PRIVATE_MALFORMED".to_vec();
        let text = serde_json::to_string(&diagnose(source.as_bytes(), &candidate)).unwrap();
        assert!(!text.contains("FAKE_PRIVATE"));
    }
}
