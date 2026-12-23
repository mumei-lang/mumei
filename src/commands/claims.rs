use crate::pipeline::{read_source_file, try_load_and_prepare_with_full_options_and_persistence};
use mumei_core::claimbook::dual_checker::{self, Blocker};
use mumei_core::claimbook::external_check::{
    CurrentInputs, ExternalCheckClaim, ExternalCheckProjection,
};
use mumei_core::claimbook::trust_gate::TrustGate;
use mumei_core::claimbook::trust_inventory::TrustInventory;
use mumei_core::claimbook::{
    attach_controls, attach_observations, attach_transformation_cells, create_claimbook,
    fails_discrimination_gate, limiting_premises_text, refresh_upper_summary, render_markdown,
    SealGrade,
};
use mumei_core::native_bundle::{is_digest, sha256};
use mumei_core::parser::Item;
use mumei_core::{controls, observe, parser, proof_cert, verification::ModuleEnv};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

const MAX_IMPORTED_CERTIFICATE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TRUST_GATE_INPUT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_EXTERNAL_CHECK_CLAIM_BYTES: u64 = 64 * 1024;
const MAX_EXTERNAL_CHECK_INPUT_BYTES: u64 = 32 * 1024 * 1024;
const CLAIMBOOK_JSON: &str = "claimbook.json";
const TRUST_INVENTORY_JSON: &str = "trust-inventory.json";
const CLAIMBOOK_MARKDOWN: &str = "CLAIMBOOK.md";

pub(crate) struct ClaimsOptions<'a> {
    pub(crate) cert_arg: Option<&'a str>,
    pub(crate) allow_lean_verified: bool,
    pub(crate) format: &'a str,
    pub(crate) out_dir: &'a str,
    pub(crate) trust_inventory: bool,
    pub(crate) trust_baseline: Option<&'a str>,
    pub(crate) trust_approvals: Option<&'a str>,
    pub(crate) observations: Option<&'a str>,
    pub(crate) chain_coverage: &'a [String],
    pub(crate) external_check_claim: &'a [PathBuf],
    pub(crate) require_dual_checker: &'a [String],
    pub(crate) controls_enabled: bool,
    pub(crate) max_mutants: usize,
    pub(crate) require_discriminating: bool,
    pub(crate) require_complete: bool,
    pub(crate) require_grade: Option<&'a str>,
    pub(crate) require_evidence_acceptance: &'a [String],
}

fn collect_trust_inventory(
    input: &str,
    source: &str,
    cert: Option<&proof_cert::ProofCertificate>,
    env: &ModuleEnv,
) -> Result<TrustInventory, String> {
    let mut sources = BTreeMap::from([(input.to_owned(), parser::parse_module(source))]);
    let mut imported_certificates = BTreeMap::new();
    for module in env.import_closure.get(input).into_iter().flatten() {
        let imported_source = read_source_file(module)
            .map_err(|error| format!("Could not read imported module '{module}': {error}"))?;
        sources.insert(module.clone(), parser::parse_module(&imported_source));
        if let Some(certificate) = load_imported_inventory_certificate(Path::new(module))? {
            imported_certificates.insert(module.clone(), certificate);
        }
    }
    let mut certificates = imported_certificates
        .iter()
        .map(|(module, cert)| (module.clone(), cert))
        .collect::<BTreeMap<_, _>>();
    if let Some(cert) = cert {
        certificates.insert(input.to_owned(), cert);
    }
    let cwd = std::env::current_dir()
        .map_err(|error| format!("Could not get working directory: {error}"))?;
    Ok(TrustInventory::collect(&sources, &certificates, env, &cwd))
}

fn load_imported_inventory_certificate(
    module: &Path,
) -> Result<Option<proof_cert::ProofCertificate>, String> {
    let path = module.with_extension("proof.json");
    let error = |reason: &str| {
        format!(
            "Could not load imported proof certificate for '{}': {reason}",
            module.display()
        )
    };
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error("cannot inspect component")),
        Ok(_) => {}
    }
    let bytes = super::input::read_regular(&path, MAX_IMPORTED_CERTIFICATE_BYTES).map_err(error)?;
    let certificate: proof_cert::ProofCertificate =
        serde_json::from_slice(&bytes).map_err(|_| error("invalid certificate JSON"))?;
    let source: PathBuf = Path::new(&certificate.file)
        .components()
        .filter(|component| *component != Component::CurDir)
        .collect();
    if source.as_os_str().is_empty() || !module.ends_with(source) {
        return Err(error("certificate identifies a different module"));
    }
    proof_cert::validate_certificate_translator_versions(&certificate)
        .map_err(|_| error("invalid Lean translator metadata"))?;
    Ok(Some(certificate))
}

fn same_existing_file(input: &Path, output: &Path) -> bool {
    let (Ok(input), Ok(output)) = (input.canonicalize(), output.canonicalize()) else {
        return false;
    };
    if input == output {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(input), Ok(output)) = (input.metadata(), output.metadata()) {
            return input.dev() == output.dev() && input.ino() == output.ino();
        }
    }
    false
}

fn project_external_check(paths: &[PathBuf]) -> Result<Option<ExternalCheckProjection>, String> {
    let [claim, artifact, toolchain, options, profile] = paths else {
        return if paths.is_empty() {
            Ok(None)
        } else {
            Err("expected claim, artifact, toolchain, options and profile".to_owned())
        };
    };
    let read = |label, path: &Path, limit| {
        super::input::read_regular(path, limit)
            .map_err(|error| format!("cannot read {label}: {error}"))
    };
    let claim = ExternalCheckClaim::parse(&read("claim", claim, MAX_EXTERNAL_CHECK_CLAIM_BYTES)?)?;
    let read_input = |label, path: &Path| read(label, path, MAX_EXTERNAL_CHECK_INPUT_BYTES);
    Ok(Some(claim.project(CurrentInputs {
        artifact: &read_input("artifact", artifact)?,
        toolchain: &read_input("toolchain", toolchain)?,
        options: &read_input("options", options)?,
        profile: &read_input("profile", profile)?,
    })))
}

fn load_dual_check_bridge(
    path: &Path,
    expected_digest: &str,
) -> Result<proof_cert::ProofCertificate, Blocker> {
    let expected_digest = expected_digest.to_ascii_lowercase();
    if !is_digest(&expected_digest) {
        return Err(Blocker::BridgeDigestMismatch);
    }
    let bytes = super::input::read_regular(path, MAX_IMPORTED_CERTIFICATE_BYTES)
        .map_err(|_| Blocker::BridgeInputUnavailable)?;
    // The caller supplies this pin from the trusted bridge run. Comparing bytes
    // binds that output; it does not establish who ran the bridge.
    if sha256(&bytes) != expected_digest {
        return Err(Blocker::BridgeDigestMismatch);
    }
    serde_json::from_slice(&bytes).map_err(|_| Blocker::BridgeInputInvalid)
}

pub(crate) fn cmd_claims(input: &str, options: ClaimsOptions<'_>) {
    let ClaimsOptions {
        cert_arg,
        allow_lean_verified,
        format,
        out_dir,
        trust_inventory,
        trust_baseline,
        trust_approvals,
        observations,
        chain_coverage,
        external_check_claim,
        require_dual_checker,
        controls_enabled,
        max_mutants,
        require_discriminating,
        require_complete,
        require_grade,
        require_evidence_acceptance,
    } = options;
    let output_dir = Path::new(out_dir);
    let write_json = matches!(format, "json" | "both");
    let write_markdown = matches!(format, "md" | "both");
    let report_outputs = [
        (write_json, CLAIMBOOK_JSON),
        (
            write_json && (trust_inventory || trust_baseline.is_some()),
            TRUST_INVENTORY_JSON,
        ),
        (write_markdown, CLAIMBOOK_MARKDOWN),
    ];
    for (enabled, artifact) in report_outputs {
        if enabled
            && external_check_claim
                .iter()
                .any(|path| same_existing_file(path, &output_dir.join(artifact)))
        {
            eprintln!("❌ --external-check-claim must not refer to the {artifact} output");
            std::process::exit(super::verify::EXIT_INPUT_ERROR);
        }
    }
    let external_check = project_external_check(external_check_claim).unwrap_or_else(|error| {
        eprintln!("❌ --external-check-claim: {error}");
        std::process::exit(super::verify::EXIT_INPUT_ERROR);
    });
    if let Some(matrix) = chain_coverage.first() {
        for (enabled, artifact) in report_outputs {
            if enabled && same_existing_file(Path::new(matrix), &output_dir.join(artifact)) {
                eprintln!("❌ --chain-coverage must not refer to the {artifact} output");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        }
    }
    if let Some(baseline) = trust_baseline {
        for (flag, path) in [
            ("--trust-baseline", Some(baseline)),
            ("--trust-approvals", trust_approvals),
        ] {
            let Some(path) = path else { continue };
            for (enabled, artifact) in report_outputs {
                if enabled && same_existing_file(Path::new(path), &output_dir.join(artifact)) {
                    eprintln!("❌ {flag} must not refer to the {artifact} output");
                    std::process::exit(super::verify::EXIT_INPUT_ERROR);
                }
            }
        }
    }
    let cert_path = cert_arg
        .map(PathBuf::from)
        .unwrap_or_else(|| super::verify::proof_certificate_path(input, None));
    if let [bridge, _] = require_dual_checker {
        for path in [Path::new(bridge), cert_path.as_path(), Path::new(input)] {
            if report_outputs
                .iter()
                .any(|(enabled, name)| *enabled && same_existing_file(path, &output_dir.join(name)))
            {
                eprintln!("❌ --require-dual-checker inputs must not refer to a Claim Book output");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        }
    }
    let cert = if cert_path.exists() {
        match proof_cert::load_certificate(&cert_path) {
            Ok(cert) => Some(cert),
            Err(error) => {
                eprintln!("❌ {error}");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        }
    } else if let Some(cert_arg) = cert_arg {
        eprintln!("❌ Proof certificate not found: {cert_arg}");
        std::process::exit(super::verify::EXIT_INPUT_ERROR);
    } else {
        None
    };

    let (items, module_env, _imports, source) =
        match try_load_and_prepare_with_full_options_and_persistence(
            input,
            false,
            allow_lean_verified,
            false,
        ) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("❌ {error}");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        };
    let controls_enabled = controls_enabled || require_discriminating;
    let mut atoms: Vec<&parser::Atom> = items
        .iter()
        .filter_map(|item| {
            if let Item::Atom(atom) = item {
                Some(atom)
            } else {
                None
            }
        })
        .collect();
    let mut qualified_methods = Vec::new();
    for item in &items {
        if let Item::ImplBlock(implementation) = item {
            for method in &implementation.methods {
                let mut qualified = method.clone();
                qualified.name = format!("{}::{}", implementation.struct_name, method.name);
                qualified_methods.push(qualified);
            }
        }
    }
    atoms.extend(qualified_methods.iter());

    let mut book = create_claimbook(
        input,
        cert_path.display().to_string(),
        cert.as_ref(),
        &atoms,
        allow_lean_verified,
        Some(&module_env),
    );
    book.external_check = external_check;
    if let [bridge, digest] = require_dual_checker {
        let bridge = load_dual_check_bridge(Path::new(bridge), digest);
        book.dual_checker_release = Some(dual_checker::evaluate(
            &book,
            &parser::parse_module(&source),
            cert.as_ref(),
            bridge.as_ref().map_err(|reason| *reason),
        ));
    }
    if let Some((reference, transformation_cells)) =
        super::native_bundle::chain_coverage::claim_reference(
            chain_coverage,
            Path::new(input),
            &source,
        )
        .unwrap_or_else(|error| {
            eprintln!("❌ {error}");
            std::process::exit(super::verify::EXIT_INPUT_ERROR);
        })
    {
        book.chain_coverage = Some(reference);
        attach_transformation_cells(&mut book, transformation_cells);
    }
    if trust_inventory || trust_baseline.is_some() {
        let inventory = collect_trust_inventory(input, &source, cert.as_ref(), &module_env)
            .unwrap_or_else(|error| {
                eprintln!("❌ {error}");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            });
        if let Some(path) = trust_baseline {
            let read = |label, path| {
                super::input::read_regular_no_symlinks(Path::new(path), MAX_TRUST_GATE_INPUT_BYTES)
                    .unwrap_or_else(|error| {
                        eprintln!("Trust Gate: rejected (could not read {label}: {error})");
                        std::process::exit(super::verify::EXIT_REJECTED);
                    })
            };
            let baseline = read("baseline", path);
            let approvals = trust_approvals.map(|path| read("approvals", path));
            book.trust_gate = Some(
                TrustGate::evaluate(&inventory, &baseline, approvals.as_deref()).unwrap_or_else(
                    |error| {
                        eprintln!("Trust Gate: rejected ({error})");
                        std::process::exit(super::verify::EXIT_REJECTED);
                    },
                ),
            );
        }
        book.trust_inventory = Some(inventory);
    }
    if let Some(observations_path) = observations {
        let harvest_json = fs::read_to_string(observations_path).unwrap_or_else(|error| {
            eprintln!("❌ Error: could not read harvest '{observations_path}': {error}");
            std::process::exit(super::verify::EXIT_INPUT_ERROR);
        });
        let report = observe::analyze(
            input,
            observations_path,
            &harvest_json,
            &items,
            &items,
            &module_env,
            None,
        )
        .unwrap_or_else(|error| {
            eprintln!("❌ Error: {error}");
            std::process::exit(super::verify::EXIT_INPUT_ERROR);
        });
        attach_observations(&mut book, &report.results);
    }
    if controls_enabled {
        let report = controls::analyze(input, &items, &items, &module_env, None, max_mutants)
            .unwrap_or_else(|error| {
                eprintln!("❌ Error: {error}");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            });
        attach_controls(&mut book, &report.atoms);
    }
    refresh_upper_summary(&mut book);
    if let Err(error) = fs::create_dir_all(output_dir) {
        eprintln!(
            "❌ Could not create output directory '{}': {error}",
            out_dir
        );
        std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
    }

    if write_json {
        let path = output_dir.join(CLAIMBOOK_JSON);
        let json = match serde_json::to_string_pretty(&book) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("❌ Could not serialize Claim Book: {error}");
                std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
            }
        };
        if let Err(error) = fs::write(&path, json) {
            eprintln!("❌ Could not write '{}': {error}", path.display());
            std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
        }
        if let Some(inventory) = &book.trust_inventory {
            let path = output_dir.join(TRUST_INVENTORY_JSON);
            let result = serde_json::to_vec_pretty(inventory)
                .map_err(std::io::Error::other)
                .and_then(|json| fs::write(&path, json));
            if let Err(error) = result {
                eprintln!("❌ Could not write '{}': {error}", path.display());
                std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
            }
        }
    }
    if write_markdown {
        let path = output_dir.join(CLAIMBOOK_MARKDOWN);
        if let Err(error) = fs::write(&path, render_markdown(&book)) {
            eprintln!("❌ Could not write '{}': {error}", path.display());
            std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
        }
    }

    let grades = book
        .summary
        .by_effective_grade
        .iter()
        .map(|(grade, count)| format!("{grade:?}({})={count}", grade.label()))
        .collect::<Vec<_>>()
        .join(", ");
    let freshness = book
        .summary
        .by_freshness
        .iter()
        .map(|(state, count)| format!("{state:?}={count}").to_lowercase())
        .collect::<Vec<_>>()
        .join(", ");
    println!(
        "Claim Book: {} atoms; effective grades: {}; freshness: {}",
        book.summary.total, grades, freshness
    );
    if let Some(external_check) = &book.external_check {
        match external_check {
            ExternalCheckProjection::FreshnessOnly { .. } => {
                println!("External check claim: freshness only (not re-run)");
            }
            ExternalCheckProjection::Stale { .. } => {
                println!("External check claim: stale; claim excluded");
            }
        }
    }
    if let Some(inventory) = &book.trust_inventory {
        print!("\nTrust Inventory\n\n{}", inventory.render_summary());
    }

    let mut rejected = book.trust_gate.as_ref().is_some_and(|gate| !gate.accepted);
    if let Some(report) = &book.dual_checker_release {
        println!("{}", report.summary());
        rejected |= !report.accepted();
    }
    if let Some(gate) = &book.trust_gate {
        print!("\n{}", gate.render_summary());
    }
    if require_complete {
        if book.claims.is_empty() {
            rejected = true;
            eprintln!("No claims found; --require-complete requires at least one claim");
        }
        let incomplete_claims = book
            .claims
            .iter()
            .filter(|claim| !claim.effective_grade_complete)
            .map(|claim| claim.atom.as_str())
            .collect::<BTreeSet<_>>();
        for claim in book
            .claims
            .iter()
            .filter(|claim| !claim.effective_grade_complete)
        {
            rejected = true;
            let mut reasons = Vec::new();
            if !claim.unresolved_dependencies.is_empty() {
                reasons.push(format!(
                    "unresolved dependencies: {}",
                    claim.unresolved_dependencies.join(", ")
                ));
            }
            let incomplete_dependencies = claim
                .dependencies
                .iter()
                .filter(|dependency| incomplete_claims.contains(dependency.as_str()))
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            if !incomplete_dependencies.is_empty() {
                reasons.push(format!(
                    "incomplete dependencies: {}",
                    incomplete_dependencies.join(", ")
                ));
            }
            if reasons.is_empty() {
                reasons.push(format!(
                    "method-name resolution is not exact; resolved dependencies: {}",
                    claim.dependencies.join(", ")
                ));
            }
            eprintln!(
                "{}: dependency coverage is incomplete; {}",
                claim.atom,
                reasons.join("; ")
            );
        }
    }
    if let Some(required_grade) = require_grade {
        let required_grade = match required_grade {
            "G0" => SealGrade::G0,
            "G1" => SealGrade::G1,
            "G2" => SealGrade::G2,
            "G3" => SealGrade::G3,
            "G4" => SealGrade::G4,
            "G5" => SealGrade::G5,
            _ => unreachable!("clap restricts required grade values"),
        };
        for claim in book
            .claims
            .iter()
            .filter(|claim| claim.effective_grade < required_grade)
        {
            rejected = true;
            eprintln!(
                "{}: effective {} ({}), required {}; limiting: {}",
                claim.atom,
                grade_code(claim.effective_grade),
                claim.effective_grade.label(),
                grade_code(required_grade),
                limiting_premises_text(&claim.limiting_premises)
            );
        }
    }
    if require_discriminating {
        for claim in &book.claims {
            let Some(discrimination) = &claim.discrimination else {
                continue;
            };
            if fails_discrimination_gate(discrimination) {
                rejected = true;
                let surviving = if discrimination.surviving.is_empty() {
                    "-".to_string()
                } else {
                    discrimination.surviving.join(", ")
                };
                eprintln!(
                    "{}: controls {} (tested {}, killed {}, survived {}, unanalyzable {}); detail: {}; surviving: {}",
                    claim.atom,
                    discrimination.status,
                    discrimination.tested,
                    discrimination.killed,
                    discrimination.survived,
                    discrimination.unanalyzable,
                    discrimination.detail,
                    surviving
                );
            }
        }
    }
    if !require_evidence_acceptance.is_empty() {
        // Fail-closed promotable gate: every declared acceptance
        // descriptor must pin exactly its declared inputs with verdict
        // accepted — anything else (a mismatch, a different descriptor,
        // a non-accepted verdict, unresolved conflicts) is a rejection,
        // never a silent pass. Every declared triple gates, not just
        // the first.
        for triple in require_evidence_acceptance.chunks(3) {
            let mut gate_inputs = Vec::new();
            for (label, path, bound) in [
                (
                    "requirement list",
                    &triple[0],
                    mumei_core::verification_evidence::MAX_INPUT_BYTES as u64,
                ),
                (
                    "evidence",
                    &triple[1],
                    mumei_core::verification_evidence::MAX_INPUT_BYTES as u64,
                ),
                (
                    "acceptance",
                    &triple[2],
                    mumei_core::evidence_acceptance::MAX_ACCEPTANCE_DESCRIPTOR_BYTES as u64,
                ),
            ] {
                match super::input::read_regular(Path::new(path), bound) {
                    Ok(bytes) => gate_inputs.push(bytes),
                    Err(reason) => {
                        rejected = true;
                        eprintln!(
                            "--require-evidence-acceptance: could not read {label} '{path}': {reason}"
                        );
                    }
                }
            }
            if gate_inputs.len() == 3 {
                for failure in mumei_core::evidence_acceptance::promotable_failures(
                    &gate_inputs[0],
                    &gate_inputs[1],
                    &gate_inputs[2],
                ) {
                    rejected = true;
                    eprintln!("--require-evidence-acceptance: {failure}");
                }
            }
        }
    }
    if rejected {
        std::process::exit(super::verify::EXIT_REJECTED);
    }
}

fn grade_code(grade: SealGrade) -> &'static str {
    match grade {
        SealGrade::G0 => "G0",
        SealGrade::G1 => "G1",
        SealGrade::G2 => "G2",
        SealGrade::G3 => "G3",
        SealGrade::G4 => "G4",
        SealGrade::G5 => "G5",
    }
}
