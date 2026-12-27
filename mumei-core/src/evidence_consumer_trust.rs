//! Consumer-owned trust policy and trust-input manifests for signed Evidence.
//!
//! These representations let a consumer pin the producer public key, root
//! public keys, freshness/revocation floors and required provenance separately
//! from the rotating registry and revocation artifacts. Validation is a
//! closed representation gate only: decoding establishes neither signature
//! validity nor real-world producer identity.

use ed25519_dalek::VerifyingKey;
use std::fmt;

use crate::{producer_signature, strict_json, verification_evidence};

pub const POLICY_SCHEMA: &str = "mumei.evidence-consumer-trust-policy/v1";
pub const INPUTS_SCHEMA: &str = "mumei.evidence-consumer-trust-inputs/v1";
pub const MAX_TRUST_DOCUMENT_BYTES: usize = verification_evidence::MAX_INPUT_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustRepresentationError {
    InputTooLarge,
    InvalidDocument,
}

impl fmt::Display for TrustRepresentationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InputTooLarge => "consumer trust input exceeds size limit",
            Self::InvalidDocument => "invalid consumer trust representation",
        })
    }
}

impl std::error::Error for TrustRepresentationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiredProvenance {
    pub adapter_id: String,
    pub adapter_version: String,
    pub adapter_protocol_version: String,
    pub tool_name: String,
    pub tool_version: String,
    pub configuration_fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsumerTrustPolicy {
    pub producer_key_id: String,
    pub producer_public_key: String,
    pub registry_root_public_key: String,
    pub revocation_root_public_key: String,
    pub max_age_seconds: u64,
    pub min_revocation_list_version: u64,
    pub required_provenance: RequiredProvenance,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustInput {
    pub path: String,
    pub sha256: String,
}

impl TrustInput {
    pub fn digest_matches(&self, bytes: &[u8]) -> bool {
        crate::native_bundle::sha256(bytes) == self.sha256
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsumerTrustInputs {
    pub consumer_trust_policy: TrustInput,
    pub producer_signature: TrustInput,
    pub key_registry: TrustInput,
    pub registry_signature: TrustInput,
    pub revocation_list: TrustInput,
    pub revocation_signature: TrustInput,
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn digest(value: &str) -> bool {
    lower_hex(value, 64)
}

fn valid_public_key(value: &str) -> bool {
    producer_signature::decode_public_key_hex(value)
        .and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok())
        .is_some()
}

fn parse_object(
    bytes: &[u8],
) -> Result<std::collections::BTreeMap<String, strict_json::JsonValue>, TrustRepresentationError> {
    if bytes.len() > MAX_TRUST_DOCUMENT_BYTES {
        return Err(TrustRepresentationError::InputTooLarge);
    }
    let value = strict_json::parse(bytes).map_err(|_| TrustRepresentationError::InvalidDocument)?;
    match value {
        strict_json::JsonValue::Object(object) => Ok(object),
        _ => Err(TrustRepresentationError::InvalidDocument),
    }
}

fn string_field<'a>(
    object: &'a std::collections::BTreeMap<String, strict_json::JsonValue>,
    key: &str,
) -> Result<&'a str, TrustRepresentationError> {
    strict_json::string_field(object, key).map_err(|_| TrustRepresentationError::InvalidDocument)
}

fn positive_field(
    object: &std::collections::BTreeMap<String, strict_json::JsonValue>,
    key: &str,
) -> Result<u64, TrustRepresentationError> {
    let value = strict_json::unsigned_field(object, key)
        .map_err(|_| TrustRepresentationError::InvalidDocument)?;
    if value == 0 {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    Ok(value)
}

fn nonempty(value: &str) -> bool {
    !value.is_empty()
}

/// Decode one bounded JSON artifact without accepting duplicate object keys
/// or integers the strict representation cannot round-trip. The returned
/// value is representation only; signature and schema gates still apply.
pub fn decode_strict_json_value(
    bytes: &[u8],
) -> Result<serde_json::Value, TrustRepresentationError> {
    if bytes.len() > MAX_TRUST_DOCUMENT_BYTES {
        return Err(TrustRepresentationError::InputTooLarge);
    }
    let strict =
        strict_json::parse(bytes).map_err(|_| TrustRepresentationError::InvalidDocument)?;
    strict_json::reject_unrepresentable_integers(&strict)
        .map_err(|_| TrustRepresentationError::InvalidDocument)?;
    serde_json::from_slice(bytes).map_err(|_| TrustRepresentationError::InvalidDocument)
}

pub fn decode_policy(bytes: &[u8]) -> Result<ConsumerTrustPolicy, TrustRepresentationError> {
    let object = parse_object(bytes)?;
    let required = [
        "schema_version",
        "producer_key_id",
        "producer_public_key",
        "registry_root_public_key",
        "revocation_root_public_key",
        "max_age_seconds",
        "min_revocation_list_version",
        "required_provenance",
    ];
    if strict_json::require_keys(&object, &required).is_err()
        || string_field(&object, "schema_version")? != POLICY_SCHEMA
    {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    let provenance_value = strict_json::field(&object, "required_provenance")
        .map_err(|_| TrustRepresentationError::InvalidDocument)?;
    let provenance_object = strict_json::object(provenance_value)
        .map_err(|_| TrustRepresentationError::InvalidDocument)?;
    let provenance_keys = [
        "adapter_id",
        "adapter_version",
        "adapter_protocol_version",
        "tool_name",
        "tool_version",
        "configuration_fingerprint",
    ];
    if strict_json::require_keys(provenance_object, &provenance_keys).is_err() {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    let provenance = RequiredProvenance {
        adapter_id: string_field(provenance_object, "adapter_id")?.to_owned(),
        adapter_version: string_field(provenance_object, "adapter_version")?.to_owned(),
        adapter_protocol_version: string_field(provenance_object, "adapter_protocol_version")?
            .to_owned(),
        tool_name: string_field(provenance_object, "tool_name")?.to_owned(),
        tool_version: string_field(provenance_object, "tool_version")?.to_owned(),
        configuration_fingerprint: string_field(provenance_object, "configuration_fingerprint")?
            .to_owned(),
    };
    let policy = ConsumerTrustPolicy {
        producer_key_id: string_field(&object, "producer_key_id")?.to_owned(),
        producer_public_key: string_field(&object, "producer_public_key")?.to_owned(),
        registry_root_public_key: string_field(&object, "registry_root_public_key")?.to_owned(),
        revocation_root_public_key: string_field(&object, "revocation_root_public_key")?.to_owned(),
        max_age_seconds: positive_field(&object, "max_age_seconds")?,
        min_revocation_list_version: positive_field(&object, "min_revocation_list_version")?,
        required_provenance: provenance,
    };
    if !nonempty(&policy.producer_key_id)
        || !valid_public_key(&policy.producer_public_key)
        || !valid_public_key(&policy.registry_root_public_key)
        || !valid_public_key(&policy.revocation_root_public_key)
        || !digest(&policy.required_provenance.configuration_fingerprint)
        || !nonempty(&policy.required_provenance.adapter_id)
        || !nonempty(&policy.required_provenance.adapter_version)
        || !nonempty(&policy.required_provenance.adapter_protocol_version)
        || !nonempty(&policy.required_provenance.tool_name)
        || !nonempty(&policy.required_provenance.tool_version)
    {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    Ok(policy)
}

fn safe_relative_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    if value.is_empty()
        || value.contains('\0')
        || value.contains('\\')
        || bytes.first() == Some(&b'/')
        || bytes.last() == Some(&b'/')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return false;
    }
    value
        .split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn decode_pinned_input(
    object: &std::collections::BTreeMap<String, strict_json::JsonValue>,
    key: &str,
) -> Result<TrustInput, TrustRepresentationError> {
    let value =
        strict_json::field(object, key).map_err(|_| TrustRepresentationError::InvalidDocument)?;
    let input_object =
        strict_json::object(value).map_err(|_| TrustRepresentationError::InvalidDocument)?;
    if strict_json::require_keys(input_object, &["path", "sha256"]).is_err() {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    let input = TrustInput {
        path: string_field(input_object, "path")?.to_owned(),
        sha256: string_field(input_object, "sha256")?.to_owned(),
    };
    if !safe_relative_path(&input.path) || !digest(&input.sha256) {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    Ok(input)
}

pub fn decode_inputs(bytes: &[u8]) -> Result<ConsumerTrustInputs, TrustRepresentationError> {
    let object = parse_object(bytes)?;
    let required = [
        "schema_version",
        "consumer_trust_policy",
        "producer_signature",
        "key_registry",
        "registry_signature",
        "revocation_list",
        "revocation_signature",
    ];
    if strict_json::require_keys(&object, &required).is_err()
        || string_field(&object, "schema_version")? != INPUTS_SCHEMA
    {
        return Err(TrustRepresentationError::InvalidDocument);
    }
    Ok(ConsumerTrustInputs {
        consumer_trust_policy: decode_pinned_input(&object, "consumer_trust_policy")?,
        producer_signature: decode_pinned_input(&object, "producer_signature")?,
        key_registry: decode_pinned_input(&object, "key_registry")?,
        registry_signature: decode_pinned_input(&object, "registry_signature")?,
        revocation_list: decode_pinned_input(&object, "revocation_list")?,
        revocation_signature: decode_pinned_input(&object, "revocation_signature")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn public_key() -> String {
        let key = producer_signature::decode_secret_key(
            "1111111111111111111111111111111111111111111111111111111111111111",
        )
        .unwrap();
        hex::encode(key.verifying_key().as_bytes())
    }

    fn policy_json() -> serde_json::Value {
        let key = public_key();
        json!({
            "schema_version": POLICY_SCHEMA,
            "producer_key_id": "producer-a",
            "producer_public_key": key,
            "registry_root_public_key": key,
            "revocation_root_public_key": key,
            "max_age_seconds": 7200,
            "min_revocation_list_version": 2,
            "required_provenance": {
                "adapter_id": "adapter-a",
                "adapter_version": "1.0.0",
                "adapter_protocol_version": "1",
                "tool_name": "tool-a",
                "tool_version": "2.0.0",
                "configuration_fingerprint": "a".repeat(64)
            }
        })
    }

    #[test]
    fn trust_input_sizes_are_bounded_before_decoding() {
        let oversized = vec![b' '; MAX_TRUST_DOCUMENT_BYTES + 1];
        assert_eq!(
            decode_policy(&oversized),
            Err(TrustRepresentationError::InputTooLarge)
        );
        assert_eq!(
            decode_inputs(&oversized),
            Err(TrustRepresentationError::InputTooLarge)
        );
        assert_eq!(
            decode_strict_json_value(&oversized),
            Err(TrustRepresentationError::InputTooLarge)
        );
    }

    #[test]
    fn valid_policy_decodes_closed_representation() {
        let bytes = serde_json::to_vec(&policy_json()).unwrap();
        let policy = decode_policy(&bytes).unwrap();
        assert_eq!(policy.producer_key_id, "producer-a");
        assert_eq!(policy.max_age_seconds, 7200);
    }

    #[test]
    fn policy_rejects_unknown_duplicate_and_invalid_values() {
        let mut unknown = policy_json();
        unknown["extra"] = json!(true);
        assert!(decode_policy(&serde_json::to_vec(&unknown).unwrap()).is_err());

        let duplicate = br#"{"schema_version":"mumei.evidence-consumer-trust-policy/v1","schema_version":"mumei.evidence-consumer-trust-policy/v1"}"#;
        assert!(decode_policy(duplicate).is_err());

        for (field, value) in [
            ("producer_key_id", json!("")),
            (
                "producer_public_key",
                json!("87347663fa54c9ffda8447b336e82908cf59cf37413c5d6c3c291b7be5b0026e"),
            ),
            ("max_age_seconds", json!(0)),
            ("max_age_seconds", json!("7200")),
            ("min_revocation_list_version", json!(0)),
        ] {
            let mut changed = policy_json();
            changed[field] = value;
            assert!(
                decode_policy(&serde_json::to_vec(&changed).unwrap()).is_err(),
                "{field}"
            );
        }
    }

    fn input_entry(path: &str) -> serde_json::Value {
        json!({"path": path, "sha256": "b".repeat(64)})
    }

    fn inputs_json(path: &str) -> serde_json::Value {
        let entry = input_entry(path);
        json!({
            "schema_version": INPUTS_SCHEMA,
            "consumer_trust_policy": entry,
            "producer_signature": entry,
            "key_registry": entry,
            "registry_signature": entry,
            "revocation_list": entry,
            "revocation_signature": entry
        })
    }

    #[test]
    fn valid_inputs_decode_closed_representation() {
        let bytes = serde_json::to_vec(&inputs_json("artifacts/policy.json")).unwrap();
        let inputs = decode_inputs(&bytes).unwrap();
        assert_eq!(inputs.consumer_trust_policy.path, "artifacts/policy.json");
    }

    #[test]
    fn inputs_reject_unsafe_paths() {
        for path in [
            "",
            "/absolute.json",
            "../outside.json",
            "a/../outside.json",
            "./policy.json",
            "a\\policy.json",
        ] {
            assert!(
                decode_inputs(&serde_json::to_vec(&inputs_json(path)).unwrap()).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn trust_input_digest_match_uses_exact_bytes() {
        let input = TrustInput {
            path: "artifact.json".to_owned(),
            sha256: crate::native_bundle::sha256(b"bytes"),
        };
        assert!(input.digest_matches(b"bytes"));
        assert!(!input.digest_matches(b"bytes\n"));
    }

    #[test]
    fn inputs_reject_bad_digest_and_unknown_fields() {
        let mut bad_digest = inputs_json("policy.json");
        bad_digest["producer_signature"]["sha256"] = json!("B".repeat(64));
        assert!(decode_inputs(&serde_json::to_vec(&bad_digest).unwrap()).is_err());

        let mut unknown = inputs_json("policy.json");
        unknown["extra"] = json!(true);
        assert!(decode_inputs(&serde_json::to_vec(&unknown).unwrap()).is_err());
    }
}
