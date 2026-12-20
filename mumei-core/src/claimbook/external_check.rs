use crate::native_bundle::{is_digest, sha256};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum ClaimSchema {
    #[serde(rename = "mumei.external-check-claim/v1")]
    V1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
struct Digest(String);

impl TryFrom<String> for Digest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_digest(&value) {
            return Err("invalid SHA-256 digest");
        }
        Ok(Self(value))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalCheckClaim(ClaimWire);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimWire {
    schema: ClaimSchema,
    check: ExternalCheckKind,
    freshness_key: FreshnessKey,
    provenance: Provenance,
    reported_outcome: ReportedOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalCheckKind {
    TranslatorAcceptance,
}

impl ExternalCheckKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::TranslatorAcceptance => "translator_acceptance",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FreshnessKey {
    artifact_sha256: Digest,
    toolchain_sha256: Digest,
    options_sha256: Digest,
    profile_sha256: Digest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    report_sha256: Digest,
}

impl Provenance {
    pub(super) fn report_sha256(&self) -> &str {
        &self.report_sha256.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportedOutcome {
    Passed,
    Failed,
    Inconclusive,
}

impl ReportedOutcome {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
        }
    }
}

pub struct CurrentInputs<'a> {
    pub artifact: &'a [u8],
    pub toolchain: &'a [u8],
    pub options: &'a [u8],
    pub profile: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessDimension {
    Artifact,
    Toolchain,
    Options,
    Profile,
}

impl FreshnessDimension {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Artifact => "artifact",
            Self::Toolchain => "toolchain",
            Self::Options => "options",
            Self::Profile => "profile",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExternalCheckProjection {
    FreshnessOnly {
        check: ExternalCheckKind,
        provenance: Provenance,
        reported_outcome: ReportedOutcome,
    },
    Stale {
        check: ExternalCheckKind,
        changed_dimensions: Vec<FreshnessDimension>,
    },
}

impl ExternalCheckClaim {
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        crate::strict_json::decode_generated(bytes)
            .map(Self)
            .map_err(|_| "invalid external check claim")
    }

    pub fn project(self, inputs: CurrentInputs<'_>) -> ExternalCheckProjection {
        let Self(claim) = self;
        let changed_dimensions = [
            (
                FreshnessDimension::Artifact,
                claim.freshness_key.artifact_sha256,
                inputs.artifact,
            ),
            (
                FreshnessDimension::Toolchain,
                claim.freshness_key.toolchain_sha256,
                inputs.toolchain,
            ),
            (
                FreshnessDimension::Options,
                claim.freshness_key.options_sha256,
                inputs.options,
            ),
            (
                FreshnessDimension::Profile,
                claim.freshness_key.profile_sha256,
                inputs.profile,
            ),
        ]
        .into_iter()
        .filter_map(|(dimension, expected, bytes)| {
            (expected.0 != sha256(bytes)).then_some(dimension)
        })
        .collect::<Vec<_>>();
        if changed_dimensions.is_empty() {
            // Matching bytes do not re-run the checker or grant verdict authority.
            ExternalCheckProjection::FreshnessOnly {
                check: claim.check,
                provenance: claim.provenance,
                reported_outcome: claim.reported_outcome,
            }
        } else {
            ExternalCheckProjection::Stale {
                check: claim.check,
                changed_dimensions,
            }
        }
    }
}
