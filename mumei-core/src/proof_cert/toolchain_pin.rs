use super::ProofCertificate;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

const PIN_SCHEMA: &str = "mumei.toolchain-pin/v1";

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolchainPin {
    schema: String,
    #[serde(default, deserialize_with = "present")]
    mumei_version: Option<String>,
    #[serde(default, deserialize_with = "present")]
    z3_version: Option<String>,
    #[serde(default, deserialize_with = "present")]
    verifier_policy_version: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    core_git_commit: Option<String>,
    #[serde(default, deserialize_with = "present")]
    core_build_profile: Option<String>,
    #[serde(default, deserialize_with = "present")]
    core_target_triple: Option<String>,
    #[serde(default, deserialize_with = "present")]
    std_tree_digest: Option<String>,
}

#[derive(Serialize)]
pub struct ObservedToolchain<'a> {
    pub mumei_version: Option<&'a str>,
    pub z3_version: Option<&'a str>,
    pub verifier_policy_version: Option<u32>,
    pub core_git_commit: Option<&'a str>,
    pub core_build_profile: Option<&'a str>,
    pub core_target_triple: Option<&'a str>,
    pub std_tree_digest: Option<&'a str>,
}

#[derive(Serialize)]
pub struct ToolchainPinMismatch {
    pub field: &'static str,
    pub expected: Value,
    pub observed: Value,
}

impl<'a> From<&'a ProofCertificate> for ObservedToolchain<'a> {
    fn from(cert: &'a ProofCertificate) -> Self {
        let core = cert.core_build_identity.as_ref();
        Self {
            mumei_version: recorded(&cert.mumei_version),
            z3_version: recorded(&cert.z3_version),
            verifier_policy_version: (cert.verifier_policy_version != 0)
                .then_some(cert.verifier_policy_version),
            core_git_commit: core.and_then(|id| recorded(id.git_commit.as_deref()?)),
            core_build_profile: core.and_then(|id| recorded(&id.build_profile)),
            core_target_triple: core.and_then(|id| recorded(id.target_triple.as_deref()?)),
            std_tree_digest: cert.std_tree_digest.as_deref().and_then(recorded),
        }
    }
}

fn recorded(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value)
}

fn lower_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl ToolchainPin {
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return Err("toolchain pin must be a JSON object");
        }
        let pin: Self = serde_json::from_slice(bytes).map_err(|_| "invalid toolchain pin JSON")?;
        if pin.schema != PIN_SCHEMA {
            return Err("unsupported toolchain pin schema");
        }
        let strings = [
            &pin.mumei_version,
            &pin.z3_version,
            &pin.core_git_commit,
            &pin.core_build_profile,
            &pin.core_target_triple,
            &pin.std_tree_digest,
        ];
        if pin.verifier_policy_version.is_none() && strings.iter().all(|value| value.is_none()) {
            return Err("toolchain pin must specify at least one expected field");
        }
        if strings
            .into_iter()
            .flatten()
            .any(|value| recorded(value).is_none())
            || pin
                .core_git_commit
                .as_deref()
                .is_some_and(|value| !matches!(value.len(), 40 | 64) || !lower_hex(value))
            || pin
                .std_tree_digest
                .as_deref()
                .is_some_and(|value| value.len() != 64 || !lower_hex(value))
        {
            return Err("invalid toolchain pin value");
        }
        Ok(pin)
    }

    pub fn mismatches(&self, observed: &ObservedToolchain<'_>) -> Vec<ToolchainPinMismatch> {
        let mut mismatches = Vec::new();
        macro_rules! compare {
            ($field:ident, $expected:expr) => {
                if let Some(expected) = $expected {
                    if observed.$field != Some(expected) {
                        mismatches.push(ToolchainPinMismatch {
                            field: stringify!($field),
                            expected: Value::from(expected),
                            observed: observed.$field.map_or(Value::Null, Value::from),
                        });
                    }
                }
            };
        }
        compare!(mumei_version, self.mumei_version.as_deref());
        compare!(z3_version, self.z3_version.as_deref());
        compare!(verifier_policy_version, self.verifier_policy_version);
        compare!(core_git_commit, self.core_git_commit.as_deref());
        compare!(core_build_profile, self.core_build_profile.as_deref());
        compare!(core_target_triple, self.core_target_triple.as_deref());
        compare!(std_tree_digest, self.std_tree_digest.as_deref());
        mismatches
    }
}
