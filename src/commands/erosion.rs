use crate::cli::ErosionFormat;
use crate::pipeline::{decode_source_bytes, try_prepare_source};
use mumei_core::{erosion, parser};

fn read_erosion_source(path: &str) -> Result<(Vec<u8>, String), String> {
    let bytes = std::fs::read(path).map_err(|error| format!("Could not read '{path}': {error}"))?;
    let source = decode_source_bytes(&bytes)
        .ok_or_else(|| format!("Could not read '{path}': unsupported source encoding"))?;
    Ok((bytes, source))
}

pub(crate) fn cmd_erosion(
    candidate: &str,
    baseline: &str,
    format: ErosionFormat,
    enable_vacuity_check: bool,
) -> i32 {
    let (candidate_bytes, candidate_source) = match read_erosion_source(candidate) {
        Ok(input) => input,
        Err(error) => return input_error(&error),
    };
    let (candidate_items, module_env, _, candidate_source) =
        match try_prepare_source(candidate, candidate_source, false, false, false, false) {
            Ok(loaded) => loaded,
            Err(error) => return input_error(&error),
        };
    let generic_candidate = match parser::parse_module_checked(&candidate_source) {
        Ok(items) => items,
        Err(errors) => {
            return input_error(&format!(
                "could not parse candidate '{candidate}': {}",
                errors.join("\n")
            ))
        }
    };
    let (baseline_bytes, baseline_source) = match read_erosion_source(baseline) {
        Ok(input) => input,
        Err(error) => return input_error(&error),
    };
    let baseline_items = match parser::parse_module_checked(&baseline_source) {
        Ok(items) => items,
        Err(errors) => {
            return input_error(&format!(
                "could not parse baseline '{baseline}': {}",
                errors.join("\n")
            ))
        }
    };

    let report = erosion::compare_contracts_with_options(
        baseline,
        candidate,
        &baseline_items,
        &candidate_items,
        &generic_candidate,
        &module_env,
        &erosion::ErosionOptions {
            enable_vacuity_check,
        },
    )
    .with_input_digests(&baseline_bytes, &candidate_bytes);
    match format {
        ErosionFormat::Json => match serde_json::to_string(&report) {
            Ok(output) => println!("{output}"),
            Err(error) => {
                return input_error(&format!("could not serialize erosion report: {error}"))
            }
        },
        ErosionFormat::Markdown => print!("{}", erosion::render_markdown(&report)),
        ErosionFormat::Text => {
            println!(
                "Contract erosion {}: {} checked, {} eroded, {} added.",
                report.status,
                report.totals.checked,
                report.totals.eroded,
                report.added.len()
            );
            for atom in &report.atoms {
                for finding in atom.findings.iter().filter(|finding| finding.is_eroded()) {
                    println!("  {}: {}", atom.name, finding_text(finding));
                }
            }
            if !report.added.is_empty() {
                println!("  Added atoms: {}", report.added.join(", "));
            }
        }
    }

    if report.status == "pass" {
        0
    } else {
        1
    }
}

fn finding_text(finding: &erosion::ErosionFinding) -> String {
    let mut text = finding.status.clone();
    if let Some(reason_code) = &finding.reason_code {
        text.push_str(&format!(" [{reason_code}]"));
    }
    text.push_str(&format!(" ({})", finding.detail));
    if let Some(next_check) = &finding.next_check {
        text.push_str(&format!("; next: {next_check}"));
    }
    text
}

fn input_error(message: &str) -> i32 {
    eprintln!("erosion input error: {message}");
    4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solver_unknown_text_includes_the_code_and_next_check() {
        let finding: erosion::ErosionFinding = serde_json::from_value(serde_json::json!({
            "status": "inconclusive",
            "reason_code": "solver_unknown",
            "detail": "Z3 could not decide the pre refinement: timeout",
            "next_check": "Review the solver reason and simplify the implication or prove it separately.",
        }))
        .unwrap();
        assert_eq!(
            finding_text(&finding),
            "inconclusive [solver_unknown] (Z3 could not decide the pre refinement: timeout); next: Review the solver reason and simplify the implication or prove it separately."
        );
    }
}
