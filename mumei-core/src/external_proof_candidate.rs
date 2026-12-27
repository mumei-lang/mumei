//! Non-promoting diagnostic for an external proof candidate bundle.
//!
//! The diagnostic compares a candidate's bytes with the obligation that Core
//! derives from the current source. It deliberately returns only a serializable
//! report: no `AcceptancePermit`, certificate, Evidence, cache entry, trust entry
//! or grade can be built from it.

use crate::correspondence_export::{
    export_source_v1, CorrespondenceBundle, CONTRACT_MEMBER, MANIFEST_MEMBER, MAX_CONTRACT_BYTES,
    MAX_MANIFEST_BYTES, MAX_PARAMETERS, MAX_SOLVER_INPUT_BYTES, MAX_SOURCE_BYTES, PROFILE,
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
        .and_then(|source| export_source_v1(source).ok())
        .and_then(Current::new);

    let template = export_source_v1(TEMPLATE_SOURCE)
        .ok()
        .and_then(Current::new);

    let expected = current.as_ref();
    let contract_field = |key: &str| {
        compare(
            contract.as_ref().map(|value| value.get(key)),
            expected.map(|current| current.contract.get(key)),
        )
    };
    let checks = Checks {
        manifest_representation: CheckStatus::from_match(is_closed_v1(
            manifest.as_ref(),
            template.as_ref().map(|current| &current.manifest),
            MANIFEST_VARIABLE_FIELDS,
        )),
        contract_representation: CheckStatus::from_match(is_closed_v1(
            contract.as_ref(),
            template.as_ref().map(|current| &current.contract),
            CONTRACT_VARIABLE_FIELDS,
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

/// An outer `None` means that side could not be interpreted at all. Core's own
/// export always has the field, so a missing candidate field never matches.
fn compare<T: PartialEq>(candidate: Option<Option<T>>, current: Option<Option<T>>) -> CheckStatus {
    match (candidate, current) {
        (Some(candidate), Some(current)) => CheckStatus::from_match(candidate == current),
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

type VariableField = (&'static str, fn(&Value) -> bool);

/// Any supported source works: its export supplies every fixed v1 key and value.
const TEMPLATE_SOURCE: &str =
    "atom template() -> i64\nrequires: true;\nensures: true;\nbody: { 0 };\n";

const MANIFEST_VARIABLE_FIELDS: &[VariableField] = &[
    ("/atom", is_text),
    ("/obligation_id", is_text),
    ("/source", |value| is_member(value, MAX_SOURCE_BYTES)),
    ("/semantic_contract", |value| {
        is_member(value, MAX_CONTRACT_BYTES)
    }),
    ("/solver_input", |value| {
        is_member(value, MAX_SOLVER_INPUT_BYTES)
    }),
    ("/exporter/version", is_text),
    ("/exporter/configuration_fingerprint", is_sha256),
];

const CONTRACT_VARIABLE_FIELDS: &[VariableField] = &[
    ("/atom", is_text),
    ("/source_sha256", is_sha256),
    ("/specification_sha256", is_sha256),
    ("/implementation_sha256", is_sha256),
    ("/obligation_id", is_text),
    ("/specification/binders", is_binders),
    ("/specification/ensures", is_text),
    ("/transformation/output_identity", is_sha256),
];

/// Whether `document` has exactly the template's keys and fixed values, and a
/// well-formed value in every variable field. Independent of the current source.
fn is_closed_v1(
    document: Option<&Value>,
    template: Option<&Value>,
    variable_fields: &[VariableField],
) -> bool {
    let (Some(document), Some(template)) = (document, template) else {
        return false;
    };
    let mut document = document.clone();
    for (pointer, is_well_formed) in variable_fields {
        match (document.pointer_mut(pointer), template.pointer(pointer)) {
            (Some(value), Some(fixed)) if is_well_formed(value) => *value = fixed.clone(),
            _ => return false,
        }
    }
    document == *template
}

fn is_text(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

fn is_sha256(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_member(value: &Value, limit: usize) -> bool {
    value.as_object().is_some_and(|member| {
        member.len() == 2
            && member.get("sha256").is_some_and(is_sha256)
            && member
                .get("size_bytes")
                .and_then(Value::as_u64)
                .is_some_and(|size| (1..=limit as u64).contains(&size))
    })
}

fn is_binders(value: &Value) -> bool {
    value.as_array().is_some_and(|binders| {
        let mut names = std::collections::BTreeSet::new();
        binders.len() <= MAX_PARAMETERS
            && binders.iter().all(|binder| {
                binder.as_object().is_some_and(|binder| {
                    binder.len() == 2
                        && binder.get("type").and_then(Value::as_str) == Some("i64")
                        && binder
                            .get("name")
                            .and_then(Value::as_str)
                            .is_some_and(|name| !name.is_empty() && names.insert(name))
                })
            })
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
            assert_eq!(
                mismatched(&diagnostic),
                ["contract_representation", "contract_content"],
                "{key}"
            );
            assert_non_promoting(&diagnostic);

            let mut candidate = export_source(SOURCE).unwrap();
            let mut manifest = json(&candidate.manifest);
            manifest[key] = value.into();
            candidate.manifest = serde_json::to_vec(&manifest).unwrap();
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(
                mismatched(&diagnostic),
                ["manifest_representation", "manifest_content"],
                "{key}"
            );
            assert_non_promoting(&diagnostic);
        }
        let mut candidate = export_source(SOURCE).unwrap();
        edit_contract(&mut candidate, |contract| {
            contract["transformation"]["validation"] = "validated".into();
        });
        let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
        assert_eq!(
            mismatched(&diagnostic),
            ["contract_representation", "contract_content"]
        );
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
    fn p2_bundle_is_not_admitted_by_the_v1_candidate_diagnostic() {
        const P2_SOURCE: &str = "atom divide(x: i64, y: i64) -> i64\nrequires: y != 0;\nensures: result == x;\nbody: { x / y };\n";
        let candidate = export_source(P2_SOURCE).unwrap();
        let diagnostic = diagnose(P2_SOURCE.as_bytes(), &candidate);
        assert_eq!(diagnostic.outcome, Outcome::CurrentSourceUnsupported);
        assert_eq!(diagnostic.profile, PROFILE);
        assert!(diagnostic.coverage.current_obligation.is_none());
        assert_eq!(diagnostic.checks.source_bytes, CheckStatus::NotEvaluated);
        assert_non_promoting(&diagnostic);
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
            assert_eq!(mismatched(&diagnostic).len(), 3, "{key}");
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
            [contract.as_bytes(), &vec![b' '; MAX_CONTRACT_BYTES]].concat(),
        ] {
            let mut candidate = original.clone();
            candidate.semantic_contract = bytes;
            rebind(&mut candidate);
            let diagnostic = diagnose(SOURCE.as_bytes(), &candidate);
            assert_eq!(diagnostic.outcome, Outcome::NotMatched);
            assert!(mismatched(&diagnostic).contains(&"contract_representation"));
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

    /// Every key path of an export, so each can be removed or replaced in turn.
    fn pointers(value: &Value, prefix: &str, found: &mut Vec<String>) {
        for (key, child) in value.as_object().into_iter().flatten() {
            let pointer = format!("{prefix}/{key}");
            pointers(child, &pointer, found);
            found.push(pointer);
        }
    }

    #[test]
    fn representation_is_closed_even_when_the_current_source_is_unsupported() {
        let original = export_source(SOURCE).unwrap();
        let representation = |manifest: &Value, contract: &Value| {
            let diagnostic = diagnose(
                b"",
                &CorrespondenceBundle {
                    manifest: serde_json::to_vec(manifest).unwrap(),
                    semantic_contract: serde_json::to_vec(contract).unwrap(),
                    ..original.clone()
                },
            );
            assert_eq!(diagnostic.outcome, Outcome::CurrentSourceUnsupported);
            let matched = |status| status == CheckStatus::Matched;
            (
                matched(diagnostic.checks.manifest_representation),
                matched(diagnostic.checks.contract_representation),
            )
        };
        let manifest = json(&original.manifest);
        let contract = json(&original.semantic_contract);
        assert_eq!(representation(&manifest, &contract), (true, true));

        let mut paths = Vec::new();
        pointers(&manifest, "", &mut paths);
        let manifest_paths = paths.len();
        pointers(&contract, "", &mut paths);
        assert!(manifest_paths > 12 && paths.len() > manifest_paths + 13);
        for (index, pointer) in paths.iter().enumerate() {
            let in_manifest = index < manifest_paths;
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            for change in 0..4 {
                let mut changed = if in_manifest {
                    manifest.clone()
                } else {
                    contract.clone()
                };
                let object = changed
                    .pointer_mut(parent)
                    .unwrap()
                    .as_object_mut()
                    .unwrap();
                match change {
                    0 => drop(object.remove(key)),
                    1 => drop(object.insert(key.to_owned(), Value::Null)),
                    2 => drop(object.insert(key.to_owned(), "".into())),
                    _ => drop(object.insert(format!("{key}_extra"), true.into())),
                }
                let observed = if in_manifest {
                    representation(&changed, &contract)
                } else {
                    representation(&manifest, &changed)
                };
                assert_eq!(
                    observed,
                    (!in_manifest, in_manifest),
                    "{pointer} change {change}"
                );
            }
        }

        for size in [
            0.into(),
            (-1).into(),
            1.5.into(),
            (MAX_SOURCE_BYTES + 1).into(),
        ] {
            let mut changed = manifest.clone();
            changed["source"]["size_bytes"] = size;
            assert_eq!(representation(&changed, &contract), (false, true));
        }
        for digest in ["A".repeat(64), "a".repeat(63), "g".repeat(64)] {
            let mut changed = contract.clone();
            changed["source_sha256"] = digest.into();
            assert_eq!(representation(&manifest, &changed), (true, false));
        }
        let binder = |name: &str| serde_json::json!({"name": name, "type": "i64"});
        let named = |count: usize| {
            (0..count)
                .map(|index| binder(&format!("x{index}")))
                .collect::<Vec<_>>()
        };
        for (binders, valid) in [
            (named(0), true),
            (named(MAX_PARAMETERS), true),
            (named(MAX_PARAMETERS + 1), false),
            (vec![binder("x"), binder("x")], false),
            (vec![binder("")], false),
            (vec![serde_json::json!({"name": "x", "type": "u64"})], false),
            (vec![serde_json::json!({"name": "x"})], false),
            (
                vec![serde_json::json!({"name": "x", "type": "i64", "proof": true})],
                false,
            ),
        ] {
            let mut changed = contract.clone();
            changed["specification"]["binders"] = binders.into();
            assert_eq!(representation(&manifest, &changed), (true, valid));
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
