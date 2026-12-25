use crate::pipeline::{
    annotate_source_file, try_load_and_prepare_with_full_options_and_persistence,
};
use mumei_core::parser::{self, Item};
use mumei_core::proof_cert::{self, ProofCertificate};
use mumei_core::refinement_claim_graph::{
    build_atom_with_kernel_evidence, proof_cert_kernel_evidence, ChainCellInput,
    ChainCoverageInput, ClaimGraphAtom, PinnedInput, RefinementClaimGraphReport,
};
use std::path::Path;

const MAX_PROOF_CERT_BYTES: u64 = 32 * 1024 * 1024;

type LoadedProofCertificate = (ProofCertificate, PinnedInput);
type ProofCertificateLoad = (Option<PinnedInput>, Option<LoadedProofCertificate>);

pub(crate) fn cmd_inspect_claim_graph(
    input: &str,
    format: &str,
    chain_coverage: &[String],
    proof_cert_args: &[String],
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
    let current_atoms = module_env.atoms.values().collect::<Vec<_>>();

    let (chain_coverage_input, chain_cells) =
        match super::native_bundle::chain_coverage::claim_reference(
            chain_coverage,
            Path::new(input),
            &source,
        ) {
            Ok(Some((reference, cells))) => (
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
            ),
            Ok(None) => (None, Vec::new()),
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
            }
        };
    let matrix_supplied = chain_coverage_input.is_some();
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
                atoms.push(build_atom_with_kernel_evidence(
                    atom,
                    &module_env,
                    display_name,
                    chain_row.as_deref(),
                    kernel_evidence.as_ref(),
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
                    atoms.push(build_atom_with_kernel_evidence(
                        method,
                        &module_env,
                        display_name,
                        chain_row.as_deref(),
                        kernel_evidence.as_ref(),
                    ));
                }
            }
            _ => {}
        }
    }
    let report =
        RefinementClaimGraphReport::new(input, chain_coverage_input, proof_cert_input, atoms);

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
