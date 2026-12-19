//! Versioned transformation-edge vocabulary and fail-closed projections.
//!
//! This module is a projection layer only. It reclassifies edges already
//! disclosed by native object acceptance, semantic-contract sidecars and
//! chain-coverage cells. It does not change producer bytes, producer-internal
//! meaning, proof verdicts, acceptance decisions or machine-TV coverage.

use crate::{object_acceptance, semantic_contract, strict_json};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fmt;

pub const SCHEMA_VERSION: &str = "mumei.transformation-edge/v1";
pub const MAX_INPUT_BYTES: usize = 32_768;
pub const PROJECTION_BOUNDARY: &str = "transformation-edge projection metadata only: it reclassifies producer-disclosed edges without rerunning or upgrading verification, establishing semantic equivalence, validating all machine code, authenticating producers, or promoting certificates, acceptance or grades.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    Equivalence,
    Refinement,
    ConservativeApproximation,
    Identity,
    Observation,
}

impl RelationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Equivalence => "equivalence",
            Self::Refinement => "refinement",
            Self::ConservativeApproximation => "conservative_approximation",
            Self::Identity => "identity",
            Self::Observation => "observation",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EdgeStatus {
    Checked,
    Assumed,
    Unchecked,
    Unsupported,
    Inconsistent,
}

impl EdgeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::Assumed => "assumed",
            Self::Unchecked => "unchecked",
            Self::Unsupported => "unsupported",
            Self::Inconsistent => "inconsistent",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionSurface {
    NativeObjectAcceptance,
    SemanticContractSidecar,
    ChainCoverageMatrix,
    SourceHirCorrespondence,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecheckState {
    Available,
    Unavailable,
}

impl RecheckState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Unavailable => "unavailable",
        }
    }
}

fn required_nullable_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}

fn required_nullable_evidence<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<EvidenceReference>, D::Error> {
    Option::<EvidenceReference>::deserialize(deserializer)
}

fn required_when_present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .ok_or_else(|| serde::de::Error::custom("expected a string, not null"))
        .map(Some)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EdgeEndpoint {
    pub node: String,
    #[serde(deserialize_with = "required_nullable_string")]
    pub sha256: Option<String>,
    /// Opaque producer-disclosed output identity when it is not a sha256
    /// artifact digest (for example a logical obligation id). Explicit null
    /// means the source surface disclosed no separate identity.
    #[serde(deserialize_with = "required_nullable_string")]
    pub identity: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EvidenceReference {
    pub kind: String,
    pub sha256: String,
    pub entry: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BackendIdentity {
    pub toolchain: String,
    #[serde(deserialize_with = "required_nullable_string")]
    pub compiler_version: Option<String>,
    #[serde(deserialize_with = "required_nullable_string")]
    pub llvm_version: Option<String>,
    #[serde(deserialize_with = "required_nullable_string")]
    pub z3_version: Option<String>,
    #[serde(deserialize_with = "required_nullable_string")]
    pub target_triple: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConsumerRecheck {
    pub state: RecheckState,
    #[serde(deserialize_with = "required_nullable_string")]
    pub procedure: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LegacyVocabulary {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_when_present"
    )]
    pub relation: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_when_present"
    )]
    pub validation: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_when_present"
    )]
    pub result: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_when_present"
    )]
    pub status: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "required_when_present"
    )]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectionMetadata {
    pub surface: ProjectionSurface,
    pub surface_schema_version: String,
    pub legacy: LegacyVocabulary,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TransformationEdge {
    pub schema_version: String,
    pub edge_id: String,
    pub from: EdgeEndpoint,
    pub to: EdgeEndpoint,
    pub relation_kind: RelationKind,
    pub status: EdgeStatus,
    #[serde(deserialize_with = "required_nullable_string")]
    pub bounded_profile: Option<String>,
    #[serde(deserialize_with = "required_nullable_string")]
    pub input_domain: Option<String>,
    /// Pinned evidence report identity when the source surface discloses one.
    /// Explicit null means no single evidence artifact is bound to this edge.
    #[serde(deserialize_with = "required_nullable_evidence")]
    pub evidence: Option<EvidenceReference>,
    pub excluded_behavior: Vec<String>,
    pub assumptions: Vec<String>,
    pub backend: BackendIdentity,
    pub consumer_recheck: ConsumerRecheck,
    pub projection: ProjectionMetadata,
    pub boundary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepresentationError {
    InputTooLarge,
    InvalidShape,
    InvalidValue,
    InvalidDigest,
    InconsistentEdge,
}

impl fmt::Display for RepresentationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InputTooLarge => "transformation edge input exceeds size limit",
            Self::InvalidShape => "invalid transformation edge JSON shape",
            Self::InvalidValue => "invalid transformation edge field value",
            Self::InvalidDigest => "invalid transformation edge digest",
            Self::InconsistentEdge => "inconsistent transformation edge",
        })
    }
}

impl std::error::Error for RepresentationError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    UnsupportedVocabulary,
    NonTransformationCell,
    InconsistentInput,
}

impl fmt::Display for ProjectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::UnsupportedVocabulary => "unsupported transformation-edge vocabulary",
            Self::NonTransformationCell => {
                "chain coverage cell does not disclose a transformation edge"
            }
            Self::InconsistentInput => "inconsistent transformation-edge projection input",
        })
    }
}

impl std::error::Error for ProjectionError {}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn non_empty(value: &str) -> bool {
    !value.is_empty() && value.trim() == value
}

fn optional_non_empty(value: &Option<String>) -> bool {
    value.as_ref().is_none_or(|value| non_empty(value))
}

fn unique_non_empty(values: &[String]) -> bool {
    values.iter().all(|value| non_empty(value))
        && values.iter().collect::<HashSet<_>>().len() == values.len()
}

impl TransformationEdge {
    /// Validates representation and vocabulary combinations only. A valid edge
    /// is still projection metadata, not proof that the transformation held.
    pub fn validate(&self) -> Result<(), RepresentationError> {
        use RepresentationError::*;
        if self.schema_version != SCHEMA_VERSION
            || self.boundary != PROJECTION_BOUNDARY
            || !non_empty(&self.edge_id)
            || !non_empty(&self.from.node)
            || !non_empty(&self.to.node)
            || !non_empty(&self.backend.toolchain)
            || !non_empty(&self.consumer_recheck.reason)
            || !non_empty(&self.projection.surface_schema_version)
            || !optional_non_empty(&self.bounded_profile)
            || !optional_non_empty(&self.input_domain)
            || !optional_non_empty(&self.backend.compiler_version)
            || !optional_non_empty(&self.backend.llvm_version)
            || !optional_non_empty(&self.backend.z3_version)
            || !optional_non_empty(&self.backend.target_triple)
            || !optional_non_empty(&self.from.identity)
            || !optional_non_empty(&self.to.identity)
            || !unique_non_empty(&self.excluded_behavior)
            || !unique_non_empty(&self.assumptions)
        {
            return Err(InvalidValue);
        }
        for digest in [&self.from.sha256, &self.to.sha256].into_iter().flatten() {
            if !is_digest(digest) {
                return Err(InvalidDigest);
            }
        }
        if let Some(evidence) = &self.evidence {
            if !non_empty(&evidence.kind) || !non_empty(&evidence.entry) {
                return Err(InvalidValue);
            }
            if !is_digest(&evidence.sha256) {
                return Err(InvalidDigest);
            }
        }
        if (self.consumer_recheck.state == RecheckState::Available)
            != self.consumer_recheck.procedure.is_some()
        {
            return Err(InconsistentEdge);
        }
        if let Some(procedure) = &self.consumer_recheck.procedure {
            if !non_empty(procedure) {
                return Err(InvalidValue);
            }
        }
        let legacy = &self.projection.legacy;
        let legacy_values = [
            legacy.relation.as_ref(),
            legacy.validation.as_ref(),
            legacy.result.as_ref(),
            legacy.status.as_ref(),
            legacy.reason.as_ref(),
        ];
        if legacy_values.iter().all(|value| value.is_none()) {
            return Err(InconsistentEdge);
        }
        if legacy_values
            .iter()
            .flatten()
            .any(|value| !non_empty(value))
        {
            return Err(InvalidValue);
        }
        if self.status == EdgeStatus::Unsupported {
            let explains_unsupported = self
                .excluded_behavior
                .iter()
                .chain(self.assumptions.iter())
                .chain(legacy_values.iter().flatten().copied())
                .any(|value| {
                    value.contains("unsupported")
                        || value.contains("outside_profile")
                        || value.contains("not_applicable")
                });
            if !explains_unsupported {
                return Err(InconsistentEdge);
            }
        }
        if self.status == EdgeStatus::Inconsistent
            && !self
                .excluded_behavior
                .iter()
                .chain(self.assumptions.iter())
                .chain(legacy_values.iter().flatten().copied())
                .any(|value| value.contains("inconsistent"))
        {
            return Err(InconsistentEdge);
        }
        Ok(())
    }
}

fn is_json_object(bytes: &[u8]) -> bool {
    bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{')
}

pub fn decode(bytes: &[u8]) -> Result<TransformationEdge, RepresentationError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(RepresentationError::InputTooLarge);
    }
    if !is_json_object(bytes) {
        return Err(RepresentationError::InvalidShape);
    }
    let strict_root = strict_json::parse(bytes).map_err(|_| RepresentationError::InvalidShape)?;
    strict_json::reject_unrepresentable_integers(&strict_root)
        .map_err(|_| RepresentationError::InvalidShape)?;
    let edge: TransformationEdge =
        serde_json::from_slice(bytes).map_err(|_| RepresentationError::InvalidShape)?;
    edge.validate()?;
    Ok(edge)
}

fn endpoint(node: &str, sha256: Option<String>) -> EdgeEndpoint {
    EdgeEndpoint {
        node: node.to_owned(),
        sha256,
        identity: None,
    }
}

fn output_endpoint(node: &str, output_identity: Option<String>) -> EdgeEndpoint {
    match output_identity {
        Some(identity) if is_digest(&identity) => endpoint(node, Some(identity)),
        Some(identity) => EdgeEndpoint {
            node: node.to_owned(),
            sha256: None,
            identity: Some(identity),
        },
        None => endpoint(node, None),
    }
}

fn unsupported_or_outside(value: &str) -> bool {
    value == "unsupported"
        || value.starts_with("unsupported_")
        || value.contains("outside_profile")
        || value.contains("not_applicable")
}

const CHECKED_VALIDATIONS: &[&str] = &[
    "checked_hir_llvm_model_correspondence",
    "checked_llvm_ir_object_model_correspondence",
    "checked_object_link_correspondence",
    "checked_source_machine_tv_within_profile",
];

fn validation_status(
    validation: &str,
    result: Option<&str>,
    surface: ProjectionSurface,
) -> Result<EdgeStatus, ProjectionError> {
    for value in [Some(validation), result].into_iter().flatten() {
        if unsupported_or_outside(value) {
            return Ok(EdgeStatus::Unsupported);
        }
    }
    for value in [Some(validation), result].into_iter().flatten() {
        if value.contains("inconsistent") {
            return Ok(EdgeStatus::Inconsistent);
        }
    }
    if surface == ProjectionSurface::SemanticContractSidecar
        && validation == "disclosed_not_independently_validated"
    {
        return Ok(EdgeStatus::Assumed);
    }
    let known_unchecked = validation == "unchecked_not_translation_validated"
        || (surface == ProjectionSurface::SemanticContractSidecar
            && matches!(
                validation,
                "compiler_local_fingerprint_not_equivalence" | "not_executed_by_extractor"
            ));
    if known_unchecked || result.is_some_and(|value| value.starts_with("unchecked")) {
        return Ok(EdgeStatus::Unchecked);
    }
    if CHECKED_VALIDATIONS.contains(&validation) {
        if surface == ProjectionSurface::SemanticContractSidecar {
            // In semantic contracts these strings name the validation method
            // the native profile declares; the sidecar carries no per-edge
            // outcome. Object-acceptance descriptors carry the outcome in
            // `result` or the validated source-machine-TV consistency rule.
            return Ok(EdgeStatus::Unchecked);
        }
        if result.is_none_or(|value| value == "checked_correspondence") {
            return Ok(EdgeStatus::Checked);
        }
    }
    Err(ProjectionError::UnsupportedVocabulary)
}

fn object_relation_kind(relation: &str) -> Result<RelationKind, ProjectionError> {
    match relation {
        "machine_code_translation_validation" => Ok(RelationKind::Equivalence),
        "llc_instruction_selection_register_allocation" | "existing_llvm_emitter" => {
            Ok(RelationKind::Refinement)
        }
        "static_link_relocation_placement" => Ok(RelationKind::ConservativeApproximation),
        _ => Err(ProjectionError::UnsupportedVocabulary),
    }
}

fn semantic_relation_kind(relation: &str) -> Result<RelationKind, ProjectionError> {
    match relation {
        "checked_parse_comparison_chains_to_conjunction" => Ok(RelationKind::Identity),
        "requires_implies_ensures_single_postcondition_obligation" => Ok(RelationKind::Equivalence),
        "translator_ir_lowering" => Ok(RelationKind::ConservativeApproximation),
        "existing_hir_lowering" | "existing_mir_lowering" | "existing_llvm_emitter" => {
            Ok(RelationKind::Refinement)
        }
        "machine_code_translation_validation" => Ok(RelationKind::Equivalence),
        "llc_instruction_selection_register_allocation" => Ok(RelationKind::Refinement),
        "static_link_relocation_placement" => Ok(RelationKind::ConservativeApproximation),
        _ => Err(ProjectionError::UnsupportedVocabulary),
    }
}

fn edge_id(surface: ProjectionSurface, from: &str, to: &str, relation: &str) -> String {
    let surface = match surface {
        ProjectionSurface::NativeObjectAcceptance => "native_object_acceptance",
        ProjectionSurface::SemanticContractSidecar => "semantic_contract_sidecar",
        ProjectionSurface::ChainCoverageMatrix => "chain_coverage_matrix",
        ProjectionSurface::SourceHirCorrespondence => "source_hir_correspondence",
    };
    format!("{surface}:{from}->{to}:{relation}")
}

fn object_endpoint(
    descriptor: &object_acceptance::ObjectAcceptanceDescriptor,
    node: &str,
) -> EdgeEndpoint {
    let sha256 = match node {
        "llvm_ir" => Some(descriptor.llvm_sha256.clone()),
        "object_code" => Some(descriptor.object_sha256.clone()),
        _ => None,
    };
    endpoint(node, sha256)
}

fn object_output_endpoint(
    descriptor: &object_acceptance::ObjectAcceptanceDescriptor,
    edge: &object_acceptance::TransformationEdge,
) -> EdgeEndpoint {
    if edge.output_identity.is_some() {
        return output_endpoint(&edge.to, edge.output_identity.clone());
    }
    object_endpoint(descriptor, &edge.to)
}

fn finish_edge(edge: TransformationEdge) -> Result<TransformationEdge, ProjectionError> {
    edge.validate()
        .map_err(|_| ProjectionError::InconsistentInput)?;
    Ok(edge)
}

/// Projects one already validated object-acceptance transformation edge. The
/// descriptor supplies only the profile/domain/backend context it actually
/// records; absent producer versions stay explicit nulls.
pub fn project_object_acceptance_edge(
    descriptor: &object_acceptance::ObjectAcceptanceDescriptor,
    edge: &object_acceptance::TransformationEdge,
) -> Result<TransformationEdge, ProjectionError> {
    if !descriptor
        .object_translation
        .transformations
        .iter()
        .any(|candidate| candidate == edge)
    {
        return Err(ProjectionError::InconsistentInput);
    }
    let relation_kind = object_relation_kind(&edge.relation)?;
    let status = validation_status(
        &edge.validation,
        edge.result.as_deref(),
        ProjectionSurface::NativeObjectAcceptance,
    )?;
    finish_edge(TransformationEdge {
        schema_version: SCHEMA_VERSION.to_owned(),
        edge_id: edge_id(
            ProjectionSurface::NativeObjectAcceptance,
            &edge.from,
            &edge.to,
            &edge.relation,
        ),
        from: object_endpoint(descriptor, &edge.from),
        to: object_output_endpoint(descriptor, edge),
        relation_kind,
        status,
        bounded_profile: Some(descriptor.scope.clone()),
        input_domain: Some(descriptor.input_domain.clone()),
        evidence: None,
        excluded_behavior: descriptor.checks_not_performed.clone(),
        assumptions: vec![
            format!(
                "register_convention_assumed:{}",
                descriptor.register_convention_assumed
            ),
            "producer_authenticity_unverified".to_owned(),
            "descriptor_authenticity_unverified".to_owned(),
        ],
        backend: BackendIdentity {
            toolchain: "mumei-native-object-acceptance".to_owned(),
            compiler_version: None,
            llvm_version: None,
            z3_version: descriptor.producer_z3_version.clone(),
            target_triple: None,
        },
        consumer_recheck: ConsumerRecheck {
            state: RecheckState::Available,
            procedure: Some(
                "mumei native-bundle recheck-object-acceptance <bundle> <source> <descriptor> --expected-build-id <trusted-id> --json"
                    .to_owned(),
            ),
            reason: "rechecks the bounded object acceptance route; it does not validate ABI, runtime, OS, loader or all machine code".to_owned(),
        },
        projection: ProjectionMetadata {
            surface: ProjectionSurface::NativeObjectAcceptance,
            surface_schema_version: descriptor.schema_version.clone(),
            legacy: LegacyVocabulary {
                relation: Some(edge.relation.clone()),
                validation: Some(edge.validation.clone()),
                result: edge.result.clone(),
                status: None,
                reason: None,
            },
        },
        boundary: PROJECTION_BOUNDARY.to_owned(),
    })
}

fn semantic_input_endpoint(
    contract: &semantic_contract::SemanticContract,
    node: &str,
) -> EdgeEndpoint {
    let sha256 = match node {
        "source_text" => Some(contract.source_sha256.clone()),
        "specification" => Some(contract.specification_sha256.clone()),
        "hir" => Some(contract.hir.sha256.clone()),
        "mir" => Some(contract.mir.sha256.clone()),
        _ => None,
    };
    endpoint(node, sha256)
}

fn semantic_input_domain(contract: &semantic_contract::SemanticContract) -> Option<String> {
    contract
        .assumptions
        .first()
        .map(|assumption| (*assumption).to_owned())
}

/// Projects every transformation edge in a validated object-acceptance
/// descriptor. The output order is the descriptor's own edge order.
pub fn project_object_acceptance(
    descriptor: &object_acceptance::ObjectAcceptanceDescriptor,
) -> Result<Vec<TransformationEdge>, ProjectionError> {
    descriptor
        .object_translation
        .transformations
        .iter()
        .map(|edge| project_object_acceptance_edge(descriptor, edge))
        .collect()
}

/// Projects one edge disclosed by a semantic-contract sidecar. The recheck is
/// unavailable at edge level because sidecar rechecks cover hash binding and
/// fresh source obligations, not transformation correspondence.
pub fn project_semantic_contract_edge(
    contract: &semantic_contract::SemanticContract,
    edge: &semantic_contract::TransformationRelation,
) -> Result<TransformationEdge, ProjectionError> {
    if !contract.transformations.iter().any(|candidate| {
        candidate.from == edge.from
            && candidate.to == edge.to
            && candidate.relation == edge.relation
            && candidate.validation == edge.validation
            && candidate.output_identity == edge.output_identity
    }) {
        return Err(ProjectionError::InconsistentInput);
    }
    let relation_kind = semantic_relation_kind(edge.relation)?;
    let status = validation_status(
        edge.validation,
        None,
        ProjectionSurface::SemanticContractSidecar,
    )?;
    finish_edge(TransformationEdge {
        schema_version: SCHEMA_VERSION.to_owned(),
        edge_id: edge_id(
            ProjectionSurface::SemanticContractSidecar,
            edge.from,
            edge.to,
            edge.relation,
        ),
        from: semantic_input_endpoint(contract, edge.from),
        to: output_endpoint(edge.to, edge.output_identity.clone()),
        relation_kind,
        status,
        bounded_profile: Some(contract.profile.to_owned()),
        input_domain: semantic_input_domain(contract),
        evidence: None,
        excluded_behavior: contract
            .exclusions
            .iter()
            .map(|exclusion| (*exclusion).to_owned())
            .collect(),
        assumptions: contract
            .assumptions
            .iter()
            .map(|assumption| (*assumption).to_owned())
            .collect(),
        backend: BackendIdentity {
            toolchain: "mumei-compiler".to_owned(),
            compiler_version: Some(contract.compiler_version.to_owned()),
            llvm_version: None,
            z3_version: None,
            target_triple: contract.requested_target_triple.clone(),
        },
        consumer_recheck: ConsumerRecheck {
            state: RecheckState::Unavailable,
            procedure: None,
            reason: "semantic-contract sidecar rechecks hash binding and fresh source obligations only; transformation correspondence remains unavailable at edge level".to_owned(),
        },
        projection: ProjectionMetadata {
            surface: ProjectionSurface::SemanticContractSidecar,
            surface_schema_version: contract.schema_version.to_owned(),
            legacy: LegacyVocabulary {
                relation: Some(edge.relation.to_owned()),
                validation: Some(edge.validation.to_owned()),
                result: None,
                status: None,
                reason: None,
            },
        },
        boundary: PROJECTION_BOUNDARY.to_owned(),
    })
}

/// Projects every transformation relation disclosed by a semantic-contract
/// sidecar, preserving sidecar order and the sidecar's unchecked/assumed
/// boundary.
pub fn project_semantic_contract(
    contract: &semantic_contract::SemanticContract,
) -> Result<Vec<TransformationEdge>, ProjectionError> {
    contract
        .transformations
        .iter()
        .map(|edge| project_semantic_contract_edge(contract, edge))
        .collect()
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChainCoverageLegacyStatus {
    Verified,
    Unknown,
    Unchecked,
    NotApplicable,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChainCoverageCell {
    pub status: ChainCoverageLegacyStatus,
    pub reason: String,
    pub evidence: Option<EvidenceReference>,
    pub profile: Option<String>,
    pub domain: Option<serde_json::Value>,
    pub z3_version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainCoverageContext {
    pub matrix_schema_version: String,
    pub llvm_version: String,
    pub target_triple: String,
}

fn chain_edge_spec(
    cell_name: &str,
) -> Result<(&'static str, &'static str, RelationKind), ProjectionError> {
    match cell_name {
        "source" => Err(ProjectionError::NonTransformationCell),
        "hir_mir" => Ok(("hir", "mir", RelationKind::Identity)),
        "llvm_tv" => Ok(("source_atom", "llvm_ir", RelationKind::Equivalence)),
        "machine_lift" => Ok(("source_atom", "machine_code", RelationKind::Equivalence)),
        "independent_semantics" => Ok((
            "machine_code",
            "instruction_observables",
            RelationKind::Observation,
        )),
        "native_acceptance" => Ok(("llvm_ir", "object_code", RelationKind::Refinement)),
        _ => Err(ProjectionError::UnsupportedVocabulary),
    }
}

fn chain_legacy_status_name(status: ChainCoverageLegacyStatus) -> &'static str {
    match status {
        ChainCoverageLegacyStatus::Verified => "verified",
        ChainCoverageLegacyStatus::Unknown => "unknown",
        ChainCoverageLegacyStatus::Unchecked => "unchecked",
        ChainCoverageLegacyStatus::NotApplicable => "not_applicable",
    }
}

fn domain_string(domain: &Option<serde_json::Value>) -> Option<String> {
    domain.as_ref().and_then(|value| match value {
        serde_json::Value::String(value) => Some(value.clone()),
        other => serde_json::to_string(other).ok(),
    })
}

/// Projects one public chain-coverage cell shape without changing the matrix
/// producer. The `source` cell is pinned source-proof evidence rather than a
/// transformation edge, so it is rejected instead of fabricating a relation.
/// Verified transformation cells are checked only within their own recorded
/// scope.
pub fn project_chain_coverage_cell(
    cell_name: &str,
    cell: &ChainCoverageCell,
    context: &ChainCoverageContext,
) -> Result<TransformationEdge, ProjectionError> {
    let (from, to, relation_kind) = chain_edge_spec(cell_name)?;
    if !non_empty(&cell.reason)
        || !optional_non_empty(&cell.profile)
        || !optional_non_empty(&cell.z3_version)
        || context.matrix_schema_version != "mumei.chain-coverage/v1"
        || !non_empty(&context.llvm_version)
        || !non_empty(&context.target_triple)
        || cell.evidence.as_ref().is_some_and(|evidence| {
            !non_empty(&evidence.kind)
                || !non_empty(&evidence.entry)
                || !is_digest(&evidence.sha256)
        })
    {
        return Err(ProjectionError::InconsistentInput);
    }
    let legacy_status = chain_legacy_status_name(cell.status);
    let status = match cell.status {
        ChainCoverageLegacyStatus::Verified => EdgeStatus::Checked,
        ChainCoverageLegacyStatus::Unknown | ChainCoverageLegacyStatus::Unchecked => {
            EdgeStatus::Unchecked
        }
        ChainCoverageLegacyStatus::NotApplicable => EdgeStatus::Unsupported,
    };
    if status == EdgeStatus::Checked
        && (cell.evidence.is_none() || cell.profile.is_none() || cell.domain.is_none())
    {
        return Err(ProjectionError::InconsistentInput);
    }
    let excluded_behavior = if status == EdgeStatus::Unsupported {
        vec![cell.reason.clone()]
    } else {
        Vec::new()
    };
    finish_edge(TransformationEdge {
        schema_version: SCHEMA_VERSION.to_owned(),
        edge_id: edge_id(
            ProjectionSurface::ChainCoverageMatrix,
            from,
            to,
            cell_name,
        ),
        from: endpoint(from, None),
        to: endpoint(to, None),
        relation_kind,
        status,
        bounded_profile: cell.profile.clone(),
        input_domain: domain_string(&cell.domain),
        evidence: cell.evidence.clone(),
        excluded_behavior,
        assumptions: vec![
            "matrix_producer_authenticity_unverified".to_owned(),
            "pinned_evidence_producer_authenticity_unverified".to_owned(),
        ],
        backend: BackendIdentity {
            toolchain: "mumei-native-chain".to_owned(),
            compiler_version: None,
            llvm_version: Some(context.llvm_version.clone()),
            z3_version: cell.z3_version.clone(),
            target_triple: Some(context.target_triple.clone()),
        },
        consumer_recheck: ConsumerRecheck {
            state: RecheckState::Unavailable,
            procedure: None,
            reason: "chain coverage summarizes pinned evidence and does not itself provide a consumer-side recheck procedure for the projected edge".to_owned(),
        },
        projection: ProjectionMetadata {
            surface: ProjectionSurface::ChainCoverageMatrix,
            surface_schema_version: context.matrix_schema_version.clone(),
            legacy: LegacyVocabulary {
                relation: None,
                validation: None,
                result: None,
                status: Some(legacy_status.to_owned()),
                reason: Some(cell.reason.clone()),
            },
        },
        boundary: PROJECTION_BOUNDARY.to_owned(),
    })
}

#[cfg(test)]
mod tests;
