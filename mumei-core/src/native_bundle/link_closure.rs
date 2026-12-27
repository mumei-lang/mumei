//! Vocabulary for the opt-in multifile native link report.

use super::{is_digest, BundleError};
use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::{fmt, marker::PhantomData};

pub const SCHEMA: &str = "mumei.native-link-closure/v1";
pub const PROFILE: &str = "mumei.native-multifile-no-external-effects/v1";
pub const PROFILE_PROVIDED_EFFECTS: &str = "mumei.native-multifile-provided-effects/v1";
pub const PROFILE_INDEPENDENT_UNITS: &str = "mumei.native-independent-units/v1";
pub const PROVIDER_CONTRACT_SCHEMA: &str = "mumei.native-link-provider-contract/v1";

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LinkProviderContract {
    pub schema_version: String,
    #[serde(deserialize_with = "deserialize_effects")]
    pub provided_effects: Vec<ProvidedEffect>,
    #[serde(default)]
    pub provided_symbols: Vec<String>,
    #[serde(default)]
    pub provided_resources: Vec<String>,
    #[serde(
        default,
        deserialize_with = "optional_field",
        skip_serializing_if = "Option::is_none"
    )]
    pub runtime_source_sha256: Option<String>,
    #[serde(
        default,
        deserialize_with = "optional_policy",
        skip_serializing_if = "Option::is_none"
    )]
    pub region_isolation: Option<RegionIsolationPolicy>,
}

fn optional_field<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn deserialize_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}

#[derive(Deserialize)]
#[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
struct ObjectOnly<T>(#[serde(deserialize_with = "deserialize_object")] T);

fn deserialize_effects<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ProvidedEffect>, D::Error> {
    Vec::<ObjectOnly<ProvidedEffect>>::deserialize(deserializer).map(|effects| {
        effects
            .into_iter()
            .map(|ObjectOnly(effect)| effect)
            .collect()
    })
}

fn optional_policy<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<RegionIsolationPolicy>, D::Error> {
    deserialize_object(deserializer).map(Some)
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProvidedEffect {
    pub effect: String,
    pub provider_kind: ProviderKind,
    pub symbols: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Host,
    EmbeddedRuntime,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegionIsolationPolicy {
    #[serde(default)]
    pub runtime_owned_symbols: Vec<String>,
    #[serde(default)]
    pub runtime_owned_sections: Vec<String>,
    #[serde(default)]
    pub forbidden_symbol_prefixes: Vec<String>,
    #[serde(default)]
    pub allow_module_writable_data: bool,
}

impl LinkProviderContract {
    pub fn decode(bytes: &[u8]) -> Result<Self, BundleError> {
        let ObjectOnly(contract) = serde_json::from_slice::<ObjectOnly<Self>>(bytes)
            .map_err(|_| BundleError("invalid native link provider contract JSON"))?;
        contract.validate()?;
        Ok(contract)
    }

    pub fn validate(&self) -> Result<(), BundleError> {
        if self.schema_version != PROVIDER_CONTRACT_SCHEMA {
            return Err(BundleError(
                "unsupported native link provider contract schema",
            ));
        }
        if self
            .runtime_source_sha256
            .as_deref()
            .is_some_and(|digest| !is_digest(digest))
        {
            return Err(BundleError("invalid native link provider runtime digest"));
        }
        let mut effects = std::collections::BTreeSet::new();
        for provided in &self.provided_effects {
            if provided.effect.is_empty() || !effects.insert(provided.effect.as_str()) {
                return Err(BundleError(
                    "empty or duplicate effect in native link provider contract",
                ));
            }
            match provided.provider_kind {
                ProviderKind::Host if provided.symbols.is_empty() => {
                    return Err(BundleError("host effect provider requires a symbol"));
                }
                ProviderKind::EmbeddedRuntime if self.runtime_source_sha256.is_none() => {
                    return Err(BundleError(
                        "embedded runtime effect provider requires a digest",
                    ));
                }
                _ => {}
            }
        }
        let region_names = self.region_isolation.iter().flat_map(|policy| {
            policy
                .runtime_owned_symbols
                .iter()
                .chain(&policy.runtime_owned_sections)
                .chain(&policy.forbidden_symbol_prefixes)
        });
        if self
            .provided_symbols
            .iter()
            .chain(&self.provided_resources)
            .chain(
                self.provided_effects
                    .iter()
                    .flat_map(|provided| &provided.symbols),
            )
            .chain(region_names)
            .any(String::is_empty)
        {
            return Err(BundleError("empty name in native link provider contract"));
        }
        Ok(())
    }
}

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
    /// Reported only for independently built units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loader_closure: Option<LinkCheck>,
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
            loader_closure: None,
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn parse(fields: Value) -> Result<LinkProviderContract, serde_json::Error> {
        let mut input = json!({"schema_version": PROVIDER_CONTRACT_SCHEMA, "provided_effects": []});
        input
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        serde_json::from_value(input)
    }

    #[test]
    fn minimal_contract_round_trips_with_safe_defaults() {
        let contract = parse(json!({"region_isolation": {}})).unwrap();
        contract.validate().unwrap();
        assert!(contract.provided_symbols.is_empty());
        assert!(contract.provided_resources.is_empty());
        assert!(contract.runtime_source_sha256.is_none());
        let policy = contract.region_isolation.as_ref().unwrap();
        assert!(!policy.allow_module_writable_data);
        assert!(policy.runtime_owned_sections.is_empty());
        assert!(policy.runtime_owned_symbols.is_empty());
        assert!(policy.forbidden_symbol_prefixes.is_empty());
        let encoded = serde_json::to_value(contract).unwrap();
        assert!(encoded.get("runtime_source_sha256").is_none());
        let decoded: LinkProviderContract = serde_json::from_value(encoded).unwrap();
        decoded.validate().unwrap();
    }

    #[test]
    fn provider_contract_validates_effect_implementation_and_unique_names() {
        let host = json!({"effect": "Vault", "provider_kind": "host", "symbols": ["host_vault"]});
        let embedded =
            json!({"effect": "Runtime", "provider_kind": "embedded_runtime", "symbols": []});
        assert!(parse(json!({
            "provided_effects": [host, embedded],
            "runtime_source_sha256": "a".repeat(64),
        }))
        .unwrap()
        .validate()
        .is_ok());
        for fields in [
            json!({"schema_version": "wrong"}),
            json!({"provided_effects": [host, host]}),
            json!({"provided_effects": [
                host, {"effect": "Vault", "provider_kind": "host", "symbols": ["other"]}
            ]}),
            json!({"provided_effects": [{"effect": "", "provider_kind": "host", "symbols": ["host_vault"]}]}),
            json!({"provided_effects": [{"effect": "Vault", "provider_kind": "host", "symbols": []}]}),
            json!({"provided_effects": [{"effect": "Vault", "provider_kind": "host", "symbols": [""]}]}),
            json!({"provided_effects": [embedded]}),
            json!({"runtime_source_sha256": "A".repeat(64)}),
            json!({"provided_symbols": [""]}),
            json!({"provided_resources": [""]}),
            json!({"region_isolation": {"runtime_owned_symbols": [""]}}),
            json!({"region_isolation": {"runtime_owned_sections": [""]}}),
            json!({"region_isolation": {"forbidden_symbol_prefixes": [""]}}),
        ] {
            assert!(
                parse(fields.clone()).unwrap().validate().is_err(),
                "{fields}"
            );
        }
    }

    #[test]
    fn provider_contract_rejects_unknown_fields_and_invalid_optional_values() {
        for fields in [
            json!({"extra": true}),
            json!({"provided_effects": [{"effect": "Vault", "provider_kind": "other", "symbols": ["host_vault"]}]}),
            json!({"provided_effects": [{"effect": "Vault", "provider_kind": "host", "symbols": ["host_vault"], "extra": true}]}),
            json!({"region_isolation": {"extra": true}}),
            json!({"region_isolation": null}),
            json!({"runtime_source_sha256": null}),
        ] {
            assert!(parse(fields.clone()).is_err(), "{fields}");
        }
    }

    #[test]
    fn provider_contract_decoder_requires_objects_with_no_duplicate_keys() {
        for input in [
            json!([PROVIDER_CONTRACT_SCHEMA, [], [], []]).to_string(),
            json!({
                "schema_version": PROVIDER_CONTRACT_SCHEMA,
                "provided_effects": [["Vault", "host", ["host_vault"]]],
            })
            .to_string(),
            json!({
                "schema_version": PROVIDER_CONTRACT_SCHEMA,
                "provided_effects": [],
                "region_isolation": [],
            })
            .to_string(),
            format!(
                r#"{{"schema_version":"{PROVIDER_CONTRACT_SCHEMA}","provided_effects":[],"provided_effects":[]}}"#
            ),
        ] {
            assert!(
                LinkProviderContract::decode(input.as_bytes()).is_err(),
                "{input}"
            );
        }
    }
}
