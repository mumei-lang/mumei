#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use mumei_core::semantic_contract::{encode_pure_i64_module, RefinedAdmission};
use mumei_emit_llvm::machine_tv;
use std::{collections::BTreeMap, fs};

fn hex_bytes(hex: &str) -> Vec<u8> {
    assert!(hex.len().is_multiple_of(2));
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn pinned_synthetic_positive_fires_f0a0_canonicalization_without_independent_semantics() {
    let fixture_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/evidence/machine-tv/2026-12-11-f0a0-production-admission/synthetic_positive_f0a0.json"
    );
    let fixture: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture_path).unwrap()).unwrap();
    let bytes = hex_bytes(fixture["machine_code_hex"].as_str().unwrap());
    let mut config = z3::Config::new();
    config.set_timeout_msec(u64::from(machine_tv::TIMEOUT_MS));
    config.set_param_value("rlimit", &machine_tv::RESOURCE_LIMIT.to_string());
    let context = z3::Context::new(&config);
    let model = encode_pure_i64_module(
        fixture["source"].as_str().unwrap(),
        &context,
        true,
        RefinedAdmission::CompositeV26,
    )
    .unwrap()
    .into_iter()
    .find(|model| model.function_name == "make")
    .unwrap();

    // This is a production-only regression: no independent-semantics report
    // is attached or consulted, so an admission failure cannot be hidden by
    // advisory mode. The zero-add instruction itself remains lifted; only the
    // store-base candidate is canonicalized.
    let detailed = machine_tv::check_function_with_frame_memory_detailed(
        &bytes,
        0,
        &model,
        &BTreeMap::new(),
        &context,
    );
    assert_eq!(
        detailed.outcome,
        machine_tv::FunctionOutcome::Equivalent,
        "{detailed:?}"
    );
    let expected = fixture["expected_admissions"].as_array().unwrap();
    assert_eq!(detailed.sret_store_admissions.len(), expected.len());
    for (actual, expected) in detailed.sret_store_admissions.iter().zip(expected.iter()) {
        assert_eq!(
            actual.instruction_offset,
            expected["instruction_offset"].as_u64().unwrap()
        );
        assert_eq!(
            actual.instruction,
            expected["instruction"].as_str().unwrap()
        );
        assert_eq!(
            actual.displacement,
            expected["displacement"].as_i64().unwrap()
        );
        assert_eq!(
            actual.recognition.as_str(),
            expected["recognition"].as_str().unwrap()
        );
        assert_eq!(
            actual
                .rewrite_operations
                .iter()
                .map(|operation| operation.as_str())
                .collect::<Vec<_>>(),
            expected["rewrite_operations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|operation| operation.as_str().unwrap())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            actual.path_occurrences,
            expected["path_occurrences"].as_u64().unwrap() as usize
        );
    }
    assert!(detailed
        .sret_store_admissions
        .iter()
        .any(|admission| admission.recognition
            == machine_tv::SretStoreAdmissionRecognition::F0A0CanonicalizedExactRightZero));
}
