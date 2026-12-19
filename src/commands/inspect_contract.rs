use crate::pipeline::try_load_and_prepare_with_full_options_and_persistence;
use mumei_core::canonical_contract::{
    canonical_contract_atom, canonical_contract_atom_with_name, report, CanonicalContractReport,
};
use mumei_core::parser::Item;
use std::path::Path;

pub(crate) fn cmd_inspect_contract(input: &str, format: &str) {
    if Path::new(input).is_dir() {
        eprintln!(
            "error: inspect-contract currently accepts one .mm file, not a directory: {input}"
        );
        std::process::exit(crate::commands::verify::EXIT_USAGE_ERROR);
    }

    let (items, module_env, _imports, _source) =
        match try_load_and_prepare_with_full_options_and_persistence(input, false, false, false) {
            Ok(prepared) => prepared,
            Err(error) => {
                eprintln!("error: {error}");
                std::process::exit(crate::commands::verify::EXIT_INPUT_ERROR);
            }
        };

    let mut atoms = Vec::new();
    for item in &items {
        match item {
            Item::Atom(atom) => atoms.push(canonical_contract_atom(atom, &module_env)),
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
                    atoms.push(canonical_contract_atom_with_name(
                        method,
                        &module_env,
                        qualified_name,
                    ));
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
                eprintln!("error: failed to serialize canonical contract report: {error}");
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

fn print_text_report(report: &CanonicalContractReport) {
    println!("canonical contract inspection: {}", report.file);
    println!("schema: {}", report.schema);
    println!("boundary: {}", report.boundary);
    println!();
    for atom in &report.atoms {
        println!("atom {}", atom.name);
        println!(
            "  canonical contract hash: {}",
            atom.canonical_contract_hash
        );
        println!("  atom content hash: {}", atom.atom_content_hash);
        let params = atom
            .canonical
            .signature
            .params
            .iter()
            .map(|param| {
                format!(
                    "{}: {}",
                    param.name,
                    param.type_name.as_deref().unwrap_or("<inferred>")
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let return_type = atom
            .canonical
            .signature
            .return_type
            .as_deref()
            .or(atom.canonical.signature.inferred_return_type.as_deref())
            .unwrap_or("<inferred>");
        println!("  signature: ({}) -> {}", params, return_type);
        println!("  surface requires: {}", atom.surface.requires);
        println!("  surface ensures: {}", atom.surface.ensures);
        println!(
            "  caller requires obligation: {}",
            atom.canonical.caller_requires_obligation
        );
        println!("  semantic mode: {}", atom.canonical.semantic_mode);
        println!("  trust level: {}", atom.canonical.trust_level);
        if !atom.canonical.trust_boundaries.is_empty() {
            println!(
                "  trust boundaries: {}",
                atom.canonical.trust_boundaries.join(", ")
            );
        }
        println!(
            "  logic fragments: {} ({})",
            if atom.canonical.logic_fragment_tags.is_empty() {
                "none".to_string()
            } else {
                atom.canonical.logic_fragment_tags.join(", ")
            },
            atom.canonical.decidable_fragment_status
        );
        println!("  verification views:");
        println!(
            "    body requires: {}",
            atom.canonical.verification_views.body_requires
        );
        println!(
            "    caller requires: {}",
            atom.canonical.verification_views.caller_requires
        );
        println!(
            "    body ensures: {}",
            atom.canonical.verification_views.body_ensures
        );
        println!(
            "    caller ensures: {}",
            atom.canonical.verification_views.caller_ensures
        );
        if !atom.canonical.clauses.is_empty() {
            println!("  canonical clauses:");
            for clause in &atom.canonical.clauses {
                let label = clause
                    .label
                    .as_deref()
                    .map(|value| format!(", label: {value}"))
                    .unwrap_or_default();
                println!(
                    "    - {} [{}, {}{}] {}",
                    clause.kind, clause.mode, clause.lowering_status, label, clause.text
                );
            }
        }
        if !atom.canonical.quantifiers.is_empty() {
            println!("  quantifiers:");
            for quantifier in &atom.canonical.quantifiers {
                println!(
                    "    - {}({}, {}, {}, {}) [{}]",
                    quantifier.kind,
                    quantifier.var,
                    quantifier.start,
                    quantifier.end,
                    quantifier.condition,
                    quantifier.lowering_status
                );
            }
        }
        if let Some(decreases) = &atom.canonical.decreases {
            println!("  decreases: {decreases}");
        }
        if !atom.canonical.effects.is_empty() {
            let effects = atom
                .canonical
                .effects
                .iter()
                .map(|effect| {
                    let negation = if effect.negated { "!" } else { "" };
                    if effect.params.is_empty() {
                        format!("{negation}{}", effect.name)
                    } else {
                        format!("{negation}{}({})", effect.name, effect.params.join(", "))
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            println!("  effects: {effects}");
        }
        if !atom
            .canonical
            .verification_views
            .dropped_conjuncts
            .is_empty()
        {
            println!("  dropped conjuncts by verification view:");
            for dropped in &atom.canonical.verification_views.dropped_conjuncts {
                println!("    - {}: {}", dropped.view, dropped.conjuncts.join(" && "));
            }
        }
        if atom.warnings.is_empty() {
            println!("  warnings: none");
        } else {
            println!("  warnings:");
            for warning in &atom.warnings {
                println!("    - [{}] {}", warning.code, warning.message);
            }
        }
        println!();
    }
    println!(
        "summary: {} atom(s), {} warning(s), {} unlowerable clause(s), {} unlowerable quantifier(s)",
        report.summary.total_atoms,
        report.summary.warning_count,
        report.summary.unlowerable_clauses,
        report.summary.unlowerable_quantifiers
    );
}
