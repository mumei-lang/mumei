use super::assurance_matrix::{self, AssuranceMatrix, Row, State};
use super::external_check::ExternalCheckProjection;
use super::{
    CertificateIntegrity, ClaimBook, ClaimDiscrimination, ClaimObservation, Freshness,
    LimitingPremise, TransformationCellSummary, TrustedBase,
};
use crate::native_bundle::is_digest;
use crate::proof_cert::{status, EvidenceGenerationMetadata};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Component, Path};

pub const SCHEMA: &str = "mumei.assurance-rendering/v1";
pub const MAPPING_REVISION: &str = "mumei.assurance-rendering-map/v1";
pub const BOUNDARY_NOTICE: &str = "Presentation projection only; canonical Assurance Matrix evidence remains authoritative. Not a proof grade, verdict, approval, production acceptance, host equivalence, semantic equivalence, or independent recheck.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    Machine,
    Practitioner,
    Adopter,
}

impl Audience {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "machine" => Some(Self::Machine),
            "practitioner" => Some(Self::Practitioner),
            "adopter" => Some(Self::Adopter),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Practitioner => "practitioner",
            Self::Adopter => "adopter",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderingContext {
    pub matrix_artifact_path: Option<String>,
    pub matrix_artifact_sha256: Option<String>,
    pub matrix_artifact_description: Option<String>,
    pub input_sha256: Option<String>,
    pub certificate_path: Option<String>,
    pub certificate_sha256: Option<String>,
    pub trust_inventory_path: Option<String>,
    pub trust_inventory_sha256: Option<String>,
    pub verifier_policy_version: Option<u32>,
    pub producer_version: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AssuranceRendering {
    pub schema: &'static str,
    pub source_schema: &'static str,
    pub audience: Audience,
    pub subject_module: String,
    pub source: RenderingSource,
    pub trusted_base: TrustedBase,
    pub by_state: BTreeMap<State, usize>,
    pub items: Vec<RenderingItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<ArtifactRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adoption: Option<AdoptionContext>,
    pub boundary_notice: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct RenderingSource {
    pub assurance_matrix_artifact: ArtifactRef,
    pub producer_tool: ToolIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checker: Option<ToolIdentity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifier_policy: Option<ToolIdentity>,
    pub mapping_revision: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolIdentity {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ArtifactRef {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EvidenceRef {
    pub source: &'static str,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RenderingItem {
    pub subject: String,
    pub claim: String,
    pub state: State,
    pub detail: String,
    pub scope: ItemScope,
    pub freshness: ItemFreshness,
    pub assumptions: ItemAssumptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_profile: Option<EvidenceGenerationMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correspondence: Option<TransformationCellSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation: Option<ClaimObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub negative_controls: Option<ClaimDiscrimination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_check: Option<ExternalCheckRendering>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_context: Option<FailureContext>,
    pub provenance: Vec<EvidenceRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<ArtifactRef>,
    pub presentation: ItemPresentation,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemScope {
    pub established: Vec<String>,
    pub non_established: Vec<String>,
    pub bounds: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_summary: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemFreshness {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate_integrity: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemAssumptions {
    pub assumed_clauses: Vec<String>,
    pub limiting_premises: Vec<LimitingPremise>,
    pub trusted_declaration: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExternalCheckRendering {
    pub check: String,
    pub reported_outcome: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_dimensions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ExternalCheckProvenance>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExternalCheckProvenance {
    pub report_sha256: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct FailureContext {
    pub outcome_class: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair_hint: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemPresentation {
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterexample_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair_direction: Option<String>,
    pub next_actions: Vec<NextAction>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NextAction {
    pub kind: &'static str,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifact: Option<ArtifactRef>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdoptionContext {
    pub target_use_cases: Vec<String>,
    pub non_goals: Vec<String>,
    pub integration_cost: AdoptionAssessment,
    pub operational_burden: AdoptionAssessment,
    pub measured_effectiveness: Vec<MeasuredEffectiveness>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdoptionAssessment {
    pub level: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MeasuredEffectiveness {
    pub measurement: String,
    pub classification: &'static str,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub provenance: Vec<EvidenceRef>,
}

pub fn sanitize_relative_path(raw: &str, fallback: &str) -> String {
    sanitize_relative_path_with_status(raw, fallback).0
}

fn sanitize_relative_path_with_status(raw: &str, fallback: &str) -> (String, bool) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return (fallback.to_owned(), false);
    }
    let has_windows_drive = {
        let bytes = trimmed.as_bytes();
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    };
    let has_unc_or_backslash = trimmed.contains('\\') || trimmed.starts_with("//");
    if has_windows_drive || has_unc_or_backslash {
        let normalized_sep = trimmed.replace('\\', "/");
        let last = normalized_sep
            .rsplit('/')
            .find(|segment| !segment.is_empty() && *segment != "." && *segment != "..")
            .filter(|segment| {
                let b = segment.as_bytes();
                !(b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
            });
        return (last.unwrap_or(fallback).to_owned(), false);
    }
    let path = Path::new(trimmed);
    let cwd = std::env::current_dir().ok();
    let canonical_rel = cwd.as_ref().and_then(|cwd| {
        let canon_cwd = cwd.canonicalize().ok()?;
        let canon_path = path.canonicalize().ok()?;
        canon_path
            .strip_prefix(&canon_cwd)
            .ok()
            .map(Path::to_path_buf)
    });
    let candidate = if let Some(rel) = canonical_rel.as_deref() {
        rel
    } else {
        cwd.as_ref()
            .and_then(|cwd| path.strip_prefix(cwd).ok())
            .unwrap_or(path)
    };
    let has_unsafe_component = candidate.is_absolute()
        || candidate
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_)));
    if has_unsafe_component {
        let basename = candidate
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(fallback);
        (basename.to_owned(), false)
    } else {
        let normalized = candidate
            .components()
            .filter_map(|component| match component {
                Component::Normal(part) => part.to_str(),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        if normalized.is_empty() {
            (fallback.to_owned(), false)
        } else {
            (normalized, true)
        }
    }
}

fn format_shell_arg(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-'))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn valid_digest(value: Option<&str>) -> Option<String> {
    value
        .map(|digest| digest.trim().to_ascii_lowercase())
        .filter(|digest| is_digest(digest))
}

fn certificate_integrity_str(integrity: CertificateIntegrity) -> &'static str {
    match integrity {
        CertificateIntegrity::Match => "match",
        CertificateIntegrity::Mismatch => "mismatch",
        CertificateIntegrity::IncomparableVersion => "incomparable_version",
        CertificateIntegrity::Absent => "absent",
    }
}

fn parse_checker_identity(book: &ClaimBook) -> ToolIdentity {
    let raw = book
        .trusted_base
        .solver_version
        .as_deref()
        .or(book.generator.z3_version.as_deref())
        .map(str::trim)
        .filter(|version| !version.is_empty());
    match raw {
        Some(version) => {
            if let Some(rest) = version.strip_prefix("z3-") {
                if !rest.is_empty() {
                    return ToolIdentity {
                        name: "z3".to_owned(),
                        version: rest.to_owned(),
                    };
                }
            }
            ToolIdentity {
                name: "z3".to_owned(),
                version: version.to_owned(),
            }
        }
        None => ToolIdentity {
            name: "z3".to_owned(),
            version: "unrecorded".to_owned(),
        },
    }
}

fn freshness_for_row(book: &ClaimBook, row: &Row) -> ItemFreshness {
    let cert_integrity = Some(certificate_integrity_str(book.certificate_integrity));
    let state = if row.state == State::Stale {
        "stale"
    } else if row.state == State::Unchecked {
        "unchecked"
    } else if row.claim == "source_to_solver_or_kernel_obligation" {
        match book.claims.iter().find(|claim| claim.atom == row.subject) {
            Some(claim) => match claim.freshness {
                Freshness::Fresh => "current",
                Freshness::Drifted => "stale",
                Freshness::Uncertified => "unchecked",
            },
            None => "stale",
        }
    } else if row.claim == "external_check" {
        match &book.external_check {
            Some(ExternalCheckProjection::FreshnessOnly { .. }) => "current",
            Some(ExternalCheckProjection::Stale { .. }) => "stale",
            None => "unchecked",
        }
    } else if row.correspondence.is_some() {
        "current"
    } else {
        "not_applicable"
    };
    ItemFreshness {
        state,
        certificate_integrity: cert_integrity,
        detail: None,
    }
}

fn external_check_for_row(book: &ClaimBook, row: &Row) -> Option<ExternalCheckRendering> {
    if row.claim != "external_check" {
        return None;
    }
    match book.external_check.as_ref()? {
        ExternalCheckProjection::FreshnessOnly {
            check,
            provenance,
            reported_outcome,
        } => Some(ExternalCheckRendering {
            check: check.as_str().to_owned(),
            reported_outcome: reported_outcome.as_str().to_owned(),
            changed_dimensions: Vec::new(),
            provenance: Some(ExternalCheckProvenance {
                report_sha256: provenance.report_sha256().to_owned(),
            }),
        }),
        ExternalCheckProjection::Stale { .. } => None,
    }
}

fn failure_context_for_row(book: &ClaimBook, row: &Row) -> Option<FailureContext> {
    if row.claim != "source_to_solver_or_kernel_obligation" {
        return None;
    }
    match row.state {
        State::Inconsistent => {
            if book
                .recomputation
                .unsatisfiable_specs
                .contains(&row.subject)
            {
                Some(FailureContext {
                    outcome_class: "contradictory_spec",
                    repair_hint: Some(
                        "inspect conflicting requires/ensures clauses in the specification"
                            .to_owned(),
                    ),
                })
            } else {
                Some(FailureContext {
                    outcome_class: "refuted",
                    repair_hint: Some(
                        "inspect the recorded solver conflict against the atom body and contract"
                            .to_owned(),
                    ),
                })
            }
        }
        State::Unknown => {
            let outcome_class = match book
                .recomputation
                .matrix_source
                .get(&row.subject)
                .and_then(|evidence| evidence.solver_result.as_deref())
            {
                Some(status::Z3_TIMEOUT) => "timeout",
                Some(status::Z3_RESOURCE_LIMIT) => "resource_limit",
                _ => "unknown",
            };
            Some(FailureContext {
                outcome_class,
                repair_hint: Some(
                    "rerun verification with adjusted solver budget or simplified constraints"
                        .to_owned(),
                ),
            })
        }
        State::Unsupported => Some(FailureContext {
            outcome_class: "unsupported_fragment",
            repair_hint: Some(
                "reduce or isolate expressions outside the supported semantic profile".to_owned(),
            ),
        }),
        _ => None,
    }
}

fn scope_for_row(
    book: &ClaimBook,
    row: &Row,
    semantic_profile: Option<&EvidenceGenerationMetadata>,
    external_check: Option<&ExternalCheckRendering>,
) -> ItemScope {
    let profile_summary = semantic_profile.map(|profile| {
        format!(
            "integer_encoding={}; f64_model={}",
            profile.semantic_model.integer_encoding.as_str(),
            profile.semantic_model.f64_model.as_str()
        )
    });

    let mut bounds = Vec::new();
    if let Some(cell) = &row.correspondence {
        if let Some(profile) = cell
            .bounded_profile
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            bounds.push(format!("bounded_profile={profile}"));
        }
        if let Some(domain) = cell
            .input_domain
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            bounds.push(format!("input_domain={domain}"));
        }
        for excluded in &cell.excluded_behavior {
            if !excluded.trim().is_empty() {
                bounds.push(format!("excluded_behavior={excluded}"));
            }
        }
        for assumption in &cell.assumptions {
            if !assumption.trim().is_empty() {
                bounds.push(format!("assumption={assumption}"));
            }
        }
        if let Some(recheck) = cell
            .consumer_recheck_state
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            bounds.push(format!("consumer_recheck_state={recheck}"));
        }
    }
    if row.claim == "external_check" {
        if let Some(ExternalCheckProjection::Stale {
            changed_dimensions, ..
        }) = &book.external_check
        {
            for dimension in changed_dimensions {
                bounds.push(format!("changed_dimension={}", dimension.as_str()));
            }
        }
    }

    let (established, mut non_established) = match row.state {
        State::DeductivelyEstablished => {
            let established_line = match &profile_summary {
                Some(summary) => {
                    format!("recorded source contract discharge within the {summary} profile")
                }
                None => "recorded source contract discharge within the attached semantic profile"
                    .to_owned(),
            };
            (
                vec![established_line],
                vec![
                    "generated IR, object, native runtime, independent revalidation, and host-language correspondence are not established by this row"
                        .to_owned(),
                ],
            )
        }
        State::Bounded => (
            vec![
                "recorded correspondence within this cell's bounded profile and input domain only"
                    .to_owned(),
            ],
            vec![
                "general semantic equivalence, excluded behaviors, and unverified stages outside this cell's profile are not established"
                    .to_owned(),
            ],
        ),
        State::Heuristic => (
            vec!["recorded mutation negative-control results for the tested mutant set only".to_owned()],
            vec![
                "negative-control mutation testing is heuristic only and does not constitute contract proof"
                    .to_owned(),
            ],
        ),
        State::Observational => (
            vec!["recorded observation samples within the disclosed scope only".to_owned()],
            vec![
                "runtime observations do not establish quantified bounds or executable correspondence"
                    .to_owned(),
            ],
        ),
        State::Assumed => (
            Vec::new(),
            vec![
                "assumed declarations, assumed clauses, and disclosed trust boundaries are premises rather than independently established evidence"
                    .to_owned(),
            ],
        ),
        State::IdentityOnly => (
            vec!["recorded byte or input-hash identity match only".to_owned()],
            vec![
                "hash or byte identity does not establish semantic agreement or revalidate external tool completion"
                    .to_owned(),
            ],
        ),
        State::Inconsistent => (
            vec!["recorded negative evidence conflicts with the pinned claim within its recorded scope".to_owned()],
            vec![
                "solver counterexamples or recorded negative evidence alone do not establish runtime reproduction or host-language implementation behavior"
                    .to_owned(),
            ],
        ),
        State::Unknown => (
            Vec::new(),
            vec![
                "claim remains undecided (unknown); unknown is neither success nor proof of defect absence"
                    .to_owned(),
            ],
        ),
        State::Unsupported => (
            Vec::new(),
            vec![
                "claim falls outside the supported semantic fragment or profile; unsupported is neither success nor proof of defect absence"
                    .to_owned(),
            ],
        ),
        State::Stale => (
            Vec::new(),
            vec![
                "recorded evidence is stale due to source, dependency, translator, or certificate drift and must be refreshed"
                    .to_owned(),
            ],
        ),
        State::Unchecked => (
            Vec::new(),
            vec![
                "claim is unchecked because required evidence or stage correspondence is missing; unchecked is neither success nor proof of defect absence"
                    .to_owned(),
            ],
        ),
    };

    // Negative signals must remain explicitly visible in scope.non_established
    // regardless of the row state.
    if let Some(observation) = &row.observation {
        if observation.contradicting > 0 {
            non_established.push(format!(
                "contradicting observations recorded ({} contradicting sample(s)); contradictions remain visible",
                observation.contradicting
            ));
        }
    }
    if let Some(controls) = &row.negative_controls {
        if matches!(controls.status.as_str(), "weak" | "inconclusive")
            || controls.survived > 0
            || controls.unanalyzable > 0
        {
            non_established.push(format!(
                "negative controls warning: status={}, survived={}, unanalyzable={}; weak, inconclusive, surviving, or unanalyzable mutants are not success",
                controls.status, controls.survived, controls.unanalyzable
            ));
        }
    }
    if let Some(ext) = external_check {
        if matches!(ext.reported_outcome.as_str(), "failed" | "inconclusive") {
            non_established.push(format!(
                "external check reported outcome '{}'; completion is self-reported and not revalidated",
                ext.reported_outcome
            ));
        }
    }

    ItemScope {
        established,
        non_established,
        bounds,
        profile_summary,
    }
}

fn presentation_for_row(
    row: &Row,
    audience: Audience,
    command_target: Option<&str>,
    external_check: Option<&ExternalCheckRendering>,
) -> ItemPresentation {
    let summary = match row.state {
        State::DeductivelyEstablished => {
            "Recorded solver discharge establishes the source contract only within the recorded semantic profile; not independent revalidation.".to_owned()
        }
        State::Bounded => {
            "Recorded correspondence holds only within the cell's bounded profile and input domain.".to_owned()
        }
        State::Heuristic => {
            if let Some(controls) = &row.negative_controls {
                format!(
                    "Negative controls ({}) tested {} mutant(s): {} killed, {} survived, {} unanalyzable; heuristic only.",
                    controls.status,
                    controls.tested,
                    controls.killed,
                    controls.survived,
                    controls.unanalyzable
                )
            } else {
                "Heuristic negative-control results only; not contract proof.".to_owned()
            }
        }
        State::Observational => {
            if let Some(obs) = &row.observation {
                format!(
                    "Observational samples only ({} supporting, {} contradicting, {} neutral); no executable correspondence established.",
                    obs.supporting, obs.contradicting, obs.neutral
                )
            } else {
                "Observational samples only; no executable correspondence established.".to_owned()
            }
        }
        State::Assumed => {
            "Assumed premise or trust boundary; not independently established.".to_owned()
        }
        State::IdentityOnly => {
            if let Some(ext) = external_check {
                format!(
                    "Input hashes match for external check '{}' (self-reported outcome: '{}'); not revalidated.",
                    ext.check, ext.reported_outcome
                )
            } else {
                "Byte or hash identity match only; semantic agreement is not established."
                    .to_owned()
            }
        }
        State::Inconsistent => {
            "Recorded negative evidence conflicts with the pinned claim within its recorded scope."
                .to_owned()
        }
        State::Unknown => {
            "Claim outcome is undecided (unknown); neither established nor refuted.".to_owned()
        }
        State::Unsupported => {
            "Claim is outside the supported semantic profile or fragment; unsupported is preserved."
                .to_owned()
        }
        State::Stale => {
            "Recorded evidence is stale and no longer matches current inputs; refresh required."
                .to_owned()
        }
        State::Unchecked => {
            "Claim is unchecked; required evidence or stage correspondence is absent.".to_owned()
        }
    };

    let (next_action, repair_direction) = match row.state {
        State::DeductivelyEstablished => (
            NextAction {
                kind: "none",
                reason: "No source-contract repair action is implied by this row.".to_owned(),
                target: None,
                command: None,
                artifact: None,
            },
            None,
        ),
        State::Bounded => {
            let has_recheck = row
                .correspondence
                .as_ref()
                .and_then(|cell| cell.consumer_recheck_procedure.as_deref())
                .is_some();
            let action = if has_recheck {
                NextAction {
                    kind: "run_consumer_recheck",
                    reason: "Run the declared consumer recheck procedure to independently revalidate this bounded cell.".to_owned(),
                    target: Some(row.claim.clone()),
                    command: None,
                    artifact: None,
                }
            } else {
                NextAction {
                    kind: "inspect_correspondence",
                    reason: "Review the bounded profile, input domain, and excluded behaviors."
                        .to_owned(),
                    target: Some(row.claim.clone()),
                    command: None,
                    artifact: None,
                }
            };
            (action, None)
        }
        State::Heuristic => {
            let weak_or_surviving = row.negative_controls.as_ref().is_some_and(|controls| {
                matches!(controls.status.as_str(), "weak" | "inconclusive")
                    || controls.survived > 0
                    || controls.unanalyzable > 0
            });
            if weak_or_surviving {
                (
                    NextAction {
                        kind: "repair_contract_or_body",
                        reason: "Strengthen contracts or review surviving/unanalyzable mutants."
                            .to_owned(),
                        target: Some(row.subject.clone()),
                        command: command_target.map(|target| {
                            format!("mumei controls {} --json", format_shell_arg(target))
                        }),
                        artifact: None,
                    },
                    Some(
                        "inspect surviving or unanalyzable mutants and tighten the contract"
                            .to_owned(),
                    ),
                )
            } else {
                (
                    NextAction {
                        kind: "human_review",
                        reason: "Mutation controls are heuristic; review alongside deductive evidence.".to_owned(),
                        target: Some(row.subject.clone()),
                        command: None,
                        artifact: None,
                    },
                    None,
                )
            }
        }
        State::Observational => {
            let has_contradictions = row
                .observation
                .as_ref()
                .is_some_and(|obs| obs.contradicting > 0);
            if has_contradictions {
                (
                    NextAction {
                        kind: "inspect_counterexample",
                        reason: "Inspect contradicting runtime observations against the contract."
                            .to_owned(),
                        target: Some(row.subject.clone()),
                        command: None,
                        artifact: None,
                    },
                    Some(
                        "inspect contradicting runtime samples and reconcile the contract or implementation"
                            .to_owned(),
                    ),
                )
            } else {
                (
                    NextAction {
                        kind: "supply_missing_evidence",
                        reason: "Observations do not establish executable correspondence; link deductive or correspondence evidence where applicable.".to_owned(),
                        target: Some(row.subject.clone()),
                        command: None,
                        artifact: None,
                    },
                    None,
                )
            }
        }
        State::Assumed => (
            NextAction {
                kind: "review_trust_boundary",
                reason: "Review disclosed assumptions, trusted declarations, and trust inventory."
                    .to_owned(),
                target: Some(row.subject.clone()),
                command: None,
                artifact: None,
            },
            None,
        ),
        State::IdentityOnly => {
            let failed_or_inconclusive = external_check.is_some_and(|ext| {
                matches!(ext.reported_outcome.as_str(), "failed" | "inconclusive")
            });
            if failed_or_inconclusive {
                (
                    NextAction {
                        kind: "human_review",
                        reason: "External check reported a failed or inconclusive outcome; inspect the external report.".to_owned(),
                        target: Some(row.claim.clone()),
                        command: None,
                        artifact: None,
                    },
                    Some(
                        "inspect the external check report; hash match does not revalidate external completion"
                            .to_owned(),
                    ),
                )
            } else {
                (
                    NextAction {
                        kind: "supply_missing_evidence",
                        reason: "Hash or byte identity alone does not establish semantic correspondence.".to_owned(),
                        target: Some(row.claim.clone()),
                        command: None,
                        artifact: None,
                    },
                    None,
                )
            }
        }
        State::Inconsistent => (
            NextAction {
                kind: "inspect_counterexample",
                reason: "Inspect the recorded conflict against the atom body and contract."
                    .to_owned(),
                target: Some(row.subject.clone()),
                command: command_target
                    .map(|target| format!("mumei verify {} --json", format_shell_arg(target))),
                artifact: None,
            },
            Some("inspect the recorded conflict and repair the body or contract".to_owned()),
        ),
        State::Unknown => (
            NextAction {
                kind: "increase_solver_budget",
                reason: "The recorded check ended undecided (unknown); adjust solver budget or simplify constraints.".to_owned(),
                target: Some(row.subject.clone()),
                command: (row.claim == "source_to_solver_or_kernel_obligation")
                    .then_some(command_target)
                    .flatten()
                    .map(|target| {
                        format!("mumei verify {} --proof-cert", format_shell_arg(target))
                    }),
                artifact: None,
            },
            Some(
                "rerun with a higher solver budget or simplify the arithmetic/fragment"
                    .to_owned(),
            ),
        ),
        State::Unsupported => (
            NextAction {
                kind: "reduce_unsupported_fragment",
                reason: "The row is outside the supported profile; isolate or reduce unsupported constructs.".to_owned(),
                target: Some(row.subject.clone()),
                command: None,
                artifact: None,
            },
            Some("isolate constructs outside the supported semantic profile".to_owned()),
        ),
        State::Stale => (
            NextAction {
                kind: "refresh_evidence",
                reason: "Regenerate stale proof certificates or external evidence against current inputs.".to_owned(),
                target: Some(row.subject.clone()),
                command: (row.claim == "source_to_solver_or_kernel_obligation")
                    .then_some(command_target)
                    .flatten()
                    .map(|target| {
                        format!("mumei verify {} --proof-cert", format_shell_arg(target))
                    }),
                artifact: None,
            },
            Some("regenerate evidence against the current source and toolchain".to_owned()),
        ),
        State::Unchecked => (
            NextAction {
                kind: "supply_missing_evidence",
                reason: "No supporting evidence is linked for this row yet.".to_owned(),
                target: Some(row.subject.clone()),
                command: (row.claim == "source_to_solver_or_kernel_obligation")
                    .then_some(command_target)
                    .flatten()
                    .map(|target| {
                        format!("mumei verify {} --proof-cert", format_shell_arg(target))
                    }),
                artifact: None,
            },
            (audience == Audience::Practitioner).then(|| {
                "generate and attach the missing evidence artifact for this stage".to_owned()
            }),
        ),
    };

    ItemPresentation {
        summary,
        counterexample_summary: None,
        repair_direction,
        next_actions: vec![next_action],
    }
}

fn default_adoption_context() -> AdoptionContext {
    AdoptionContext {
        target_use_cases: vec![
            "contract-bounded verification of Mumei modules within explicit CI lanes".to_owned(),
        ],
        non_goals: vec![
            "whole-program correctness".to_owned(),
            "host-language semantic equivalence".to_owned(),
            "production approval".to_owned(),
            "independent consumer recheck".to_owned(),
        ],
        integration_cost: AdoptionAssessment {
            level: "medium",
            detail: "requires .mm contract authoring, proof-certificate generation, and CI artifact retention".to_owned(),
        },
        operational_burden: AdoptionAssessment {
            level: "medium",
            detail: "requires refreshing certificates and linked evidence after source, dependency, translator, or policy changes".to_owned(),
        },
        measured_effectiveness: vec![MeasuredEffectiveness {
            measurement: "runtime CLI assurance rendering".to_owned(),
            classification: "not_measured",
            scope: "no external field-effectiveness measurement dataset was attached to this CLI invocation".to_owned(),
            detail: Some(
                "field-effectiveness measurements are separate from Assurance Matrix row states and are not synthesized by `mumei claims`".to_owned(),
            ),
            provenance: vec![EvidenceRef {
                source: "adoption_context",
                id: "mumei-claims-default-adoption-context".to_owned(),
                path: None,
                sha256: None,
            }],
        }],
    }
}

/// Project a canonical `mumei.assurance-matrix/v1` and its owning `ClaimBook`
/// into a `mumei.assurance-rendering/v1` presentation document.
///
/// This projection never re-adjudicates row states, never drops or merges rows,
/// and never hides gap states or negative signals.
pub fn project(
    book: &ClaimBook,
    matrix: &AssuranceMatrix,
    audience: Audience,
    ctx: &RenderingContext,
) -> AssuranceRendering {
    let (subject_module, subject_is_exact_cwd_relative) =
        sanitize_relative_path_with_status(&book.input, "module.mm");
    let command_target = subject_is_exact_cwd_relative.then_some(subject_module.as_str());
    let matrix_path = ctx
        .matrix_artifact_path
        .as_deref()
        .map(|path| sanitize_relative_path(path, "claimbook.json"));
    let matrix_sha256 = valid_digest(ctx.matrix_artifact_sha256.as_deref());
    let cert_path = ctx
        .certificate_path
        .as_deref()
        .map(|path| sanitize_relative_path(path, "certificate.proof.json"));
    let cert_sha256 = valid_digest(ctx.certificate_sha256.as_deref());
    let trust_inventory_path = ctx
        .trust_inventory_path
        .as_deref()
        .map(|path| sanitize_relative_path(path, "trust-inventory.json"));
    let trust_inventory_sha256 = valid_digest(ctx.trust_inventory_sha256.as_deref());
    let input_sha256 = valid_digest(ctx.input_sha256.as_deref());

    let producer_version = ctx
        .producer_version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            book.trusted_base
                .mumei_version
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());

    let assurance_matrix_artifact = ArtifactRef {
        id: "assurance-matrix".to_owned(),
        path: matrix_path.clone(),
        sha256: matrix_sha256.clone(),
        schema_version: Some(matrix.schema.to_owned()),
        description: ctx.matrix_artifact_description.clone(),
    };

    let source = RenderingSource {
        assurance_matrix_artifact,
        producer_tool: ToolIdentity {
            name: "mumei".to_owned(),
            version: producer_version,
        },
        checker: Some(parse_checker_identity(book)),
        verifier_policy: ctx
            .verifier_policy_version
            .filter(|&version| version > 0)
            .map(|version| ToolIdentity {
                name: "mumei.verifier-policy".to_owned(),
                version: version.to_string(),
            }),
        mapping_revision: MAPPING_REVISION,
    };

    let items = matrix
        .rows
        .iter()
        .map(|row| {
            let semantic_profile = if row.state == State::Stale {
                None
            } else {
                row.semantic_profile.clone()
            };
            let external_check = external_check_for_row(book, row);
            let failure_context = failure_context_for_row(book, row);
            let scope = scope_for_row(
                book,
                row,
                semantic_profile.as_ref(),
                external_check.as_ref(),
            );
            let freshness = freshness_for_row(book, row);
            let trusted_declaration = matches!(
                row.claim.as_str(),
                "source_to_solver_or_kernel_obligation" | "trust_boundary"
            ) && book
                .recomputation
                .matrix_source
                .get(&row.subject)
                .is_some_and(|evidence| evidence.trusted);
            let assumptions = ItemAssumptions {
                assumed_clauses: row.assumed_clauses.clone(),
                limiting_premises: row.limiting_premises.clone(),
                trusted_declaration,
            };

            let row_id = format!("{}/{}", row.subject, row.claim);
            let mut provenance = vec![EvidenceRef {
                source: "assurance_matrix_row",
                id: row_id.clone(),
                path: matrix_path.clone(),
                sha256: matrix_sha256.clone(),
            }];
            if row.correspondence.is_some() {
                provenance.push(EvidenceRef {
                    source: "transformation_cell",
                    id: row_id.clone(),
                    path: matrix_path.clone(),
                    sha256: matrix_sha256.clone(),
                });
            }
            let mut row_artifacts = Vec::new();
            let has_certificate_entry = book
                .claims
                .iter()
                .find(|claim| claim.atom == row.subject)
                .is_some_and(|claim| claim.freshness != Freshness::Uncertified);
            if row.claim == "source_to_solver_or_kernel_obligation"
                && has_certificate_entry
                && (cert_path.is_some() || cert_sha256.is_some())
            {
                provenance.push(EvidenceRef {
                    source: "proof_certificate",
                    id: row.subject.clone(),
                    path: cert_path.clone(),
                    sha256: cert_sha256.clone(),
                });
                row_artifacts.push(ArtifactRef {
                    id: "proof-certificate".to_owned(),
                    path: cert_path.clone(),
                    sha256: cert_sha256.clone(),
                    schema_version: None,
                    description: None,
                });
            }
            if row.claim == "external_check" {
                provenance.push(EvidenceRef {
                    source: "external_check",
                    id: row_id.clone(),
                    path: None,
                    sha256: external_check
                        .as_ref()
                        .and_then(|ext| ext.provenance.as_ref())
                        .map(|prov| prov.report_sha256.clone()),
                });
            }
            if row.claim == "trust_boundary" && book.trust_inventory.is_some() {
                provenance.push(EvidenceRef {
                    source: "trust_inventory",
                    id: row_id,
                    path: trust_inventory_path.clone(),
                    sha256: trust_inventory_sha256.clone(),
                });
            }

            let presentation =
                presentation_for_row(row, audience, command_target, external_check.as_ref());

            RenderingItem {
                subject: row.subject.clone(),
                claim: row.claim.clone(),
                state: row.state,
                detail: row.detail.to_owned(),
                scope,
                freshness,
                assumptions,
                semantic_profile,
                correspondence: row.correspondence.clone(),
                observation: row.observation.clone(),
                negative_controls: row.negative_controls.clone(),
                external_check,
                failure_context,
                provenance,
                artifacts: row_artifacts,
                presentation,
            }
        })
        .collect();

    let mut artifacts = vec![ArtifactRef {
        id: "input".to_owned(),
        path: subject_is_exact_cwd_relative.then(|| subject_module.clone()),
        sha256: input_sha256,
        schema_version: None,
        description: None,
    }];
    if matrix_path.is_some() {
        artifacts.push(ArtifactRef {
            id: "claimbook".to_owned(),
            path: matrix_path,
            sha256: matrix_sha256,
            schema_version: Some(book.schema.clone()),
            description: None,
        });
    }
    if cert_path.is_some() || cert_sha256.is_some() {
        artifacts.push(ArtifactRef {
            id: "proof-certificate".to_owned(),
            path: cert_path,
            sha256: cert_sha256,
            schema_version: None,
            description: None,
        });
    }
    if trust_inventory_path.is_some() || trust_inventory_sha256.is_some() {
        artifacts.push(ArtifactRef {
            id: "trust-inventory".to_owned(),
            path: trust_inventory_path,
            sha256: trust_inventory_sha256,
            schema_version: None,
            description: None,
        });
    }

    let adoption = (audience == Audience::Adopter).then(default_adoption_context);

    AssuranceRendering {
        schema: SCHEMA,
        source_schema: assurance_matrix::SCHEMA,
        audience,
        subject_module,
        source,
        trusted_base: matrix.trusted_base.clone(),
        by_state: matrix.by_state.clone(),
        items,
        artifacts,
        adoption,
        boundary_notice: BOUNDARY_NOTICE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claimbook::create_claimbook;
    use crate::parser;

    fn sample_book(source: &str, input: &str) -> (ClaimBook, AssuranceMatrix) {
        let items = parser::parse_module(source);
        let atoms: Vec<&parser::Atom> = items
            .iter()
            .filter_map(|item| match item {
                parser::Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .collect();
        let book = create_claimbook(
            input,
            "sample.proof.json".to_owned(),
            None,
            &atoms,
            false,
            None,
        );
        let matrix = assurance_matrix::project(&book);
        (book, matrix)
    }

    #[test]
    fn sanitize_relative_path_strips_absolute_and_parent_paths() {
        assert_eq!(
            sanitize_relative_path("/tmp/checkout/examples/add.mm", "module.mm"),
            "add.mm"
        );
        assert_eq!(
            sanitize_relative_path("../secret/add.mm", "module.mm"),
            "add.mm"
        );
        assert_eq!(
            sanitize_relative_path("./examples/add.mm", "module.mm"),
            "examples/add.mm"
        );
        assert_eq!(sanitize_relative_path("   ", "module.mm"), "module.mm");
    }

    #[test]
    fn audience_parse_accepts_closed_vocabulary_only() {
        assert_eq!(Audience::parse("machine"), Some(Audience::Machine));
        assert_eq!(
            Audience::parse("practitioner"),
            Some(Audience::Practitioner)
        );
        assert_eq!(Audience::parse("adopter"), Some(Audience::Adopter));
        assert_eq!(Audience::parse("executive"), None);
        assert_eq!(Audience::parse(""), None);
    }

    #[test]
    fn project_preserves_every_row_and_state_counts_for_all_audiences() {
        let source = r#"
atom add(a: i64, b: i64) -> i64
  requires: a >= 0 && b >= 0;
  ensures: result == a + b;
  body: a + b;
"#;
        let (book, matrix) = sample_book(source, "/tmp/private-checkout/examples/add.mm");
        let ctx = RenderingContext {
            matrix_artifact_path: Some("claimbook.json".to_owned()),
            matrix_artifact_sha256: Some("a".repeat(64)),
            input_sha256: Some("b".repeat(64)),
            ..RenderingContext::default()
        };

        for audience in [Audience::Machine, Audience::Practitioner, Audience::Adopter] {
            let rendering = project(&book, &matrix, audience, &ctx);
            assert_eq!(rendering.schema, SCHEMA);
            assert_eq!(rendering.source_schema, assurance_matrix::SCHEMA);
            assert_eq!(rendering.audience, audience);
            assert_eq!(rendering.subject_module, "add.mm");
            assert_eq!(rendering.items.len(), matrix.rows.len());
            assert_eq!(rendering.by_state, matrix.by_state);
            assert_eq!(rendering.by_state.len(), 11);
            assert!(rendering.source.checker.is_some());
            assert_eq!(rendering.adoption.is_some(), audience == Audience::Adopter);

            for (item, row) in rendering.items.iter().zip(matrix.rows.iter()) {
                assert_eq!(item.subject, row.subject);
                assert_eq!(item.claim, row.claim);
                assert_eq!(item.state, row.state);
                assert!(!item.scope.non_established.is_empty());
                assert!(!item.provenance.is_empty());
                assert!(!item.presentation.next_actions.is_empty());
            }
        }
    }

    #[test]
    fn stale_row_never_carries_semantic_profile() {
        let source = r#"
atom inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  body: n + 1;
"#;
        let (book, mut matrix) = sample_book(source, "examples/inc.mm");
        matrix.rows[0].state = State::Stale;
        matrix.rows[0].semantic_profile = Some(EvidenceGenerationMetadata::new(
            crate::proof_cert::ProofEncoding::Int,
            false,
            false,
            false,
        ));
        let rendering = project(
            &book,
            &matrix,
            Audience::Machine,
            &RenderingContext::default(),
        );
        assert_eq!(rendering.items[0].state, State::Stale);
        assert!(rendering.items[0].semantic_profile.is_none());
        assert_eq!(rendering.items[0].freshness.state, "stale");
    }

    #[test]
    fn all_eleven_states_project_with_non_empty_boundaries_and_no_gap_promotion() {
        let source = r#"
atom inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  body: n + 1;
"#;
        let (book, mut matrix) = sample_book(source, "examples/inc.mm");
        let states = [
            State::DeductivelyEstablished,
            State::Bounded,
            State::Heuristic,
            State::Observational,
            State::Assumed,
            State::IdentityOnly,
            State::Inconsistent,
            State::Unknown,
            State::Unsupported,
            State::Stale,
            State::Unchecked,
        ];
        matrix.rows = states
            .iter()
            .enumerate()
            .map(|(idx, &state)| Row {
                subject: format!("s{idx}"),
                claim: if state == State::DeductivelyEstablished {
                    "source_to_solver_or_kernel_obligation".to_owned()
                } else {
                    format!("claim_{}", state.as_str())
                },
                state,
                detail: "synthetic state row",
                semantic_profile: (state == State::DeductivelyEstablished).then(|| {
                    EvidenceGenerationMetadata::new(
                        crate::proof_cert::ProofEncoding::Int,
                        false,
                        false,
                        false,
                    )
                }),
                correspondence: None,
                assumed_clauses: Vec::new(),
                limiting_premises: Vec::new(),
                observation: None,
                negative_controls: None,
            })
            .collect();
        matrix.by_state = states.iter().map(|&s| (s, 1usize)).collect();

        let rendering = project(
            &book,
            &matrix,
            Audience::Practitioner,
            &RenderingContext::default(),
        );
        assert_eq!(rendering.items.len(), 11);
        for item in &rendering.items {
            assert!(!item.scope.non_established.is_empty());
            assert!(!item.provenance.is_empty());
            assert!(!item.presentation.summary.is_empty());
            assert!(!item.presentation.next_actions.is_empty());
            if matches!(
                item.state,
                State::Unknown | State::Unsupported | State::Stale | State::Unchecked
            ) {
                let lower = item.presentation.summary.to_ascii_lowercase();
                for word in ["verified", "passed", "proven", "correct", "safe"] {
                    assert!(
                        !lower.contains(word),
                        "gap state {:?} summary must not use success word '{word}': {}",
                        item.state,
                        item.presentation.summary
                    );
                }
            }
            if item.state == State::DeductivelyEstablished {
                assert!(item.semantic_profile.is_some());
                assert!(!item.scope.established.is_empty());
            }
        }
    }

    #[test]
    fn negative_signals_remain_visible_in_non_established() {
        let source = r#"
atom inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  body: n + 1;
"#;
        let (mut book, mut matrix) = sample_book(source, "examples/inc.mm");

        // Contradicting observation
        let obs_row = matrix
            .rows
            .iter_mut()
            .find(|row| row.claim == "runtime_observation")
            .expect("runtime_observation row");
        obs_row.state = State::Observational;
        obs_row.observation = Some(ClaimObservation {
            status: "contradicted".to_owned(),
            supporting: 3,
            contradicting: 1,
            neutral: 0,
        });

        // Weak negative controls
        let mut ctrl_row = Row {
            subject: "inc".to_owned(),
            claim: "negative_controls".to_owned(),
            state: State::Heuristic,
            detail: "tested mutations only; not contract proof",
            semantic_profile: None,
            correspondence: None,
            assumed_clauses: Vec::new(),
            limiting_premises: Vec::new(),
            observation: None,
            negative_controls: Some(ClaimDiscrimination {
                status: "weak".to_owned(),
                detail: "1 mutant survived".to_owned(),
                tested: 4,
                killed: 3,
                survived: 1,
                unanalyzable: 0,
                surviving: vec!["inc:body_mut_1".to_owned()],
            }),
        };
        ctrl_row.state = State::Heuristic;
        matrix.rows.push(ctrl_row);

        // Failed external check
        let claim_json = serde_json::json!({
            "schema": "mumei.external-check-claim/v1",
            "check": "translator_acceptance",
            "freshness_key": {
                "artifact_sha256": crate::native_bundle::sha256(b"a"),
                "toolchain_sha256": crate::native_bundle::sha256(b"t"),
                "options_sha256": crate::native_bundle::sha256(b"o"),
                "profile_sha256": crate::native_bundle::sha256(b"p"),
            },
            "provenance": {
                "report_sha256": "c".repeat(64),
            },
            "reported_outcome": "failed"
        });
        let ext = crate::claimbook::external_check::ExternalCheckClaim::parse(
            claim_json.to_string().as_bytes(),
        )
        .expect("parse external check")
        .project(crate::claimbook::external_check::CurrentInputs {
            artifact: b"a",
            toolchain: b"t",
            options: b"o",
            profile: b"p",
        });
        book.external_check = Some(ext);
        matrix.rows.push(Row {
            subject: "module".to_owned(),
            claim: "external_check".to_owned(),
            state: State::IdentityOnly,
            detail: "input hashes match; external completion is self-reported and not rechecked",
            semantic_profile: None,
            correspondence: None,
            assumed_clauses: Vec::new(),
            limiting_premises: Vec::new(),
            observation: None,
            negative_controls: None,
        });

        let rendering = project(
            &book,
            &matrix,
            Audience::Practitioner,
            &RenderingContext::default(),
        );

        let obs_item = rendering
            .items
            .iter()
            .find(|item| item.claim == "runtime_observation")
            .expect("obs item");
        assert!(obs_item
            .scope
            .non_established
            .iter()
            .any(|s| s.to_ascii_lowercase().contains("contrad")));

        let ctrl_item = rendering
            .items
            .iter()
            .find(|item| item.claim == "negative_controls")
            .expect("ctrl item");
        assert!(ctrl_item
            .scope
            .non_established
            .iter()
            .any(|s| s.to_ascii_lowercase().contains("weak")
                && s.to_ascii_lowercase().contains("surviv")));

        let ext_item = rendering
            .items
            .iter()
            .find(|item| item.claim == "external_check")
            .expect("ext item");
        assert_eq!(
            ext_item
                .external_check
                .as_ref()
                .map(|e| e.reported_outcome.as_str()),
            Some("failed")
        );
        assert!(ext_item
            .scope
            .non_established
            .iter()
            .any(|s| s.contains("failed") && s.contains("revalid")));
    }

    #[test]
    fn sanitize_relative_path_handles_windows_unc_and_control_chars() {
        assert_eq!(
            sanitize_relative_path(r"C:\Users\alice\repo\app.mm", "module.mm"),
            "app.mm"
        );
        assert_eq!(
            sanitize_relative_path(r"\\server\share\dir\app.mm", "module.mm"),
            "app.mm"
        );
        assert_eq!(sanitize_relative_path("C:\\", "module.mm"), "module.mm");
        assert_eq!(
            sanitize_relative_path("src/app.mm\nrm -rf /", "module.mm"),
            "module.mm"
        );
        assert_eq!(format_shell_arg("src/app.mm"), "src/app.mm");
        assert_eq!(format_shell_arg("my dir/app.mm"), "'my dir/app.mm'");
    }

    #[test]
    fn unchecked_row_reports_unchecked_freshness_even_when_claim_is_fresh() {
        let source = r#"
atom inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  effects: [];
  body: n + 1;
"#;
        let (mut book, mut matrix) = sample_book(source, "src/inc.mm");
        book.claims[0].freshness = Freshness::Fresh;
        let row = matrix
            .rows
            .iter_mut()
            .find(|r| r.claim == "source_to_solver_or_kernel_obligation")
            .expect("source row");
        row.state = State::Unchecked;

        let rendering = project(
            &book,
            &matrix,
            Audience::Machine,
            &RenderingContext::default(),
        );
        let item = rendering
            .items
            .iter()
            .find(|i| i.claim == "source_to_solver_or_kernel_obligation")
            .expect("source item");
        assert_eq!(item.state, State::Unchecked);
        assert_eq!(item.freshness.state, "unchecked");
    }

    #[test]
    fn parent_dir_input_omits_ambiguous_input_path_and_commands() {
        let source = r#"
atom inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  effects: [];
  body: n + 1;
"#;
        let (book, matrix) = sample_book(source, "../other/app.mm");
        let rendering = project(
            &book,
            &matrix,
            Audience::Practitioner,
            &RenderingContext::default(),
        );
        assert_eq!(rendering.subject_module, "app.mm");
        let input_artifact = rendering
            .artifacts
            .iter()
            .find(|a| a.id == "input")
            .expect("input artifact");
        assert!(input_artifact.path.is_none());
        for item in &rendering.items {
            for action in &item.presentation.next_actions {
                assert!(
                    action.command.is_none(),
                    "must not emit ambiguous command for parent-dir input: {:?}",
                    action.command
                );
            }
        }
    }

    #[test]
    fn verifier_policy_comes_only_from_recorded_certificate_version() {
        let source = r#"
atom inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  effects: [];
  body: n + 1;
"#;
        let (book, matrix) = sample_book(source, "src/inc.mm");
        let none_rendering = project(
            &book,
            &matrix,
            Audience::Machine,
            &RenderingContext::default(),
        );
        assert!(none_rendering.source.verifier_policy.is_none());

        let zero_rendering = project(
            &book,
            &matrix,
            Audience::Machine,
            &RenderingContext {
                verifier_policy_version: Some(0),
                ..RenderingContext::default()
            },
        );
        assert!(zero_rendering.source.verifier_policy.is_none());

        let legacy_rendering = project(
            &book,
            &matrix,
            Audience::Machine,
            &RenderingContext {
                verifier_policy_version: Some(70),
                ..RenderingContext::default()
            },
        );
        assert_eq!(
            legacy_rendering
                .source
                .verifier_policy
                .as_ref()
                .map(|p| p.version.as_str()),
            Some("70")
        );
    }
}
