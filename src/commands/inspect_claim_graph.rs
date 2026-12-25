use crate::pipeline::{
    annotate_source_file, try_load_and_prepare_with_full_options_and_persistence,
};
use mumei_core::native_bundle::{self, BundleFile};
use mumei_core::parser::{self, Item};
use mumei_core::proof_cert::{self, ProofCertificate};
use mumei_core::refinement_claim_graph::{
    build_atom_with_runtime_observation, proof_cert_kernel_evidence, ChainCellInput,
    ChainCoverageInput, ClaimGraphAtom, PinnedInput, RefinementClaimGraphReport,
    RuntimeObservationInput, RuntimeObservationProjection,
};
use mumei_core::transformation_edge::{EdgeStatus, EvidenceReference};
use serde_json::Value;
use std::path::Path;

const MAX_PROOF_CERT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_NATIVE_BUNDLE_RECORD_BYTES: u64 = 32 * 1024 * 1024;
const MAX_RUNTIME_OBSERVATION_BYTES: u64 = 32 * 1024 * 1024;
const RUNTIME_OBSERVATION_PROFILE: &str = "mumei.runtime-observation.pinned-single-invocation/v1";
const RUNTIME_OBSERVATION_SCOPE: &str =
    "native_bundle_source_llvm_toolchain_reproduction_and_runtime_observation_semantics";
const RUNTIME_OBSERVATION_ENTRY_REASON: &str =
    "runtime observation is process-level and binds only the entry atom main";
const MULTIFILE_RUNTIME_OBSERVATION_REASON: &str =
    "multifile native bundle records are not supported by this profile";

type LoadedProofCertificate = (ProofCertificate, PinnedInput);
type ProofCertificateLoad = (Option<PinnedInput>, Option<LoadedProofCertificate>);

enum RuntimeRecordKind {
    Single,
    Module { profile: String },
    Multifile,
}

struct PinnedRuntimeRecord {
    path: String,
    build_id: String,
    kind: RuntimeRecordKind,
    source_sha256: Option<String>,
    main_atom_content_hash: Option<String>,
    object_sha256: String,
}

struct PinnedRuntimeDescriptor {
    path: String,
    sha256: String,
    value: Value,
}

struct RuntimeObservationInputs {
    record: Option<PinnedRuntimeRecord>,
    descriptor: Option<PinnedRuntimeDescriptor>,
    report_input: Option<RuntimeObservationInput>,
}

pub(crate) fn cmd_inspect_claim_graph(
    input: &str,
    format: &str,
    chain_coverage: &[String],
    proof_cert_args: &[String],
    native_bundle_record_args: &[String],
    runtime_observation_args: &[String],
) {
    if Path::new(input).is_dir() {
        eprintln!(
            "error: inspect-claim-graph currently accepts one .mm file, not a directory: {input}"
        );
        std::process::exit(crate::commands::verify::EXIT_USAGE_ERROR);
    }

    let (_, module_env, _imports, source) =
        match try_load_and_prepare_with_full_options_and_persistence(input, false, false, false) {
            Ok(prepared) => prepared,
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
            }
        };
    let mut source_items = match parser::parse_module_checked(&source) {
        Ok(items) => items,
        Err(failures) => {
            eprintln!("error: source parsing failed: {}", failures.join("; "));
            std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
        }
    };
    annotate_source_file(&mut source_items, input);

    let (proof_cert_input, proof_cert) = match load_proof_cert(proof_cert_args) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
        }
    };
    let runtime_observation_inputs = match load_runtime_observation_inputs(
        native_bundle_record_args,
        runtime_observation_args,
    ) {
        Ok(inputs) => inputs,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
        }
    };
    let runtime_source_bytes = if runtime_observation_inputs.descriptor.is_some() {
        match super::input::read_regular(Path::new(input), super::native_bundle::SOURCE_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                eprintln!("error: runtime observation source input: {error}");
                std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
            }
        }
    } else {
        None
    };
    let current_atoms = module_env.atoms.values().collect::<Vec<_>>();
    let source_has_main = source_items
        .iter()
        .any(|item| matches!(item, Item::Atom(atom) if atom.name == "main"));

    let (chain_coverage_input, chain_cells, chain_build_id) =
        match super::native_bundle::chain_coverage::claim_reference(
            chain_coverage,
            Path::new(input),
            &source,
        ) {
            Ok(Some((reference, cells, build_id))) => (
                Some(ChainCoverageInput {
                    path: reference.path,
                    sha256: reference.sha256,
                }),
                cells
                    .into_iter()
                    .map(|cell| {
                        (
                            cell.row_key,
                            ChainCellInput {
                                cell: cell.cell,
                                status: cell.status,
                                detail: cell.detail,
                                evidence: cell.evidence,
                                bounded_profile: cell.bounded_profile,
                                input_domain: cell.input_domain,
                                assumptions: cell.assumptions,
                                excluded_behavior: cell.excluded_behavior,
                            },
                        )
                    })
                    .collect::<Vec<_>>(),
                Some(build_id),
            ),
            Ok(None) => (None, Vec::new(), None),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
            }
        };
    let matrix_supplied = chain_coverage_input.is_some();
    let main_runtime_observation = match (
        runtime_observation_inputs.record.as_ref(),
        runtime_observation_inputs.descriptor.as_ref(),
    ) {
        (Some(record), Some(descriptor)) => Some(project_runtime_observation(
            record,
            descriptor,
            &source,
            runtime_source_bytes
                .as_deref()
                .expect("runtime descriptor has a source snapshot"),
            chain_build_id.as_deref(),
        )),
        _ => None,
    };
    let mut atoms: Vec<ClaimGraphAtom> = Vec::new();
    for item in &source_items {
        match item {
            Item::Atom(atom) => {
                let display_name = atom.name.clone();
                let chain_row = matrix_supplied.then(|| {
                    chain_cells
                        .iter()
                        .filter(|(row_key, _)| row_key == &display_name)
                        .map(|(_, cell)| cell.clone())
                        .collect::<Vec<_>>()
                });
                let kernel_evidence = proof_cert.as_ref().map(|(cert, pinned)| {
                    proof_cert_kernel_evidence(
                        cert,
                        pinned,
                        &display_name,
                        &current_atoms,
                        &module_env,
                    )
                });
                let runtime_observation =
                    runtime_observation_inputs.descriptor.as_ref().map(|_| {
                        if !source_has_main || display_name != "main" {
                            unchecked_runtime_observation(RUNTIME_OBSERVATION_ENTRY_REASON)
                        } else {
                            main_runtime_observation
                                .as_ref()
                                .expect("descriptor has a pinned record")
                                .clone()
                        }
                    });
                atoms.push(build_atom_with_runtime_observation(
                    atom,
                    &module_env,
                    display_name,
                    chain_row.as_deref(),
                    kernel_evidence.as_ref(),
                    runtime_observation.as_ref(),
                ));
            }
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let display_name = format!("{}::{}", impl_block.struct_name, method.name);
                    let chain_row = matrix_supplied.then(|| {
                        chain_cells
                            .iter()
                            .filter(|(row_key, _)| row_key == &display_name)
                            .map(|(_, cell)| cell.clone())
                            .collect::<Vec<_>>()
                    });
                    let kernel_evidence = proof_cert.as_ref().map(|(cert, pinned)| {
                        proof_cert_kernel_evidence(
                            cert,
                            pinned,
                            &display_name,
                            &current_atoms,
                            &module_env,
                        )
                    });
                    let runtime_observation =
                        runtime_observation_inputs.descriptor.as_ref().map(|_| {
                            if !source_has_main || display_name != "main" {
                                unchecked_runtime_observation(RUNTIME_OBSERVATION_ENTRY_REASON)
                            } else {
                                main_runtime_observation
                                    .as_ref()
                                    .expect("descriptor has a pinned record")
                                    .clone()
                            }
                        });
                    atoms.push(build_atom_with_runtime_observation(
                        method,
                        &module_env,
                        display_name,
                        chain_row.as_deref(),
                        kernel_evidence.as_ref(),
                        runtime_observation.as_ref(),
                    ));
                }
            }
            _ => {}
        }
    }
    let report = RefinementClaimGraphReport::new_with_runtime_observation(
        input,
        chain_coverage_input,
        proof_cert_input,
        runtime_observation_inputs.report_input,
        atoms,
    );

    match format {
        "json" => match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("error: failed to serialize refinement claim graph: {error}");
                std::process::exit(crate::commands::verify::EXIT_INTERNAL_ERROR);
            }
        },
        "text" => print_text_report(&report),
        _ => {
            eprintln!("error: unsupported format `{format}` (expected text or json)");
            std::process::exit(crate::commands::verify::EXIT_USAGE_ERROR);
        }
    }
}

fn load_proof_cert(args: &[String]) -> Result<ProofCertificateLoad, String> {
    if args.is_empty() {
        return Ok((None, None));
    }
    if args.len() != 2 {
        return Err("--proof-cert requires exactly PATH and SHA256".to_owned());
    }
    let path = Path::new(&args[0]);
    let bytes = super::input::read_regular(path, MAX_PROOF_CERT_BYTES)
        .map_err(|error| format!("invalid proof certificate input: {error}"))?;
    let digest = mumei_core::native_bundle::sha256(&bytes);
    if digest != args[1] {
        return Err("proof certificate SHA-256 does not match the pinned digest".to_owned());
    }
    let cert = proof_cert::load_certificate_from_bytes(path, &bytes)?;
    let pinned = PinnedInput {
        path: args[0].clone(),
        sha256: digest,
    };
    Ok((Some(pinned.clone()), Some((cert, pinned))))
}

fn load_runtime_observation_inputs(
    record_args: &[String],
    descriptor_args: &[String],
) -> Result<RuntimeObservationInputs, String> {
    if record_args.is_empty() {
        if !descriptor_args.is_empty() {
            return Err("--runtime-observation requires --native-bundle-record".to_owned());
        }
        return Ok(RuntimeObservationInputs {
            record: None,
            descriptor: None,
            report_input: None,
        });
    }
    if record_args.len() != 2 {
        return Err("--native-bundle-record requires exactly PATH and BUILD_ID".to_owned());
    }
    if !descriptor_args.is_empty() && descriptor_args.len() != 2 {
        return Err("--runtime-observation requires exactly PATH and SHA256".to_owned());
    }

    let record_path = Path::new(&record_args[0]);
    let record_bytes = super::input::read_regular(record_path, MAX_NATIVE_BUNDLE_RECORD_BYTES)
        .map_err(|error| format!("invalid native bundle record input: {error}"))?;
    let build_id = record_args[1].clone();
    if native_bundle::sha256(&record_bytes) != build_id {
        return Err("native bundle record SHA-256 does not match the pinned build ID".to_owned());
    }
    let record_document: Value = serde_json::from_slice(&record_bytes)
        .map_err(|_| "native bundle record is not valid JSON".to_owned())?;
    let schema = record_document
        .get("schema")
        .and_then(Value::as_str)
        .ok_or_else(|| "native bundle record has no schema".to_owned())?;
    let record = if schema == native_bundle::SCHEMA || schema == native_bundle::LEGACY_SCHEMA_V1 {
        let pinned = native_bundle::load_pinned_record(&record_bytes, &build_id)
            .map_err(|error| format!("invalid native bundle record: {error}"))?;
        PinnedRuntimeRecord {
            path: record_args[0].clone(),
            build_id,
            kind: RuntimeRecordKind::Single,
            source_sha256: Some(pinned.source.source_sha256),
            main_atom_content_hash: Some(pinned.source.atom_content_hash),
            object_sha256: pinned
                .files
                .get(&BundleFile::Object)
                .map(|identity| identity.sha256.clone())
                .ok_or_else(|| "native bundle record is missing program.o".to_owned())?,
        }
    } else if schema == native_bundle::MODULE_SCHEMA
        || schema == native_bundle::LEGACY_MODULE_SCHEMA_V1
    {
        let pinned =
            native_bundle::load_pinned_module_record_with_options(&record_bytes, &build_id, true)
                .map_err(|error| format!("invalid native bundle record: {error}"))?;
        PinnedRuntimeRecord {
            path: record_args[0].clone(),
            build_id,
            kind: RuntimeRecordKind::Module {
                profile: pinned.profile,
            },
            source_sha256: Some(pinned.source.source_sha256),
            main_atom_content_hash: pinned
                .source
                .atoms
                .get("main")
                .map(|binding| binding.atom_content_hash.clone()),
            object_sha256: pinned
                .files
                .get(&BundleFile::Object)
                .map(|identity| identity.sha256.clone())
                .ok_or_else(|| "native bundle record is missing program.o".to_owned())?,
        }
    } else if schema == native_bundle::MULTIFILE_SCHEMA
        || schema == native_bundle::LEGACY_MULTIFILE_SCHEMA_V1
    {
        let pinned = native_bundle::load_pinned_multifile_record_with_options(
            &record_bytes,
            &build_id,
            true,
        )
        .map_err(|error| format!("invalid native bundle record: {error}"))?;
        PinnedRuntimeRecord {
            path: record_args[0].clone(),
            build_id,
            kind: RuntimeRecordKind::Multifile,
            source_sha256: Some(pinned.source.source_sha256),
            main_atom_content_hash: pinned
                .source
                .atoms
                .get("main")
                .map(|binding| binding.atom_content_hash.clone()),
            object_sha256: pinned
                .files
                .get(&BundleFile::Object)
                .map(|identity| identity.sha256.clone())
                .ok_or_else(|| "native bundle record is missing program.o".to_owned())?,
        }
    } else {
        return Err("unsupported native bundle record schema".to_owned());
    };

    let (descriptor, report_input) = if descriptor_args.is_empty() {
        (None, None)
    } else {
        let descriptor_path = Path::new(&descriptor_args[0]);
        let descriptor_bytes =
            super::input::read_regular(descriptor_path, MAX_RUNTIME_OBSERVATION_BYTES).map_err(
                |error| format!("invalid runtime observation descriptor input: {error}"),
            )?;
        let descriptor_sha256 = native_bundle::sha256(&descriptor_bytes);
        if descriptor_sha256 != descriptor_args[1] {
            return Err(
                "runtime observation descriptor SHA-256 does not match the pinned digest"
                    .to_owned(),
            );
        }
        let value = serde_json::from_slice(&descriptor_bytes)
            .map_err(|_| "runtime observation descriptor is not valid JSON".to_owned())?;
        let descriptor = PinnedRuntimeDescriptor {
            path: descriptor_args[0].clone(),
            sha256: descriptor_sha256.clone(),
            value,
        };
        let report_input = RuntimeObservationInput {
            record_path: record.path.clone(),
            build_id: record.build_id.clone(),
            descriptor_path: descriptor.path.clone(),
            descriptor_sha256,
            object_sha256: record.object_sha256.clone(),
            symbol: "main",
        };
        (Some(descriptor), Some(report_input))
    };

    Ok(RuntimeObservationInputs {
        record: Some(record),
        descriptor,
        report_input,
    })
}

fn check_runtime_source_snapshot(
    source: &str,
    source_bytes: &[u8],
) -> Result<(), RuntimeObservationProjection> {
    match crate::pipeline::decode_source_bytes(source_bytes) {
        Some(decoded_source) if decoded_source == source => Ok(()),
        _ => Err(unchecked_runtime_observation(
            "source changed during claim-graph inspection",
        )),
    }
}

fn project_runtime_observation(
    record: &PinnedRuntimeRecord,
    descriptor: &PinnedRuntimeDescriptor,
    source: &str,
    source_bytes: &[u8],
    chain_build_id: Option<&str>,
) -> RuntimeObservationProjection {
    if matches!(&record.kind, RuntimeRecordKind::Multifile) {
        return unchecked_runtime_observation(MULTIFILE_RUNTIME_OBSERVATION_REASON);
    }
    if descriptor.value["schema_version"] != "mumei.native-evidence-acceptance/v1" {
        return unchecked_runtime_observation(
            "runtime observation descriptor has an unsupported schema version",
        );
    }
    if descriptor.value["accepted"] != true {
        return unchecked_runtime_observation("runtime observation descriptor is not accepted");
    }
    if descriptor.value["scope"] != RUNTIME_OBSERVATION_SCOPE {
        return unchecked_runtime_observation(
            "runtime observation descriptor scope is not supported by this profile",
        );
    }
    let Some(checks) = descriptor.value["checks_performed"].as_array() else {
        return unchecked_runtime_observation(
            "runtime observation descriptor does not contain all required checks",
        );
    };
    let required_checks = [
        "os_exit_status_observation",
        "os_stdout_observation",
        "os_stderr_observation",
        "runtime_observation_semantics",
    ];
    if !required_checks
        .iter()
        .all(|required| checks.iter().any(|check| check.as_str() == Some(required)))
    {
        return unchecked_runtime_observation(
            "runtime observation descriptor does not contain all required checks",
        );
    }
    if descriptor.value["pin_envelope"] != "recorded" {
        return unchecked_runtime_observation(
            "runtime observation descriptor does not have a recorded pin envelope",
        );
    }
    let Some(evidence_fingerprint) = descriptor.value["evidence_fingerprint"].as_str() else {
        return unchecked_runtime_observation(
            "observation descriptor is not bound to this native bundle record",
        );
    };
    if evidence_fingerprint != record.build_id {
        return unchecked_runtime_observation(
            "observation descriptor is not bound to this native bundle record",
        );
    }
    if chain_build_id.is_some_and(|build_id| build_id != record.build_id) {
        return unchecked_runtime_observation(
            "runtime observation build differs from chain-coverage build",
        );
    }

    let Some(record_source_sha256) = record.source_sha256.as_deref() else {
        return unchecked_runtime_observation(
            "native bundle record does not bind a source snapshot",
        );
    };
    if let Err(projection) = check_runtime_source_snapshot(source, source_bytes) {
        return projection;
    }
    if native_bundle::sha256(source_bytes) != record_source_sha256 {
        return unchecked_runtime_observation("native bundle record source is stale");
    }
    let current_atom_content_hash = match &record.kind {
        RuntimeRecordKind::Single => native_bundle::prepare_source(source)
            .map(|(binding, _)| binding.atom_content_hash)
            .ok(),
        RuntimeRecordKind::Module { profile } => {
            let admission =
                native_bundle::module_refined_admission_with_options(profile, true).ok();
            admission
                .and_then(|admission| native_bundle::prepare_module_source(source, admission).ok())
                .and_then(|parts| {
                    parts
                        .0
                        .atoms
                        .get("main")
                        .map(|atom| atom.atom_content_hash.clone())
                })
        }
        RuntimeRecordKind::Multifile => None,
    };
    let Some(current_atom_content_hash) = current_atom_content_hash else {
        return unchecked_runtime_observation(
            "current source cannot be prepared under the native bundle record profile",
        );
    };
    let Some(record_atom_content_hash) = record.main_atom_content_hash.as_deref() else {
        return unchecked_runtime_observation(
            "native bundle record does not bind the entry atom main",
        );
    };
    if current_atom_content_hash != record_atom_content_hash {
        return unchecked_runtime_observation(
            "main atom content hash does not match the native bundle record",
        );
    }
    if record.object_sha256.is_empty() {
        return unchecked_runtime_observation("native bundle record is missing program.o");
    }

    RuntimeObservationProjection {
        status: EdgeStatus::Checked,
        reason: format!(
            "pinned runtime observation of object program.o (sha256 {}), entry symbol main, matched every runtime-observation pin of native bundle {}",
            record.object_sha256, record.build_id
        ),
        bounded_profile: Some(RUNTIME_OBSERVATION_PROFILE.to_owned()),
        input_domain: Some(
            "one no-argument invocation with closed stdin, empty environment, executable-directory working directory, 30000 ms timeout and 65536-byte per-channel cap, on some host of the descriptor's recorded os/arch"
                .to_owned(),
        ),
        evidence: Some(EvidenceReference {
            kind: "native_runtime_observation".to_owned(),
            sha256: descriptor.sha256.clone(),
            entry: "main".to_owned(),
        }),
        excluded_behavior: vec![
            "other arguments, inputs, environments or invocations".to_owned(),
            "historical execution".to_owned(),
            "ABI, process and runtime semantics beyond the exit status, stdout and stderr digests"
                .to_owned(),
            "producer authenticity of the acceptance descriptor".to_owned(),
        ],
        assumptions: vec![
            "the acceptance descriptor was emitted by mumei native-bundle accept-observations and is unsigned"
                .to_owned(),
            "loader, operating system and hardware are trusted".to_owned(),
            "a single finite observation is not a deductive proof of the atom contract".to_owned(),
        ],
    }
}

fn unchecked_runtime_observation(reason: &str) -> RuntimeObservationProjection {
    RuntimeObservationProjection {
        status: EdgeStatus::Unchecked,
        reason: reason.to_owned(),
        bounded_profile: None,
        input_domain: None,
        evidence: None,
        excluded_behavior: Vec::new(),
        assumptions: Vec::new(),
    }
}

fn print_text_report(report: &RefinementClaimGraphReport) {
    println!("refinement claim graph: {}", report.file);
    println!("schema: {}", report.schema);
    println!("boundary: {}", report.boundary);
    for atom in &report.atoms {
        println!("atom {}", atom.name);
        for edge in &atom.edges {
            println!(
                "  {} -> {}  {}  ({})",
                edge.from,
                edge.to,
                edge.status.as_str(),
                edge.source.as_str()
            );
        }
        println!(
            "  weakest: verification={}, execution={}",
            atom.weakest.verification.as_str(),
            atom.weakest.execution.as_str()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_source_snapshot_mismatch_projects_unchecked() {
        let projection = check_runtime_source_snapshot("analyzed source", b"changed source")
            .expect_err("different decoded source must be unchecked");

        assert_eq!(projection.status, EdgeStatus::Unchecked);
        assert_eq!(
            projection.reason,
            "source changed during claim-graph inspection"
        );
    }
}
