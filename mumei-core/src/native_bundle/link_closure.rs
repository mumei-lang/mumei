//! Vocabulary for the opt-in multifile native link report.

use serde::Serialize;

pub const SCHEMA: &str = "mumei.native-link-closure/v1";
pub const PROFILE: &str = "mumei.native-multifile-no-external-effects/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkCheck {
    Checked,
    Inconsistent,
    Unchecked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkOutcome {
    Accepted,
    Rejected,
    Inconclusive,
}

#[derive(Serialize)]
pub struct LinkClosureReport<'a> {
    pub schema_version: &'static str,
    pub profile: &'static str,
    pub build_id: &'a str,
    pub outcome: LinkOutcome,
    pub module_verified: bool,
    pub linked_verified: bool,
    pub dependency_freshness: LinkCheck,
    pub effect_closure: LinkCheck,
    pub contract_coherence: LinkCheck,
    pub runtime_region_isolation: LinkCheck,
    pub reason: Option<String>,
}

impl<'a> LinkClosureReport<'a> {
    pub fn new(build_id: &'a str) -> Self {
        Self {
            schema_version: SCHEMA,
            profile: PROFILE,
            build_id,
            outcome: LinkOutcome::Inconclusive,
            module_verified: false,
            linked_verified: false,
            dependency_freshness: LinkCheck::Unchecked,
            effect_closure: LinkCheck::Unchecked,
            contract_coherence: LinkCheck::Unchecked,
            runtime_region_isolation: LinkCheck::Unchecked,
            reason: None,
        }
    }
}
