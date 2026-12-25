use crate::pipeline::{
    annotate_source_file, try_load_and_prepare_with_full_options_and_persistence,
};
use mumei_core::parser::{self, Item};
use mumei_core::refinement_claim_graph::{
    build_atom, ChainCellInput, ChainCoverageInput, ClaimGraphAtom, RefinementClaimGraphReport,
};
use std::path::Path;

pub(crate) fn cmd_inspect_claim_graph(input: &str, format: &str, chain_coverage: &[String]) {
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
                atoms.push(build_atom(
                    atom,
                    &module_env,
                    display_name,
                    chain_row.as_deref(),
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
                    atoms.push(build_atom(
                        method,
                        &module_env,
                        display_name,
                        chain_row.as_deref(),
                    ));
                }
            }
            _ => {}
        }
    }
    let report = RefinementClaimGraphReport::new(input, chain_coverage_input, atoms);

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
