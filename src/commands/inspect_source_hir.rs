use crate::pipeline::{
    annotate_source_file, try_load_and_prepare_with_full_options_and_persistence,
};
use mumei_core::parser::{self, Item};
use mumei_core::source_hir_correspondence::{
    check_atom, check_atom_with_name, report, SourceHirCorrespondenceReport,
};
use std::path::Path;

pub(crate) fn cmd_inspect_source_hir(input: &str, format: &str) {
    if Path::new(input).is_dir() {
        eprintln!(
            "error: inspect-source-hir currently accepts one .mm file, not a directory: {input}"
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

    // Monomorphization can drop unused generic definitions before the prepared
    // item list is returned. Report the source-file items instead so excluded
    // fragments remain visible as unsupported instead of disappearing.
    let mut source_items = match parser::parse_module_checked(&source) {
        Ok(items) => items,
        Err(failures) => {
            eprintln!(
                "error: source parsing became inconsistent after loading: {}",
                failures.join("; ")
            );
            std::process::exit(crate::commands::verify::EXIT_INTERNAL_ERROR);
        }
    };
    annotate_source_file(&mut source_items, input);

    let mut atoms = Vec::new();
    for item in &source_items {
        match item {
            Item::Atom(atom) => atoms.push(check_atom(atom, &module_env)),
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
                    atoms.push(check_atom_with_name(method, &module_env, qualified_name));
                }
            }
            _ => {}
        }
    }
    let report = report(input, atoms);

    match format {
        "json" => match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("error: failed to serialize source-HIR correspondence report: {error}");
                std::process::exit(crate::commands::verify::EXIT_INTERNAL_ERROR);
            }
        },
        "text" => print_text_report(&report),
        _ => {
            eprintln!("error: unsupported format `{format}` (expected text or json)");
            std::process::exit(crate::commands::verify::EXIT_USAGE_ERROR);
        }
    }

    if report.summary.total_atoms == 0 {
        std::process::exit(crate::commands::verify::EXIT_INCONCLUSIVE);
    }
    if report.summary.inconsistent > 0 {
        std::process::exit(crate::commands::verify::EXIT_REJECTED);
    }
    if report.summary.unchecked > 0 || report.summary.unsupported > 0 {
        std::process::exit(crate::commands::verify::EXIT_INCONCLUSIVE);
    }
}

fn print_text_report(report: &SourceHirCorrespondenceReport) {
    println!("source-HIR correspondence inspection: {}", report.file);
    println!("schema: {}", report.schema_version);
    println!("profile: {}", report.profile.name);
    println!("boundary: {}", report.boundary);
    println!();
    for atom in &report.atoms {
        println!("atom {}", atom.identity.name);
        println!("  status: {:?}", atom.status);
        println!(
            "  canonical contract hash: {}",
            atom.identity.canonical_contract_hash
        );
        println!("  HIR fingerprint: {}", atom.identity.hir_fingerprint);
        if atom.admission.status
            == mumei_core::source_hir_correspondence::AdmissionStatus::OutsideProfile
        {
            println!("  outside profile: {}", atom.admission.reasons.join(", "));
        }
        if !atom.admission.unavailable_reasons.is_empty() {
            println!(
                "  unavailable evidence: {}",
                atom.admission.unavailable_reasons.join(", ")
            );
        }
        for check in &atom.checks {
            println!("  {}: {:?} — {}", check.name, check.status, check.detail);
            for mismatch in &check.mismatches {
                println!(
                    "    {:?} at {}: expected {}, actual {}",
                    mismatch.kind, mismatch.path, mismatch.expected, mismatch.actual
                );
            }
        }
        println!(
            "  transformation edge: {:?} ({:?})",
            atom.transformation_edge.status, atom.transformation_edge.relation_kind
        );
        println!();
    }
    println!(
        "summary: {} total, {} checked, {} unchecked, {} unsupported, {} inconsistent",
        report.summary.total_atoms,
        report.summary.checked,
        report.summary.unchecked,
        report.summary.unsupported,
        report.summary.inconsistent
    );
}
