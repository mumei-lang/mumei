use crate::pipeline::try_load_and_prepare_with_full_options_and_persistence;
use mumei_core::canonical_contract::{
    canonical_contract_atom_for_json_inspection, canonical_contract_atom_with_name, report,
    CanonicalContractReport,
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

    let build_atom = if format == "json" {
        canonical_contract_atom_for_json_inspection
    } else {
        canonical_contract_atom_with_name
    };
    let mut atoms = Vec::new();
    for item in &items {
        match item {
            Item::Atom(atom) => atoms.push(build_atom(atom, &module_env, atom.name.clone())),
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
                    atoms.push(build_atom(method, &module_env, qualified_name));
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
                let mut text = format!(
                    "{}: {}",
                    param.name,
                    param.type_name.as_deref().unwrap_or("<inferred>")
                );
                if param.consume {
                    text.push_str(" consume");
                }
                if param.reference != "value" {
                    text.push_str(&format!(" [{}]", param.reference));
                }
                if let Some(requires) = &param.fn_contract_requires {
                    text.push_str(&format!(" contract requires {requires}"));
                }
                if let Some(ensures) = &param.fn_contract_ensures {
                    text.push_str(&format!(" contract ensures {ensures}"));
                }
                text
            })
            .collect::<Vec<_>>()
            .join(", ");
        let generics = if atom.canonical.signature.type_params.is_empty() {
            String::new()
        } else {
            format!("<{}>", atom.canonical.signature.type_params.join(", "))
        };
        let return_type = atom
            .canonical
            .signature
            .return_type
            .as_deref()
            .or(atom.canonical.signature.inferred_return_type.as_deref())
            .unwrap_or("<inferred>");
        println!("  signature: {generics}({}) -> {}", params, return_type);
        for bound in &atom.canonical.signature.where_bounds {
            println!("    where {}: {}", bound.param, bound.bounds.join(" + "));
        }
        println!("  surface requires: {}", atom.surface.requires);
        println!("  surface ensures: {}", atom.surface.ensures);
        println!(
            "  caller requires obligation: {}",
            atom.canonical.caller_requires_obligation
        );
        println!("  semantic mode: {}", atom.canonical.semantic_mode);
        if let Some(value) = &atom.canonical.unsupported_semantics_value {
            println!("  unsupported semantics value: {value}");
        }
        if let Some(max_unroll) = atom.canonical.max_unroll {
            println!("  max unroll: {max_unroll}");
        }
        if let Some(str_bound) = atom.canonical.str_bound {
            println!("  string reasoning bound: {str_bound}");
        }
        if let Some(invariant) = &atom.canonical.invariant {
            println!("  invariant: {invariant}");
        }
        if !atom.canonical.consumed_params.is_empty() {
            println!(
                "  consumed params: {}",
                atom.canonical.consumed_params.join(", ")
            );
        }
        if !atom.canonical.resources.is_empty() {
            println!("  resources: {}", atom.canonical.resources.join(", "));
        }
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
                        format!(
                            "{negation}{}({})",
                            effect.name,
                            effect
                                .params
                                .iter()
                                .map(|param| param.value.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            println!("  effects: {effects}");
        }
        if !atom.canonical.effect_pre.is_empty() {
            println!("  effect pre-state overrides:");
            for (effect, state) in &atom.canonical.effect_pre {
                println!("    - {effect}: {state}");
            }
        }
        if !atom.canonical.effect_post.is_empty() {
            println!("  effect post-state requirements:");
            for (effect, state) in &atom.canonical.effect_post {
                println!("    - {effect}: {state}");
            }
        }
        if !atom.canonical.type_contracts.is_empty() {
            println!("  type contracts:");
            for contract in &atom.canonical.type_contracts {
                let mut roles = contract.parameters.clone();
                if contract.applies_to_result {
                    roles.push("result".to_string());
                }
                println!(
                    "    - {} ({}) [{}]",
                    contract.type_name,
                    roles.join(", "),
                    contract.resolution_status
                );
                for refined in &contract.refined_chain {
                    let unit = refined
                        .unit
                        .as_deref()
                        .map(|value| format!(", unit: {value}"))
                        .unwrap_or_default();
                    println!(
                        "      refined {} = {} where {} on {}{}",
                        refined.name, refined.base_type, refined.predicate, refined.operand, unit
                    );
                }
                for constraint in &contract.struct_field_constraints {
                    println!(
                        "      field {}: {} where {}",
                        constraint.field, constraint.type_name, constraint.constraint
                    );
                }
                for field_contract in &contract.struct_field_type_contracts {
                    println!(
                        "      field {} type {} [{}]",
                        field_contract.field,
                        field_contract.type_name,
                        field_contract.resolution_status
                    );
                    for refined in &field_contract.refined_chain {
                        println!(
                            "        refined {} = {} where {} on {}",
                            refined.name, refined.base_type, refined.predicate, refined.operand
                        );
                    }
                }
                for invariant in &contract.struct_invariants {
                    println!("      invariant: {invariant}");
                }
            }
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
