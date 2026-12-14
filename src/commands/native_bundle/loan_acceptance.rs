use super::{
    object_acceptance, read_regular, recheck_single_writable_loan, write_object_descriptor_json,
    MAX_EVIDENCE_BYTES,
};
use crate::{
    cli::{ObjectDescriptorOutputArgs, SignatureArgs},
    commands::evidence,
};
use mumei_core::{
    native_bundle::{is_digest, sha256, BundleError},
    producer_signature,
    semantic_contract::SINGLE_WRITABLE_LOAN_PROFILE,
};
use mumei_emit_llvm::machine_tv::single_writable_loan::LoanInspection;
use serde_json::{json, Value};
use std::path::Path;

const SCHEMA: &str = "mumei.native-single-writable-loan-acceptance/v1";
const RECHECK_SCHEMA: &str = "mumei.native-single-writable-loan-acceptance-recheck/v1";
const SCOPE: &str = "conditional_static_single_writable_loan_contract";
// This policy only governs the separate opt-in descriptor. It does not
// change the default source verifier policy (68) or its cache/proof identities.
const POLICY: &str = "single-writable-loan-static-acceptance/v1";
// Inspection proves effects relative to entry rsp, not these runtime premises.
// Keep this ordered, closed input to the opt-in fingerprint and replay.
const ASSUMED: [&str; 4] = [
    "Linux x86-64 SysV entry rsp is 8 mod 16 with a valid return address and a contiguous canonical writable non-wrapping stack envelope from rsp-512 through the return slot",
    "The stack envelope is disjoint from code and unrelated live storage below entry rsp",
    "The inspected text is what runs without loader interposition or modification",
    "No concurrent or asynchronous writer modifies the inspected slice state",
];

pub(super) fn evaluate(bundle: &Path, source: &Path, build_id: &str) -> Result<Value, BundleError> {
    let report = recheck_single_writable_loan(bundle, source, build_id)?;
    descriptor(build_id, report)
}

fn descriptor(build_id: &str, report: LoanInspection) -> Result<Value, BundleError> {
    let writes = report
        .writes
        .iter()
        .map(|(instruction_address, offset)| {
            json!({
                "instruction_address": instruction_address,
                "offset_from_entry_rsp": offset,
                "byte_length": 8,
            })
        })
        .collect::<Vec<_>>();
    let mut descriptor = json!({
        "schema_version": SCHEMA,
        "profile": SINGLE_WRITABLE_LOAN_PROFILE,
        "policy_id": POLICY,
        "acceptance": "evaluated",
        "accepted": true,
        "scope": SCOPE,
        "build_id": build_id,
        "assumed": ASSUMED,
        "verified": [
            "pinned_bundle_identity_and_fresh_artifact_reproduction",
            "independent_source_llvm_and_linked_machine_slice_correspondence",
            "unique_direct_internal_call_chain",
            "relative_stack_allocation_separation_frame_lifetime_and_restoration",
            "relative_loan_bounds_alignment_and_non_wrap_under_assumed_envelope",
            "ordered_loan_writes_and_preservation_outside_loan_and_modeled_call_stack_writes",
        ],
        "checks_not_performed": [
            "actual_stack_mapping_and_runtime_premises",
            "producer_authenticity",
            "descriptor_authenticity",
            "historical_execution",
            "abi_runtime_semantics",
            "os_semantics",
            "grade_promotion",
            "lean_kernel_checks",
        ],
        "contract_evidence": {
            "offset_from_entry_rsp": report.offset,
            "byte_length": report.bytes,
            "byte_alignment": report.alignment,
            "linked_callee_address": report.callee,
            "ordered_callee_writes": writes,
        },
    });
    // Hash the canonical generated JSON before adding its fingerprint. The
    // build ID pins the source and all snapshots; both ordered lists are bound.
    let canonical = serde_json::to_vec(&descriptor)
        .map_err(|_| BundleError("cannot encode single writable loan acceptance"))?;
    descriptor["evidence_fingerprint"] = json!(sha256(&canonical));
    Ok(descriptor)
}

pub(super) fn accept(
    bundle: &Path,
    source: &Path,
    build_id: &str,
    output: &ObjectDescriptorOutputArgs,
) -> Result<(), BundleError> {
    let descriptor = evaluate(bundle, source, build_id)?;
    if output.json {
        write_object_descriptor_json(&descriptor, output)
    } else {
        println!("Native object accepted only within the conditional static single writable loan scope: {SCOPE}. Runtime premises are assumed, not verified. No grade promotion or human approval.");
        Ok(())
    }
}

pub(super) fn recheck(
    bundle: &Path,
    source: &Path,
    descriptor: &Path,
    build_id: &str,
    signature: &SignatureArgs,
    json_output: bool,
) -> Result<(), BundleError> {
    if !is_digest(build_id) {
        return Err(BundleError("invalid expected build ID"));
    }
    let bytes = read_regular(descriptor, MAX_EVIDENCE_BYTES)?;
    let saved = object_acceptance::decode_unique(&bytes)?;
    if saved["schema_version"] != SCHEMA
        || saved["profile"] != SINGLE_WRITABLE_LOAN_PROFILE
        || saved["policy_id"] != POLICY
    {
        return Err(BundleError(
            "unsupported single writable loan acceptance schema, profile or policy",
        ));
    }
    if saved["assumed"] != json!(ASSUMED) {
        return Err(BundleError(
            "saved single writable loan runtime premises differ from the required ordered list",
        ));
    }
    let descriptor_digest = producer_signature::subject_digest(&bytes);
    let signature_acceptance = evidence::load_signature_acceptance(
        evidence::signature_options(signature),
        &descriptor_digest,
        None,
    )
    .map_err(BundleError)?;
    if signature_acceptance
        .as_ref()
        .is_some_and(|s| !s.binding.failed_fields().is_empty())
    {
        return Err(BundleError(
            "saved object acceptance descriptor producer signature binding failed",
        ));
    }
    let fresh = evaluate(bundle, source, build_id)?;
    if saved["evidence_fingerprint"] != fresh["evidence_fingerprint"] {
        return Err(BundleError(
            "saved single writable loan fingerprint differs from fresh acceptance",
        ));
    }
    if saved != fresh {
        return Err(BundleError(
            "saved single writable loan descriptor differs from fresh acceptance",
        ));
    }
    if json_output {
        let mut document = json!({
            "schema_version": RECHECK_SCHEMA,
            "recheck": "evaluated",
            "consistent": true,
            "descriptor_digest": descriptor_digest,
            "fresh_acceptance": fresh,
        });
        if let Some(signature) = signature_acceptance {
            document["producer_signature"] = serde_json::to_value(signature.binding)
                .map_err(|_| BundleError("cannot encode producer signature binding"))?;
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&document).map_err(|_| BundleError(
                "cannot encode single writable loan acceptance recheck"
            ))?
        );
    } else {
        println!("Saved single writable loan descriptor matches fresh conditional static acceptance. Runtime premises are assumed, not verified. No grade promotion or human approval.");
    }
    Ok(())
}
