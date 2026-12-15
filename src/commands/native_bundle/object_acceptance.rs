//! Closed decoding of a saved v1 or v2 `accept-object --json` descriptor for
//! the consumer-side replay in `recheck-object-acceptance`.

use mumei_core::native_bundle::{is_digest, BundleError};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

const SCHEMA_VERSION_V1: &str = "mumei.native-evidence-acceptance/v1";
const SCHEMA_VERSION_V2: &str = "mumei.native-evidence-acceptance/v2";
pub(super) const SCOPES: [&str; 2] = [
    "native_bundle_object_translation_correspondence",
    "native_bundle_object_translation_correspondence_without_object_link",
];

/// A JSON value whose objects never repeat a key: `serde_json::Value`
/// keeps the last duplicate silently, which would let two readers of the
/// same descriptor disagree on what it claims.
struct UniqueKeys(Value);

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_any(UniqueKeysVisitor)
            .map(UniqueKeys)
    }
}

struct UniqueKeysVisitor;

impl<'de> Visitor<'de> for UniqueKeysVisitor {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value without duplicate object keys")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(UniqueKeys(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let UniqueKeys(value) = map.next_value()?;
            if object.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate object key"));
            }
        }
        Ok(Value::Object(object))
    }
}

/// Reject duplicate fields throughout a saved descriptor.
pub(super) fn decode_unique(bytes: &[u8]) -> Result<Value, BundleError> {
    serde_json::from_slice(bytes)
        .map(|UniqueKeys(value)| value)
        .map_err(|_| BundleError("malformed native object acceptance descriptor"))
}

// The default envelope is validated here; all other fields are compared
// with the fresh descriptor.
pub(super) fn decode(bytes: &[u8]) -> Result<Value, BundleError> {
    const MALFORMED: BundleError = BundleError("malformed native object acceptance descriptor");
    let value = decode_unique(bytes)?;
    let schema_version = value["schema_version"].as_str();
    let provenance_valid = if schema_version == Some(SCHEMA_VERSION_V1) {
        value
            .as_object()
            .is_some_and(|object| !object.contains_key("z3_version"))
    } else if schema_version == Some(SCHEMA_VERSION_V2) {
        value
            .get("z3_version")
            .and_then(Value::as_str)
            .is_some_and(is_valid_z3_version_string)
    } else {
        false
    };
    let envelope_valid = provenance_valid
        && value["acceptance"] == "evaluated"
        && value["accepted"] == true
        && value["scope"]
            .as_str()
            .is_some_and(|scope| SCOPES.contains(&scope))
        && value["evidence_fingerprint"]
            .as_str()
            .is_some_and(is_digest);
    if envelope_valid {
        Ok(value)
    } else {
        Err(MALFORMED)
    }
}

fn is_valid_z3_version_string(version: &str) -> bool {
    let mut components = version.split('.');
    (0..4).all(|_| {
        components.next().is_some_and(|component| {
            !component.is_empty() && component.bytes().all(|b| b.is_ascii_digit())
        })
    }) && components.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope() -> Value {
        serde_json::json!({
            "schema_version": SCHEMA_VERSION_V1,
            "acceptance": "evaluated",
            "accepted": true,
            "scope": SCOPES[0],
            "evidence_fingerprint": "a".repeat(64),
        })
    }

    #[test]
    fn decode_accepts_object_acceptance_envelope() {
        let bytes = serde_json::to_vec(&envelope()).unwrap();
        assert_eq!(decode(&bytes).unwrap(), envelope());
    }

    #[test]
    fn decode_accepts_v2_object_acceptance_envelope() {
        let mut v2 = envelope();
        v2["schema_version"] = Value::from(SCHEMA_VERSION_V2);
        v2["z3_version"] = Value::from("4.14.1.0");
        let bytes = serde_json::to_vec(&v2).unwrap();
        assert_eq!(decode(&bytes).unwrap(), v2);
    }

    #[test]
    fn decode_rejects_invalid_z3_provenance_shapes() {
        let mut missing_v2_version = envelope();
        missing_v2_version["schema_version"] = Value::from(SCHEMA_VERSION_V2);
        assert!(decode(&serde_json::to_vec(&missing_v2_version).unwrap()).is_err());

        let mut invalid_v2_version = missing_v2_version.clone();
        invalid_v2_version["z3_version"] = Value::from("4.14.1");
        assert!(decode(&serde_json::to_vec(&invalid_v2_version).unwrap()).is_err());

        let mut v1_with_version = envelope();
        v1_with_version["z3_version"] = Value::from("4.14.1.0");
        assert!(decode(&serde_json::to_vec(&v1_with_version).unwrap()).is_err());
    }

    #[test]
    fn decode_rejects_duplicate_keys_at_any_depth() {
        let top = br#"{"accepted":true,"accepted":true}"#;
        assert!(decode(top).is_err());
        let mut nested = serde_json::to_string(&envelope()).unwrap();
        nested.pop();
        nested.push_str(r#","functions":{"main":{"outcome":"a","outcome":"b"}}}"#);
        assert!(serde_json::from_str::<Value>(&nested).is_ok());
        assert!(decode(nested.as_bytes()).is_err());
    }

    #[test]
    fn decode_rejects_foreign_or_unaccepted_envelopes() {
        for (key, value) in [
            (
                "schema_version",
                Value::from("mumei.native-consumer-evidence/v1"),
            ),
            ("acceptance", Value::from("not_evaluated")),
            ("accepted", Value::from(false)),
            (
                "scope",
                Value::from("native_bundle_identity_source_llvm_and_saved_evidence_consistency"),
            ),
            ("evidence_fingerprint", Value::from("A".repeat(64))),
            ("evidence_fingerprint", Value::Null),
        ] {
            let mut descriptor = envelope();
            descriptor[key] = value;
            let bytes = serde_json::to_vec(&descriptor).unwrap();
            assert!(decode(&bytes).is_err(), "{key}");
        }
        assert!(decode(b"[]").is_err());
        assert!(decode(b"{").is_err());
        assert!(decode(&[0xff]).is_err());
    }
}
