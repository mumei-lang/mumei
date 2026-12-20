//! Static consumer policy for the two-function Linux/x86-64 native bundle.

use crate::{
    native_bundle::{
        self, BundleError, BundleFile, ContentIdentity, ObjectBuild, RECORD_FILE,
        RUNTIME_SYSTEM_CRT_ONLY,
    },
    strict_json,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const ABI_ASSUMPTION_DESCRIPTOR_SCHEMA: &str = "mumei.machine-tv-abi-assumptions/v1";
pub const ABI_RECHECK_REPORT_SCHEMA: &str = "mumei.machine-tv-abi-recheck/v1";
pub const ABI_PROFILE: &str = "mumei.machine-tv-abi-linux-x86_64-pure-i64-main/v1";
const CALLING_CONVENTION: &str = "sysv_x86_64_c";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HonestyStatus {
    Checked,
    Assumed,
    Unchecked,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbiTargetSpec {
    pub target_triple: String,
    pub calling_convention: String,
    pub pointer_width_bits: u16,
    pub integer_width_bits: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeBoundaryAssumptions {
    pub stack_model: String,
    pub integer_overflow_semantics: String,
    pub panic_abort_semantics: String,
    pub ffi_boundary: String,
}

fn runtime_policy() -> RuntimeBoundaryAssumptions {
    RuntimeBoundaryAssumptions {
        stack_model: "sysv_caller_stack_assumed_no_ir_stack_allocation".into(),
        integer_overflow_semantics: "unflagged_llvm_integer_arithmetic".into(),
        panic_abort_semantics: "no_explicit_ir_panic_abort_or_unwind".into(),
        ffi_boundary: "system_crt_entry_only_no_foreign_calls".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactDigestBinding {
    pub bundle_build_id: String,
    pub llvm_ir_sha256: String,
    pub object_sha256: String,
    pub machine_tv_profile: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HonestyBoundaryEntry {
    pub dimension: String,
    pub status: HonestyStatus,
    pub rationale: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HonestyBoundary {
    pub checked: Vec<HonestyBoundaryEntry>,
    pub assumed: Vec<HonestyBoundaryEntry>,
    pub unchecked: Vec<HonestyBoundaryEntry>,
    pub unsupported: Vec<HonestyBoundaryEntry>,
}

pub fn default_linux_x86_64_honesty_boundary() -> HonestyBoundary {
    use HonestyStatus::*;
    let entries = |status, dimensions: &[(&str, &str)]| {
        dimensions
            .iter()
            .map(|&(dimension, rationale)| HonestyBoundaryEntry {
                dimension: dimension.into(),
                status,
                rationale: rationale.into(),
            })
            .collect()
    };
    HonestyBoundary {
        checked: entries(Checked, &[
            ("target_triple", "Consumer target, pinned object-build target and LLVM IR target agree."),
            ("calling_convention", "LLVM C calling convention and fixed C entry wrapper; x86-64 ELF object reproduced."),
            ("pointer_integer_width", "Canonical 64-bit pointer data layout and i64 user entry result; C wrapper returns i32."),
            ("object_ir_digest_binding", "Externally pinned record, rehashed LLVM IR and object, and byte-identical LLVM object reproduction."),
            ("machine_tv_profile", "Only the bounded two-function ABI prerequisite profile is admitted; no Machine-TV verdict."),
            ("static_runtime_surface", "No IR stack allocation, flagged integer arithmetic, explicit panic/abort/unwind, or foreign calls."),
        ]),
        assumed: entries(Assumed, &[
            ("hardware_isa_execution", "The hardware implements the modeled x86-64 ISA."),
            ("os_loader_and_linker", "The system linker, loader and executable environment obey the target ABI."),
            ("ffi_and_stack_runtime", "The system CRT caller obeys the entry ABI and provides usable stack space, a valid return address and 16-byte stack alignment before the call."),
            ("llvm_codegen", "The linked LLVM backend implements the target ABI; identical emission does not prove it correct."),
        ]),
        unchecked: entries(Unchecked, &[
            ("signals_concurrency_syscalls", "No execution or observation of OS or external runtime behavior."),
            ("machine_semantics_and_definedness", "No instruction-level proof, return/termination guarantee, or proof against LLVM poison, traps, or resource failure."),
            ("source_certificate_and_executable", "Source, certificate, linked executable, and authenticity are not checked by this command."),
        ]),
        unsupported: entries(Unsupported, &[
            ("non_x86_64_targets", "Only the Linux x86-64 GNU LP64 ABI is supported."),
            ("arbitrary_heap_aliasing", "No heap or foreign pointer dereferences in the bounded IR profile."),
            ("wider_native_bundle_profiles", "Multi-atom, multifile, memory and experimental profiles need separate ABI policies."),
        ]),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbiAssumptionDescriptor {
    pub schema_version: String,
    pub target: AbiTargetSpec,
    pub runtime_assumptions: RuntimeBoundaryAssumptions,
    pub digest_binding: ArtifactDigestBinding,
    pub honesty_boundary: HonestyBoundary,
}

pub struct AbiRecheckExpected(AbiAssumptionDescriptor);

impl AbiRecheckExpected {
    /// Construct the descriptor only after the consumer has checked the pinned
    /// artifact bytes and validated and reproduced the bounded ABI surface.
    pub fn for_checked_artifacts(
        target_triple: String,
        digest_binding: ArtifactDigestBinding,
    ) -> Self {
        Self(AbiAssumptionDescriptor {
            schema_version: ABI_ASSUMPTION_DESCRIPTOR_SCHEMA.into(),
            target: AbiTargetSpec {
                target_triple,
                calling_convention: CALLING_CONVENTION.into(),
                pointer_width_bits: 64,
                integer_width_bits: 64,
            },
            runtime_assumptions: runtime_policy(),
            digest_binding,
            honesty_boundary: default_linux_x86_64_honesty_boundary(),
        })
    }

    pub fn descriptor(&self) -> &AbiAssumptionDescriptor {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AbiRecheckMismatch {
    pub dimension: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AbiRecheckReport {
    pub schema_version: &'static str,
    pub verdict: &'static str,
    pub accepted: bool,
    pub mismatches: Vec<AbiRecheckMismatch>,
    pub honesty_boundary: HonestyBoundary,
    pub descriptor: Option<AbiAssumptionDescriptor>,
}

impl AbiRecheckReport {
    pub fn rejected(dimension: &'static str, reason: &'static str) -> Self {
        Self::from_mismatches(vec![AbiRecheckMismatch { dimension, reason }])
    }

    fn from_mismatches(mismatches: Vec<AbiRecheckMismatch>) -> Self {
        let mut honesty_boundary = default_linux_x86_64_honesty_boundary();
        honesty_boundary.checked.clear();
        Self {
            schema_version: ABI_RECHECK_REPORT_SCHEMA,
            verdict: "rejected",
            accepted: false,
            mismatches,
            honesty_boundary,
            descriptor: None,
        }
    }
}

pub fn parse_abi_assumption_descriptor(
    bytes: &[u8],
) -> Result<AbiAssumptionDescriptor, &'static str> {
    strict_json::parse(bytes).map_err(|_| "invalid or ambiguous ABI descriptor JSON")?;
    let descriptor = serde_json::from_slice(bytes).map_err(|_| "invalid ABI descriptor fields")?;
    validate_descriptor(&descriptor).map_err(|e| e.reason)?;
    Ok(descriptor)
}

fn validate_descriptor(descriptor: &AbiAssumptionDescriptor) -> Result<(), AbiRecheckMismatch> {
    let reject = |dimension, reason| Err(AbiRecheckMismatch { dimension, reason });
    if descriptor.schema_version != ABI_ASSUMPTION_DESCRIPTOR_SCHEMA {
        return reject("schema_version", "unsupported ABI descriptor schema");
    }
    let binding = &descriptor.digest_binding;
    if [
        &binding.bundle_build_id,
        &binding.llvm_ir_sha256,
        &binding.object_sha256,
    ]
    .into_iter()
    .any(|digest| !native_bundle::is_digest(digest))
    {
        return reject("digest_binding", "invalid SHA-256 digest");
    }
    if !matches!(
        descriptor.target.target_triple.as_str(),
        "x86_64-pc-linux-gnu" | "x86_64-unknown-linux-gnu"
    ) {
        return reject("target_triple", "unsupported target triple");
    }
    if descriptor.target.pointer_width_bits != 64 || descriptor.target.integer_width_bits != 64 {
        return reject(
            "pointer_integer_width",
            "unsupported pointer or integer width",
        );
    }
    if [
        &descriptor.target.calling_convention,
        &descriptor.runtime_assumptions.stack_model,
        &descriptor.runtime_assumptions.integer_overflow_semantics,
        &descriptor.runtime_assumptions.panic_abort_semantics,
        &descriptor.runtime_assumptions.ffi_boundary,
        &binding.machine_tv_profile,
    ]
    .into_iter()
    .any(|value| value.trim().is_empty())
    {
        return reject("descriptor", "empty ABI descriptor field");
    }
    if descriptor.honesty_boundary != default_linux_x86_64_honesty_boundary() {
        return reject(
            "honesty_boundary",
            "descriptor differs from the consumer honesty policy",
        );
    }
    Ok(())
}

/// Compare a descriptor to observed, explicitly pinned artifact identities
/// and the local ABI policy. This does not inspect artifacts by itself.
pub fn recheck_abi_assumptions(
    descriptor: &AbiAssumptionDescriptor,
    expected: &AbiRecheckExpected,
) -> AbiRecheckReport {
    if let Err(mismatch) = validate_descriptor(descriptor) {
        return AbiRecheckReport::from_mismatches(vec![mismatch]);
    }
    let expected = expected.descriptor();
    let binding = &descriptor.digest_binding;
    let observed = &expected.digest_binding;
    let assumptions = &descriptor.runtime_assumptions;
    let policy = &expected.runtime_assumptions;
    let mismatches = [
        (
            "target_triple",
            descriptor.target.target_triple == expected.target.target_triple,
        ),
        (
            "calling_convention",
            descriptor.target.calling_convention == expected.target.calling_convention,
        ),
        ("stack_model", assumptions.stack_model == policy.stack_model),
        (
            "integer_overflow_semantics",
            assumptions.integer_overflow_semantics == policy.integer_overflow_semantics,
        ),
        (
            "panic_abort_semantics",
            assumptions.panic_abort_semantics == policy.panic_abort_semantics,
        ),
        (
            "ffi_boundary",
            assumptions.ffi_boundary == policy.ffi_boundary,
        ),
        (
            "bundle_build_id",
            binding.bundle_build_id == observed.bundle_build_id,
        ),
        (
            "llvm_ir_sha256",
            binding.llvm_ir_sha256 == observed.llvm_ir_sha256,
        ),
        (
            "object_sha256",
            binding.object_sha256 == observed.object_sha256,
        ),
        (
            "machine_tv_profile",
            binding.machine_tv_profile == ABI_PROFILE && observed.machine_tv_profile == ABI_PROFILE,
        ),
    ]
    .into_iter()
    .filter(|&(_, matches)| !matches)
    .map(|(dimension, _)| AbiRecheckMismatch {
        dimension,
        reason: "does not match the consumer policy or pinned artifact",
    })
    .collect::<Vec<_>>();
    if !mismatches.is_empty() {
        return AbiRecheckReport::from_mismatches(mismatches);
    }
    AbiRecheckReport {
        schema_version: ABI_RECHECK_REPORT_SCHEMA,
        verdict: "accepted",
        accepted: true,
        mismatches,
        honesty_boundary: default_linux_x86_64_honesty_boundary(),
        descriptor: Some(descriptor.clone()),
    }
}

pub struct PinnedAbiInputs {
    pub object_build: ObjectBuild,
    pub digest_binding: ArtifactDigestBinding,
    pub llvm_ir: Vec<u8>,
    pub object: Vec<u8>,
}

/// Load pinned snapshots without re-reading files during validation. The
/// caller supplies the bounded, no-symlink reader used for its input surface.
pub fn load_pinned_abi_inputs(
    bundle_dir: &Path,
    expected_build_id: &str,
    read: impl Fn(&Path, u64) -> Result<Vec<u8>, &'static str>,
) -> Result<PinnedAbiInputs, BundleError> {
    let bytes = read(&bundle_dir.join(RECORD_FILE), 1024 * 1024).map_err(BundleError)?;
    let record = native_bundle::load_pinned_record(&bytes, expected_build_id)?;
    strict_json::parse(&bytes)
        .map_err(|_| BundleError("invalid or ambiguous native bundle record"))?;
    if record.settings.runtime != RUNTIME_SYSTEM_CRT_ONLY {
        return Err(BundleError(
            "unsupported ABI runtime; only the system CRT is admitted",
        ));
    }
    if !matches!(
        record.link_build.driver_target.as_str(),
        "x86_64-linux-gnu" | "x86_64-pc-linux-gnu" | "x86_64-unknown-linux-gnu"
    ) {
        return Err(BundleError(
            "unsupported linker driver target for the ABI profile",
        ));
    }
    let read_pinned = |role: BundleFile, reason| {
        let bytes =
            read(&bundle_dir.join(role.file_name()), 32 * 1024 * 1024).map_err(BundleError)?;
        let identity = ContentIdentity::of(&bytes);
        if record.files.get(&role) != Some(&identity) {
            return Err(BundleError(reason));
        }
        Ok((bytes, identity.sha256))
    };
    let (llvm_ir, llvm_ir_sha256) =
        read_pinned(BundleFile::LlvmIr, "pinned LLVM IR digest mismatch")?;
    let (object, object_sha256) = read_pinned(BundleFile::Object, "pinned object digest mismatch")?;
    Ok(PinnedAbiInputs {
        object_build: record.object_build,
        digest_binding: ArtifactDigestBinding {
            bundle_build_id: expected_build_id.into(),
            llvm_ir_sha256,
            object_sha256,
            machine_tv_profile: ABI_PROFILE.into(),
        },
        llvm_ir,
        object,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn expected() -> AbiRecheckExpected {
        AbiRecheckExpected::for_checked_artifacts(
            "x86_64-pc-linux-gnu".into(),
            ArtifactDigestBinding {
                bundle_build_id: "1".repeat(64),
                llvm_ir_sha256: "2".repeat(64),
                object_sha256: "3".repeat(64),
                machine_tv_profile: ABI_PROFILE.into(),
            },
        )
    }

    fn descriptor() -> AbiAssumptionDescriptor {
        expected().descriptor().clone()
    }

    #[test]
    fn descriptor_round_trips_and_rechecks_against_observed_artifacts() {
        let observed = descriptor();
        let decoded =
            parse_abi_assumption_descriptor(&serde_json::to_vec(&observed).unwrap()).unwrap();
        assert_eq!(decoded, observed);
        let report = recheck_abi_assumptions(&decoded, &expected());
        assert!(report.accepted);
        assert!(report.mismatches.is_empty());
        assert_eq!(report.descriptor, Some(observed));
    }

    #[test]
    fn every_policy_and_binding_field_fails_closed_on_mismatch() {
        let observed = descriptor();
        let cases = [
            (
                "target",
                "target_triple",
                json!("x86_64-unknown-linux-gnu"),
                "target_triple",
            ),
            (
                "target",
                "calling_convention",
                json!("win64"),
                "calling_convention",
            ),
            (
                "target",
                "pointer_width_bits",
                json!(32),
                "pointer_integer_width",
            ),
            (
                "target",
                "integer_width_bits",
                json!(128),
                "pointer_integer_width",
            ),
            (
                "digest_binding",
                "bundle_build_id",
                json!("4".repeat(64)),
                "bundle_build_id",
            ),
            (
                "digest_binding",
                "llvm_ir_sha256",
                json!("4".repeat(64)),
                "llvm_ir_sha256",
            ),
            (
                "digest_binding",
                "object_sha256",
                json!("4".repeat(64)),
                "object_sha256",
            ),
            (
                "digest_binding",
                "machine_tv_profile",
                json!("producer-says-verified"),
                "machine_tv_profile",
            ),
            (
                "runtime_assumptions",
                "stack_model",
                json!("unknown"),
                "stack_model",
            ),
            (
                "runtime_assumptions",
                "integer_overflow_semantics",
                json!("undefined"),
                "integer_overflow_semantics",
            ),
            (
                "runtime_assumptions",
                "panic_abort_semantics",
                json!("unwind"),
                "panic_abort_semantics",
            ),
            (
                "runtime_assumptions",
                "ffi_boundary",
                json!("unverified"),
                "ffi_boundary",
            ),
        ];
        for (group, key, value, dimension) in cases {
            let mut tampered = serde_json::to_value(&observed).unwrap();
            tampered[group][key] = value;
            let descriptor = serde_json::from_value(tampered).unwrap();
            let report = recheck_abi_assumptions(&descriptor, &expected());
            assert!(!report.accepted, "{key}");
            assert!(report.descriptor.is_none(), "{key}");
            assert!(report.honesty_boundary.checked.is_empty(), "{key}");
            assert_eq!(report.mismatches[0].dimension, dimension);
        }
    }

    fn parse_value(value: &Value) -> Result<AbiAssumptionDescriptor, &'static str> {
        parse_abi_assumption_descriptor(&serde_json::to_vec(value).unwrap())
    }

    #[test]
    fn parser_rejects_empty_malformed_duplicate_unknown_or_invalid_fields() {
        let valid = serde_json::to_value(descriptor()).unwrap();
        assert!(parse_abi_assumption_descriptor(b"").is_err());
        assert!(parse_abi_assumption_descriptor(b"{").is_err());
        let duplicate = valid.to_string().replace(
            "\"pointer_width_bits\":64",
            "\"pointer_width_bits\":64,\"pointer_width_bits\":64",
        );
        assert!(parse_abi_assumption_descriptor(duplicate.as_bytes()).is_err());
        for (path, bad) in [
            ("/schema_version", json!("v2")),
            ("/digest_binding/llvm_ir_sha256", json!("z".repeat(64))),
            ("/digest_binding/object_sha256", json!("1".repeat(63))),
            ("/target/target_triple", json!("aarch64-unknown-linux-gnu")),
            ("/target/pointer_width_bits", json!(0)),
            ("/runtime_assumptions/ffi_boundary", json!(" ")),
        ] {
            let mut copy = valid.clone();
            *copy.pointer_mut(path).unwrap() = bad;
            assert!(parse_value(&copy).is_err(), "{path}");
        }
        let mut unknown = valid;
        unknown["target"]["unexpected"] = json!(true);
        assert!(parse_value(&unknown).is_err());
    }

    #[test]
    fn parser_rejects_inflated_or_incomplete_honesty_claims() {
        let mut tampered = descriptor();
        let mut inflated = tampered.honesty_boundary.assumed.remove(0);
        inflated.status = HonestyStatus::Checked;
        tampered.honesty_boundary.checked.push(inflated);
        assert!(parse_value(&serde_json::to_value(tampered).unwrap()).is_err());

        let mut tampered = descriptor();
        tampered.honesty_boundary.assumed[1].status = HonestyStatus::Checked;
        assert!(parse_value(&serde_json::to_value(tampered).unwrap()).is_err());

        let mut tampered = descriptor();
        tampered.honesty_boundary.unchecked.clear();
        assert!(parse_value(&serde_json::to_value(tampered).unwrap()).is_err());

        let mut tampered = descriptor();
        tampered.honesty_boundary.checked[0].rationale = "Proves all x86 programs".into();
        assert!(parse_value(&serde_json::to_value(tampered).unwrap()).is_err());
    }
}
