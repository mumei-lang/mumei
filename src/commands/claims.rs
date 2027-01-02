use crate::pipeline::{read_source_file, try_load_and_prepare_with_full_options_and_persistence};
use mumei_core::claimbook::dual_checker::{self, Blocker};
use mumei_core::claimbook::external_check::{
    CurrentInputs, ExternalCheckClaim, ExternalCheckProjection,
};
use mumei_core::claimbook::trust_gate::TrustGate;
use mumei_core::claimbook::trust_inventory::TrustInventory;
use mumei_core::claimbook::{assurance_matrix, assurance_rendering};
use mumei_core::claimbook::{
    attach_controls, attach_observations, attach_transformation_cells, create_claimbook,
    fails_discrimination_gate, limiting_premises_text, refresh_upper_summary,
    render_markdown_with_matrix, SealGrade,
};
use mumei_core::native_bundle::{is_digest, sha256};
use mumei_core::parser::Item;
use mumei_core::{
    controls, evidence_consumer_trust, observe, parser, producer_signature, proof_cert,
    verification::ModuleEnv, verification_evidence,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(serde::Serialize)]
struct ClaimBookReport<'a> {
    #[serde(flatten)]
    book: &'a mumei_core::claimbook::ClaimBook,
    assurance_matrix: &'a assurance_matrix::AssuranceMatrix,
}

const MAX_IMPORTED_CERTIFICATE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TRUST_GATE_INPUT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_EXTERNAL_CHECK_CLAIM_BYTES: u64 = 64 * 1024;
const MAX_EXTERNAL_CHECK_INPUT_BYTES: u64 = 32 * 1024 * 1024;
const CLAIMBOOK_JSON: &str = "claimbook.json";
const TRUST_INVENTORY_JSON: &str = "trust-inventory.json";
const CLAIMBOOK_MARKDOWN: &str = "CLAIMBOOK.md";
const ASSURANCE_RENDERING_JSON: &str = "assurance-rendering.json";

pub(crate) struct ClaimsOptions<'a> {
    pub(crate) cert_arg: Option<&'a str>,
    pub(crate) allow_lean_verified: bool,
    pub(crate) format: &'a str,
    pub(crate) out_dir: &'a str,
    pub(crate) assurance_rendering: Option<&'a str>,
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
    pub(crate) require_evidence_consumer_trust_inputs: &'a [String],
    pub(crate) reference_time: Option<&'a str>,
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

fn read_pinned_trust_input(
    base: &Path,
    label: &str,
    input: &evidence_consumer_trust::TrustInput,
) -> Result<Vec<u8>, String> {
    let path = base.join(&input.path);
    let bytes = super::input::read_regular_no_symlinks(
        &path,
        evidence_consumer_trust::MAX_TRUST_DOCUMENT_BYTES as u64,
    )
    .map_err(|error| format!("could not read pinned input '{label}': {error}"))?;
    if !input.digest_matches(&bytes) {
        return Err(format!("digest mismatch for pinned input '{label}'"));
    }
    Ok(bytes)
}

/// Re-verify one signed single-record Evidence input against consumer-owned
/// trust anchors. This gate is independent of requirement normalization: it
/// checks the producer signature chain, revocation/freshness policy and exact
/// provenance pins, but still does not execute tools or inspect artifacts.
fn verify_consumer_trust(
    manifest_path: &str,
    evidence_bytes: &[u8],
    reference_time: (i128, i128),
) -> Result<(), String> {
    let manifest_path = Path::new(manifest_path);
    let manifest_bytes = super::input::read_regular_no_symlinks(
        manifest_path,
        evidence_consumer_trust::MAX_TRUST_DOCUMENT_BYTES as u64,
    )
    .map_err(|error| format!("could not read trust inputs manifest: {error}"))?;
    let inputs = evidence_consumer_trust::decode_inputs(&manifest_bytes)
        .map_err(|error| format!("invalid trust inputs manifest: {error}"))?;
    let base = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let policy_bytes =
        read_pinned_trust_input(base, "consumer trust policy", &inputs.consumer_trust_policy)?;
    let signature_bytes =
        read_pinned_trust_input(base, "producer signature", &inputs.producer_signature)?;
    let registry_bytes = read_pinned_trust_input(base, "key registry", &inputs.key_registry)?;
    let registry_signature_bytes =
        read_pinned_trust_input(base, "registry signature", &inputs.registry_signature)?;
    let revocation_bytes =
        read_pinned_trust_input(base, "revocation list", &inputs.revocation_list)?;
    let revocation_signature_bytes =
        read_pinned_trust_input(base, "revocation signature", &inputs.revocation_signature)?;

    let policy = evidence_consumer_trust::decode_policy(&policy_bytes)
        .map_err(|error| format!("invalid consumer trust policy: {error}"))?;
    let envelope = evidence_consumer_trust::decode_strict_json_value(&signature_bytes)
        .map_err(|error| format!("invalid producer signature input: {error}"))?;
    let registry_signature =
        evidence_consumer_trust::decode_strict_json_value(&registry_signature_bytes)
            .map_err(|error| format!("invalid registry signature input: {error}"))?;
    let revocation_signature =
        evidence_consumer_trust::decode_strict_json_value(&revocation_signature_bytes)
            .map_err(|error| format!("invalid revocation signature input: {error}"))?;
    let registry = producer_signature::parse_key_registry(&registry_bytes)
        .map_err(|_| "invalid producer key registry".to_owned())?;
    let revocation_list = producer_signature::parse_revocation_list(&revocation_bytes)
        .map_err(|_| "invalid key revocation list".to_owned())?;
    let record = verification_evidence::decode(evidence_bytes)
        .map_err(|_| "evidence is not one closed v1 record".to_owned())?;

    let evidence_fingerprint = producer_signature::subject_digest(evidence_bytes);
    let registry_digest = inputs.key_registry.sha256.as_str();
    let revocation_digest = inputs.revocation_list.sha256.as_str();
    let binding = producer_signature::verify_binding(producer_signature::SignatureBindingInput {
        envelope: &envelope,
        evidence_fingerprint: &evidence_fingerprint,
        producer_key_hex: &policy.producer_public_key,
        expected_producer_key: Some(&policy.producer_key_id),
        reference_time: Some(reference_time),
        max_age_seconds: Some(policy.max_age_seconds),
        signed_produced_at: Some(record.produced_at.as_deref()),
        key_registry: Some(&registry),
        registry_digest: Some(registry_digest),
        registry_signature: Some(&registry_signature),
        registry_key_hex: Some(&policy.registry_root_public_key),
        revocation_list: Some(&revocation_list),
        revocation_digest: Some(revocation_digest),
        revocation_signature: Some(&revocation_signature),
        revocation_key_hex: Some(&policy.revocation_root_public_key),
        min_revocation_version: Some(policy.min_revocation_list_version),
    });

    let mut failed = Vec::new();
    if !binding.envelope_match {
        failed.push("envelope_match");
    }
    if !binding.signature_valid {
        failed.push("signature_valid");
    }
    if !binding.subject_bound {
        failed.push("subject_bound");
    }
    for (name, value) in [
        ("key_pinned", binding.key_pinned),
        ("key_not_revoked", binding.key_not_revoked),
        ("key_authentic", binding.key_authentic),
        ("envelope_fresh", binding.envelope_fresh),
        ("produced_at_signed", binding.produced_at_signed),
        ("registry_authentic", binding.registry_authentic),
        (
            "revocation_list_authentic",
            binding.revocation_list_authentic,
        ),
        ("revocation_list_current", binding.revocation_list_current),
    ] {
        if value != Some(true) {
            failed.push(name);
        }
    }

    let provenance = &record.provenance;
    let required = &policy.required_provenance;
    if provenance.adapter.id != required.adapter_id
        || provenance.adapter.version != required.adapter_version
        || provenance.adapter.protocol_version != required.adapter_protocol_version
        || provenance.tool.name != required.tool_name
        || provenance.tool.version != required.tool_version
        || provenance.configuration_fingerprint != required.configuration_fingerprint
    {
        failed.push("required_provenance");
    }

    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "consumer trust verification failed: {}",
            failed.join(",")
        ))
    }
}

pub(crate) fn cmd_claims(input: &str, options: ClaimsOptions<'_>) {
    let ClaimsOptions {
        cert_arg,
        allow_lean_verified,
        format,
        out_dir,
        assurance_rendering: assurance_rendering_arg,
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
        require_evidence_consumer_trust_inputs,
        reference_time,
    } = options;
    if !require_evidence_consumer_trust_inputs.is_empty()
        && require_evidence_consumer_trust_inputs.len() * 3 != require_evidence_acceptance.len()
    {
        eprintln!(
            "❌ --require-evidence-consumer-trust-inputs must be supplied once per --require-evidence-acceptance triple"
        );
        std::process::exit(super::verify::EXIT_INPUT_ERROR);
    }
    let consumer_reference_time = if require_evidence_consumer_trust_inputs.is_empty() {
        None
    } else {
        let Some(reference_time) = reference_time else {
            eprintln!("❌ --require-evidence-consumer-trust-inputs requires --reference-time");
            std::process::exit(super::verify::EXIT_INPUT_ERROR);
        };
        let Some(parsed) = verification_evidence::rfc3339_instant(reference_time) else {
            eprintln!("❌ --reference-time must be an RFC 3339 timestamp");
            std::process::exit(super::verify::EXIT_INPUT_ERROR);
        };
        Some(parsed)
    };
    let rendering_audience = match assurance_rendering_arg {
        Some(value) => match assurance_rendering::Audience::parse(value) {
            Some(audience) => Some(audience),
            None => {
                eprintln!(
                    "❌ --assurance-rendering must be one of: machine, practitioner, adopter"
                );
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        },
        None => None,
    };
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
        (rendering_audience.is_some(), ASSURANCE_RENDERING_JSON),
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
    if rendering_audience.is_some() {
        let rendering_output = output_dir.join(ASSURANCE_RENDERING_JSON);
        for (flag, path) in [
            ("input", Some(Path::new(input))),
            ("--cert", Some(cert_path.as_path())),
            ("--observations", observations.map(Path::new)),
        ] {
            let Some(path) = path else { continue };
            if same_existing_file(path, &rendering_output) {
                eprintln!("❌ {flag} must not refer to the {ASSURANCE_RENDERING_JSON} output");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        }
        for (flag, paths) in [
            ("--require-evidence-acceptance", require_evidence_acceptance),
            (
                "--require-evidence-consumer-trust-inputs",
                require_evidence_consumer_trust_inputs,
            ),
        ] {
            if paths
                .iter()
                .any(|path| same_existing_file(Path::new(path), &rendering_output))
            {
                eprintln!("❌ {flag} must not refer to the {ASSURANCE_RENDERING_JSON} output");
                std::process::exit(super::verify::EXIT_INPUT_ERROR);
            }
        }
    }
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
    if let Some((reference, transformation_cells, _)) =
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
    let matrix = assurance_matrix::project(&book);
    if let Err(error) = fs::create_dir_all(output_dir) {
        eprintln!(
            "❌ Could not create output directory '{}': {error}",
            out_dir
        );
        std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
    }

    let mut claimbook_json_sha256: Option<String> = None;
    let mut trust_inventory_json_sha256: Option<String> = None;
    if write_json {
        let path = output_dir.join(CLAIMBOOK_JSON);
        let json = match serde_json::to_string_pretty(&ClaimBookReport {
            book: &book,
            assurance_matrix: &matrix,
        }) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("❌ Could not serialize Claim Book: {error}");
                std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
            }
        };
        claimbook_json_sha256 = Some(sha256(json.as_bytes()));
        if let Err(error) = fs::write(&path, json) {
            eprintln!("❌ Could not write '{}': {error}", path.display());
            std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
        }
        if let Some(inventory) = &book.trust_inventory {
            let path = output_dir.join(TRUST_INVENTORY_JSON);
            let json = match serde_json::to_vec_pretty(inventory) {
                Ok(json) => json,
                Err(error) => {
                    eprintln!("❌ Could not serialize Trust Inventory: {error}");
                    std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
                }
            };
            trust_inventory_json_sha256 = Some(sha256(&json));
            if let Err(error) = fs::write(&path, json) {
                eprintln!("❌ Could not write '{}': {error}", path.display());
                std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
            }
        }
    }
    if write_markdown {
        let path = output_dir.join(CLAIMBOOK_MARKDOWN);
        if let Err(error) = fs::write(&path, render_markdown_with_matrix(&book, &matrix)) {
            eprintln!("❌ Could not write '{}': {error}", path.display());
            std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
        }
    }
    if let Some(audience) = rendering_audience {
        let (matrix_artifact_path, matrix_artifact_sha256, matrix_artifact_description) =
            if let Some(digest) = claimbook_json_sha256 {
                (Some(CLAIMBOOK_JSON.to_owned()), Some(digest), None)
            } else {
                let matrix_bytes = match serde_json::to_vec(&matrix) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        eprintln!("❌ Could not serialize Assurance Matrix: {error}");
                        std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
                    }
                };
                (
                    None,
                    Some(sha256(&matrix_bytes)),
                    Some(
                        "in-memory mumei.assurance-matrix/v1 projection (claimbook.json not written under --format md)"
                            .to_owned(),
                    ),
                )
            };
        let input_sha256 = fs::read(input)
            .ok()
            .map(|bytes| sha256(&bytes))
            .unwrap_or_else(|| sha256(source.as_bytes()));
        let cert_sha256 = cert
            .as_ref()
            .and_then(|_| {
                super::input::read_regular(&cert_path, MAX_IMPORTED_CERTIFICATE_BYTES).ok()
            })
            .map(|bytes| sha256(&bytes));
        let (trust_inventory_path, trust_inventory_sha256) = match trust_inventory_json_sha256 {
            Some(digest) => (Some(TRUST_INVENTORY_JSON.to_owned()), Some(digest)),
            None => (None, None),
        };
        let verifier_policy_version = cert
            .as_ref()
            .map(|certificate| certificate.verifier_policy_version)
            .filter(|&version| version > 0);
        let ctx = assurance_rendering::RenderingContext {
            matrix_artifact_path,
            matrix_artifact_sha256,
            matrix_artifact_description,
            input_sha256: Some(input_sha256),
            certificate_path: cert.as_ref().map(|_| cert_path.display().to_string()),
            certificate_sha256: cert_sha256,
            trust_inventory_path,
            trust_inventory_sha256,
            verifier_policy_version,
            producer_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        };
        let rendering = assurance_rendering::project(&book, &matrix, audience, &ctx);
        let path = output_dir.join(ASSURANCE_RENDERING_JSON);
        let json = match serde_json::to_string_pretty(&rendering) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("❌ Could not serialize Assurance Rendering: {error}");
                std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
            }
        };
        if let Err(error) = fs::write(&path, json) {
            eprintln!("❌ Could not write '{}': {error}", path.display());
            std::process::exit(super::verify::EXIT_INTERNAL_ERROR);
        }
        println!(
            "Assurance Rendering ({}): {}",
            audience.as_str(),
            path.display()
        );
    }

    println!("Assurance Matrix rows: {}", matrix.counts());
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
        for (triple_index, triple) in require_evidence_acceptance.chunks(3).enumerate() {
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
                if let (Some(manifest), Some(reference_time)) = (
                    require_evidence_consumer_trust_inputs.get(triple_index),
                    consumer_reference_time,
                ) {
                    if let Err(failure) =
                        verify_consumer_trust(manifest, &gate_inputs[1], reference_time)
                    {
                        rejected = true;
                        eprintln!("--require-evidence-consumer-trust-inputs: {failure}");
                    }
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
