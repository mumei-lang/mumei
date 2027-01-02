use super::verify_human;
use crate::cli::Command;
use crate::feedback::*;
use crate::pipeline::*;
use mumei_core::hir::lower_atom_to_hir_with_env;
use mumei_core::parser::Item;
use mumei_core::{
    counterexample_repro::{CounterexampleRepro, ReplayModelProfile},
    cross_spec, manifest, mir, mir_analysis, parser, proof_cert, proof_graph,
    reconstruction_loss::ReconstructionLoss,
    resolver,
    structured_feedback::{
        classify_outcome, Location, OutcomeClass, OutcomeEvidence, StructuredFeedback,
    },
    verification,
};
use serde_json::json;
use std::cell::RefCell;
use std::io::Write;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::Once;

static LINKED_Z3_WARNING: Once = Once::new();

fn repro_stem(input: &Path, position: Option<usize>) -> String {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    match position {
        Some(position) => format!("{stem}.file-{position}"),
        None => stem.into_owned(),
    }
}

fn write_counterexample_repros(
    directory: &Path,
    stem: &str,
    repros: &[(CounterexampleRepro, Option<String>)],
) -> std::io::Result<()> {
    if repros.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(directory)?;
    for (index, (repro, fixture)) in repros.iter().enumerate() {
        let prefix = if repros.len() == 1 {
            stem.to_string()
        } else {
            format!("{stem}.atom-{}", index + 1)
        };
        let mut json_file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut json_file, repro).map_err(std::io::Error::other)?;
        json_file.write_all(b"\n")?;
        if let Some(fixture) = fixture {
            let mut source_file = tempfile::NamedTempFile::new_in(directory)?;
            source_file.write_all(fixture.as_bytes())?;
            source_file.persist(directory.join(format!("{prefix}.repro.mm")))?;
        }
        json_file.persist(directory.join(format!("{prefix}.repro.json")))?;
    }
    Ok(())
}

/// Process exit codes of `mumei verify` (see docs/CLI.md "Exit codes").
///
/// `1` keeps its historical meaning — the verifier *rejected* the program —
/// so callers that only distinguish `0` / `1` are unaffected. Runs that never
/// reached a verdict about the obligations use the codes above `2` (which
/// clap uses for usage errors) so a benchmark or CI harness can tell a caught
/// counterexample from a solver timeout, an unreadable input, or a crash
/// without parsing the summary text.
pub(crate) const EXIT_VERIFIED: i32 = 0;
pub(crate) const EXIT_REJECTED: i32 = 1;
/// Same code clap uses for argument errors; `--emit` / `--no-emit` take free
/// strings and are validated here, so a bad value must not look like a verdict.
pub(crate) const EXIT_USAGE_ERROR: i32 = 2;
pub(crate) const EXIT_INCONCLUSIVE: i32 = 3;
pub(crate) const EXIT_INPUT_ERROR: i32 = 4;
pub(crate) const EXIT_INTERNAL_ERROR: i32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerifyProfile {
    Strict,
    Audit,
}

impl VerifyProfile {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "strict" => Some(Self::Strict),
            "audit" => Some(Self::Audit),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Audit => "audit",
        }
    }

    fn apply(self, flags: &mut ProfileFlags) {
        flags.strict_imports = true;
        flags.strict_array_types = true;
        flags.warn_fragment = true;
        if self == Self::Audit {
            flags.warn_untyped_arrays = true;
            flags.enable_vacuity_check = true;
            flags.detect_loops = true;
        }
    }

    pub(crate) fn enabled_flags(self) -> &'static [&'static str] {
        match self {
            Self::Strict => &[
                "--strict-imports",
                "--strict-array-types",
                "--warn-fragment",
            ],
            Self::Audit => &[
                "--strict-imports",
                "--strict-array-types",
                "--warn-fragment",
                "--warn-untyped-arrays",
                "--enable-vacuity-check",
                "--detect-loops",
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProfileSource {
    Cli,
    Manifest,
}

impl ProfileSource {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Cli => "--profile",
            Self::Manifest => "mumei.toml",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ProfileFlags {
    strict_imports: bool,
    strict_array_types: bool,
    warn_fragment: bool,
    warn_untyped_arrays: bool,
    enable_vacuity_check: bool,
    detect_loops: bool,
}

pub(crate) fn resolve_verify_profile(
    cli: Option<&str>,
    manifest: Option<(&Path, &str)>,
) -> Result<Option<(VerifyProfile, ProfileSource)>, String> {
    if let Some(value) = cli {
        let profile = VerifyProfile::parse(value)
            .ok_or_else(|| format!("invalid --profile '{value}'; allowed values: strict, audit"))?;
        return Ok(Some((profile, ProfileSource::Cli)));
    }

    let Some((path, value)) = manifest else {
        return Ok(None);
    };
    let profile = VerifyProfile::parse(value).ok_or_else(|| {
        format!(
            "invalid verify profile '{value}' in {}; allowed values: strict, audit",
            path.display()
        )
    })?;
    Ok(Some((profile, ProfileSource::Manifest)))
}

/// Outcome of verifying one input, ordered by severity for directory runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum VerifyOutcome {
    /// Every obligation was discharged (or delegated to an accepted certificate).
    Verified,
    /// No counterexample, but at least one obligation ended `unknown` /
    /// timed out, so nothing can be claimed either way.
    Inconclusive,
    /// Z3 found a counterexample or a contract/type violation was reported.
    Rejected,
    /// The input could not be read, parsed, or resolved.
    InputError,
    /// The verifier itself failed: a panic, or an artifact / bridge step
    /// that could not be completed.
    InternalError,
}

impl VerifyOutcome {
    pub(crate) fn exit_code(self) -> i32 {
        match self {
            Self::Verified => EXIT_VERIFIED,
            Self::Rejected => EXIT_REJECTED,
            Self::Inconclusive => EXIT_INCONCLUSIVE,
            Self::InputError => EXIT_INPUT_ERROR,
            Self::InternalError => EXIT_INTERNAL_ERROR,
        }
    }

    pub(crate) fn is_failure(self) -> bool {
        self != Self::Verified
    }

    /// `status` value the `--json` summary payload uses for this outcome.
    pub(crate) fn json_status(self) -> &'static str {
        match self {
            Self::Verified => "passed",
            Self::Rejected => "failed",
            Self::Inconclusive => "inconclusive",
            Self::InputError => "input_error",
            Self::InternalError => "internal_error",
        }
    }

    fn feedback_class(self, feedbacks: &[StructuredFeedback]) -> OutcomeClass {
        match self {
            Self::Verified => OutcomeClass::Passed,
            Self::InputError => OutcomeClass::EncodingError,
            Self::InternalError => OutcomeClass::Unknown,
            Self::Rejected | Self::Inconclusive => summary_outcome_class(feedbacks),
        }
    }

    /// Exit code for a whole-directory run: a single input error or crash
    /// dominates, otherwise a rejection dominates an inconclusive result.
    pub(crate) fn combine(self, other: Self) -> Self {
        self.max(other)
    }

    /// `failed` counts every atom reported as failed in the summary;
    /// `solver_inconclusive` is the subset of those whose Z3 result was
    /// `unknown` / `timeout` / `resource_limit` / `spurious_candidate` rather
    /// than a confirmed counterexample.
    /// `incomplete_module_checks` covers unresolved Lean escalations and
    /// skipped cross-file session checks.
    fn from_counts(
        failed: usize,
        solver_inconclusive: usize,
        unverifiable: usize,
        incomplete_module_checks: bool,
        infra_errors: usize,
    ) -> Self {
        if infra_errors > 0 {
            Self::InternalError
        } else if failed > solver_inconclusive {
            Self::Rejected
        } else if failed > 0 || unverifiable > 0 || incomplete_module_checks {
            Self::Inconclusive
        } else {
            Self::Verified
        }
    }
}

/// An outcome decided before any atom was checked (Z3 unavailable, unreadable
/// input, cross-spec load failure). With `--json` the summary payload is still
/// written to stdout so callers always receive one JSON document whose
/// `status` / `exit_code` match the process exit code; the human-readable
/// reason has already gone to stderr and is repeated under `diagnostics`.
fn early_outcome(
    outcome: VerifyOutcome,
    message: &str,
    json_output: bool,
    quiet_output: bool,
) -> VerifyOutcome {
    if json_output {
        let diagnostic = verification::Diagnostic {
            code: outcome.json_status().to_string(),
            severity: "error".to_string(),
            atom: String::new(),
            message: message.to_string(),
            failure_type: None,
            violation_type: None,
            tags: Vec::new(),
            escalation_reason: None,
        };
        let payload = serde_json::json!({
            "status": outcome.json_status(),
            "z3_version": verification::linked_z3_version_string(),
            "verified": 0,
            "failed": 0,
            "unverifiable": 0,
            "skipped": 0,
            "skipped_clauses": 0,
            "escalation_candidates": 0,
            "infra_errors": usize::from(outcome == VerifyOutcome::InternalError),
            "exit_code": outcome.exit_code(),
            "diagnostics": [diagnostic],
            "warnings": [],
            "outcome_class": outcome.feedback_class(&[]),
            "raw_reason": message,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
    }
    if !quiet_output {
        let kind = match outcome {
            VerifyOutcome::InputError => "input_error",
            VerifyOutcome::InternalError => "internal_error",
            _ => "other",
        };
        for line in verify_human::early_outcome_lines(kind) {
            eprintln!("{line}");
        }
    }
    outcome
}

/// Z3 results that are not a verdict. A `spurious_candidate` is a model the
/// counterexample replay could not confirm against the Mumei semantics, so it
/// is no more a rejection than an `unknown` is.
pub(crate) fn is_solver_inconclusive(z3_result: &str) -> bool {
    matches!(
        z3_result,
        "unknown"
            | "timeout"
            | "resource_limit"
            | "spurious_candidate"
            | verification::COVER_SOLVER_UNKNOWN
            | verification::TEMPORAL_MERGE_BUDGET_EXCEEDED
            | verification::TEMPORAL_STATE_LIMIT_EXCEEDED
    )
}

fn find_atom_span<'a>(items: &'a [Item], name: &str) -> Option<&'a parser::Span> {
    for item in items {
        match item {
            Item::Atom(atom) if atom.name == name => return Some(&atom.span),
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    if format!("{}::{}", impl_block.struct_name, method.name) == name {
                        return Some(&method.span);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn print_clause_mode_boundaries(atom: &parser::Atom, quiet_output: bool) {
    if quiet_output {
        return;
    }
    for line in verify_human::clause_mode_boundary_lines(atom) {
        println!("{line}");
    }
}

fn count_clause_mode_overrides(items: &[Item]) -> usize {
    items
        .iter()
        .map(|item| match item {
            Item::Atom(atom) => verify_human::clause_mode_boundaries(atom).len(),
            Item::ImplBlock(impl_block) => impl_block
                .methods
                .iter()
                .map(|method| verify_human::clause_mode_boundaries(method).len())
                .sum(),
            _ => 0,
        })
        .sum()
}

fn trust_boundaries_json(items: &[Item]) -> serde_json::Value {
    #[derive(Default, serde::Serialize)]
    struct Counts {
        unverified_declared: usize,
        trusted_atoms: usize,
        clause_mode_overrides: usize,
        assumed_requires: usize,
        checked_requires: usize,
        assumed_ensures: usize,
        checked_ensures: usize,
    }

    let mut counts = Counts::default();
    let mut atoms = Vec::new();
    let mut record = |atom: &parser::Atom, struct_name: Option<&str>| {
        let clause_boundaries = verify_human::clause_mode_boundaries(atom);
        if atom.trust_level == parser::TrustLevel::Verified && clause_boundaries.is_empty() {
            return;
        }
        let trust_level = match atom.trust_level {
            parser::TrustLevel::Verified => "verified",
            parser::TrustLevel::Unverified => {
                counts.unverified_declared += 1;
                "unverified"
            }
            parser::TrustLevel::Trusted => {
                counts.trusted_atoms += 1;
                "trusted"
            }
        };
        counts.clause_mode_overrides += clause_boundaries.len();
        for boundary in &clause_boundaries {
            match (boundary.kind, boundary.mode) {
                ("requires", "assume") => counts.assumed_requires += 1,
                ("requires", "check") => counts.checked_requires += 1,
                ("ensures", "assume") => counts.assumed_ensures += 1,
                ("ensures", "check") => counts.checked_ensures += 1,
                _ => unreachable!("unknown clause-mode boundary"),
            }
        }
        let caller_trustworthy = atom.trust_level == parser::TrustLevel::Verified
            && !clause_boundaries
                .iter()
                .any(|boundary| boundary.mode == "assume");
        let name = struct_name.map_or_else(
            || atom.name.clone(),
            |name| format!("{name}::{}", atom.name),
        );
        atoms.push(json!({
            "atom": name,
            "trust_level": trust_level,
            "caller_trustworthy": caller_trustworthy,
            "clause_boundaries": clause_boundaries,
        }));
    };
    for item in items {
        match item {
            Item::Atom(atom) => record(atom, None),
            Item::ImplBlock(block) => {
                for method in &block.methods {
                    record(method, Some(&block.struct_name));
                }
            }
            _ => {}
        }
    }
    json!({
        "schema_version": "mumei.verify-trust-boundaries/v1",
        "has_boundaries": !atoms.is_empty(),
        "caller_trustworthy": counts.unverified_declared == 0
            && counts.trusted_atoms == 0
            && counts.assumed_requires == 0
            && counts.assumed_ensures == 0,
        "counts": counts,
        "atoms": atoms,
    })
}

fn find_atom_trust_level<'a>(items: &'a [Item], name: &str) -> Option<&'a parser::TrustLevel> {
    for item in items {
        match item {
            Item::Atom(atom) if atom.name == name => return Some(&atom.trust_level),
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    if format!("{}::{}", impl_block.struct_name, method.name) == name {
                        return Some(&method.trust_level);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn find_session_caller_span<'a>(
    items: &'a [Item],
    atom_name: &str,
    caller_file: &str,
) -> Option<&'a parser::Span> {
    let source_file_matches = |atom: &parser::Atom| {
        let source_file = atom
            .spec_metadata
            .get("source_file")
            .filter(|file| !file.is_empty())
            .map(String::as_str)
            .unwrap_or(atom.span.file.as_str());
        source_file == caller_file
    };
    items.iter().find_map(|item| match item {
        Item::Atom(atom) if atom.name == atom_name && source_file_matches(atom) => Some(&atom.span),
        Item::ImplBlock(impl_block) => impl_block.methods.iter().find_map(|method| {
            let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
            (qualified_name == atom_name && source_file_matches(method)).then_some(&method.span)
        }),
        _ => None,
    })
}

fn write_sarif_fallback(
    sarif: &RefCell<super::verify_sarif::SarifCollector>,
    report_dir: Option<&str>,
    outcome: VerifyOutcome,
    quiet_output: bool,
) {
    if sarif.borrow().written {
        return;
    }
    let output_dir = report_dir.map(Path::new).unwrap_or(Path::new("."));
    let path = output_dir.join("report.sarif");
    let write_result = std::fs::create_dir_all(output_dir).and_then(|()| {
        let document = sarif.borrow().document(outcome);
        serde_json::to_vec_pretty(&document)
            .map_err(std::io::Error::other)
            .and_then(|contents| std::fs::write(&path, contents))
    });
    match write_result {
        Ok(()) => {
            sarif.borrow_mut().written = true;
            if !quiet_output {
                println!("  SARIF log written to: {}", path.display());
            }
        }
        Err(error) => eprintln!("Warning: failed to write SARIF fallback: {error}"),
    }
}

fn warn_phase_artifact_write_failures() {
    if let Some((count, first)) = verification::phase_artifacts::write_failures() {
        eprintln!(
            "warning: --keep-phase-artifacts: {count} artifact write(s) failed (first: {first}); phase artifacts are incomplete"
        );
    }
}

pub(crate) fn cmd_verify_command(
    command: Command,
    runtime_capture: crate::cli::RuntimeInputCapture,
) {
    verification::query_cache::reset_stats();
    // Attach parent OTel context from TRACEPARENT/TRACESTATE env vars so that
    // all spans created within this command are children of the caller's trace.
    #[cfg(feature = "otel")]
    let _otel_parent_guard = crate::telemetry::attach_parent_context();

    let Command::Verify {
        input,
        profile,
        task_id,
        solver_timeout,
        verifier_resource_limit,
        cache_scope,
        proof_cert,
        escalate_lean,
        emit,
        no_emit,
        output,
        report_dir,
        keep_phase_artifacts,
        json,
        strict_imports,
        allow_lean_verified,
        proof_store,
        enable_execution_log: _,
        disable_execution_log,
        cross_spec_verify,
        cross_spec_files,
        enable_spurious_detection,
        disable_spurious_detection,
        property_based_test,
        warn_fragment,
        ieee754_f64,
        bitvec_i64,
        check_i64_overflow,
        warn_untyped_arrays,
        strict_array_types,
        property_based_test_count,
        property_based_test_seed,
        property_based_test_max_shrink_steps,
        harness_contract,
        intent_fidelity,
        artifact_paths,
        budget_policy_fingerprint,
        emit_contract_manifest,
        enable_vacuity_check,
        detect_loops,
        suggest_cegis,
        detect_spec_drift,
    } = command
    else {
        unreachable!("cmd_verify_command called with non-verify command");
    };
    let manifest_config = manifest::find_and_load();
    let manifest_profile = manifest_config.as_ref().and_then(|(directory, config)| {
        config
            .verify
            .profile
            .as_deref()
            .map(|profile| (directory.join("mumei.toml"), profile))
    });
    let resolved_profile = resolve_verify_profile(
        profile.as_deref(),
        manifest_profile
            .as_ref()
            .map(|(path, value)| (path.as_path(), *value)),
    );
    let resolved_profile = match resolved_profile {
        Ok(profile) => profile,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(EXIT_USAGE_ERROR);
        }
    };
    let mut profile_flags = ProfileFlags {
        strict_imports,
        strict_array_types,
        warn_fragment,
        warn_untyped_arrays,
        enable_vacuity_check,
        detect_loops,
    };
    let pre_profile_flags = profile_flags.clone();
    if let Some((profile, source)) = resolved_profile {
        profile.apply(&mut profile_flags);
        eprintln!(
            "verify profile: {} (from {})",
            profile.name(),
            source.label()
        );
    }
    let runtime_verify_capture = RuntimeVerifyCapture {
        input_capture: runtime_capture,
        pre_profile_flags,
        resolved_profile,
    };
    let strict_imports = profile_flags.strict_imports;
    let strict_array_types = profile_flags.strict_array_types;
    let warn_fragment = profile_flags.warn_fragment;
    let warn_untyped_arrays = profile_flags.warn_untyped_arrays;
    let enable_vacuity_check = profile_flags.enable_vacuity_check;
    let detect_loops = profile_flags.detect_loops;
    if !verification::solver_timeout_is_hard() {
        LINKED_Z3_WARNING.call_once(|| {
            let (major, minor, build, _) = verification::linked_z3_version();
            eprintln!(
                "⚠️  linked Z3 {major}.{minor}.{build} ignores solver interrupts: \
                 --solver-timeout is not a hard bound for spec-health checks \
                 (needs Z3 >= 4.14). See docs/SPEC_HEALTH_TIMEOUT_STUDY.md"
            );
        });
    }
    let allow_lean_verified = allow_lean_verified || escalate_lean;
    let no_emit_escalation_metrics = no_emit.iter().any(|target| target == "escalation-metrics");
    if let Some(other) = no_emit
        .iter()
        .find(|target| target.as_str() != "escalation-metrics")
    {
        eprintln!(
            "Unsupported verify --no-emit target '{}'. Supported values: escalation-metrics",
            other
        );
        std::process::exit(EXIT_USAGE_ERROR);
    }
    let emit_escalation_bundle = matches!(emit.as_deref(), Some("escalation-bundle"));
    let emit_escalation_metrics =
        matches!(emit.as_deref(), Some("escalation-metrics")) && !no_emit_escalation_metrics;
    let emit_decidable_metrics = matches!(emit.as_deref(), Some("decidable-metrics"));
    let emit_reconstruction_loss = matches!(emit.as_deref(), Some("reconstruction-loss"));
    let emit_loss_vector = matches!(emit.as_deref(), Some("loss-vector"));
    let emit_structured_feedback = matches!(emit.as_deref(), Some("structured-feedback"));
    let emit_human_review_queue = matches!(emit.as_deref(), Some("human-review-queue"));
    let emit_proof_graph = matches!(emit.as_deref(), Some("proof-graph"));
    let emit_sarif = matches!(emit.as_deref(), Some("sarif"));
    let emit_repro = matches!(emit.as_deref(), Some("repro"));
    if let Some(other) = emit.as_deref() {
        if !emit_escalation_bundle
            && !matches!(other, "escalation-metrics")
            && !emit_decidable_metrics
            && !emit_reconstruction_loss
            && !emit_loss_vector
            && !emit_structured_feedback
            && !emit_human_review_queue
            && !emit_proof_graph
            && !emit_sarif
            && !emit_repro
        {
            eprintln!(
                    "Unsupported verify --emit target '{}'. Supported values: escalation-bundle, escalation-metrics, decidable-metrics, reconstruction-loss, loss-vector, structured-feedback, human-review-queue, proof-graph, sarif, repro",
                    other
                );
            std::process::exit(EXIT_USAGE_ERROR);
        }
    }
    let harness_contract = resolve_harness_contract(harness_contract);
    let intent_fidelity = resolve_intent_fidelity(intent_fidelity);
    let artifact_paths = resolve_artifact_paths(artifact_paths);
    let budget_policy_fingerprint = resolve_budget_policy_fingerprint(budget_policy_fingerprint);
    if let Some(directory) = &keep_phase_artifacts {
        if let Err(error) = verification::phase_artifacts::enable(PathBuf::from(directory)) {
            eprintln!(
                "Failed to enable phase-artifact capture at '{}': {error}",
                directory
            );
            std::process::exit(EXIT_INTERNAL_ERROR);
        }
    }
    let sarif = emit_sarif.then(|| RefCell::new(super::verify_sarif::SarifCollector::new()));
    // The proof graph is a projection of the cross-spec analysis, so asking for
    // it implies running that analysis.
    let enable_cross_spec = cross_spec_verify || !cross_spec_files.is_empty() || emit_proof_graph;
    let enable_spurious = enable_spurious_detection || !disable_spurious_detection;

    #[cfg(feature = "otel")]
    let _verify_span = {
        let timeout_val: i64 = solver_timeout.map_or(-1, |v| v as i64);
        tracing::info_span!(
            "mumei.verify.cli",
            source_path = %input,
            cli_timeout_ms = timeout_val,
        )
        .entered()
    };

    let input_path = Path::new(&input);
    if input_path.is_dir() {
        let mut files = collect_mm_files(input_path);
        files.sort();
        if files.is_empty() {
            eprintln!("❌ No .mm files found in '{}'", input);
            if let Some(sarif) = &sarif {
                write_sarif_fallback(
                    sarif,
                    report_dir.as_deref(),
                    VerifyOutcome::InputError,
                    json,
                );
            }
            discard_stale_report(report_dir.as_deref());
            warn_phase_artifact_write_failures();
            std::process::exit(EXIT_INPUT_ERROR);
        }
        println!(
            "🗡️  Mumei verify: verifying {} file(s) in '{}'...",
            files.len(),
            input
        );
        let mut total_ok = 0usize;
        let mut total_fail = 0usize;
        let mut worst = VerifyOutcome::Verified;
        for (position, file) in files.iter().enumerate() {
            let file_str = file.to_string_lossy().to_string();
            let repro_stem =
                emit_repro.then(|| repro_stem(file, (files.len() > 1).then_some(position + 1)));
            // One graph describes the whole directory, so it is written once,
            // on the last file, with the other files supplied as cross-spec
            // inputs. Writing it per file would leave only the last file's atoms.
            let emit_proof_graph_here = emit_proof_graph && position + 1 == files.len();
            if let Some(sarif) = &sarif {
                sarif.borrow_mut().prior_outcome = worst;
            }
            let mut per_file_cross_spec_files = cross_spec_files.clone();
            if emit_proof_graph_here {
                per_file_cross_spec_files.extend(
                    files
                        .iter()
                        .filter(|other| *other != file)
                        .map(|other| other.to_string_lossy().to_string()),
                );
            }
            let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                cmd_verify(VerifyOptions {
                    input: &file_str,
                    manifest_config: manifest_config.clone(),
                    runtime_capture: runtime_verify_capture.clone(),
                    proof_store,
                    disable_execution_log,
                    task_id: task_id.as_deref(),
                    solver_timeout,
                    verifier_resource_limit,
                    cache_scope: &cache_scope,
                    generate_proof_cert: proof_cert,
                    escalate_lean,
                    emit_escalation_bundle,
                    emit_escalation_metrics,
                    emit_decidable_metrics,
                    emit_reconstruction_loss,
                    emit_loss_vector,
                    emit_structured_feedback,
                    emit_human_review_queue,
                    emit_proof_graph: emit_proof_graph_here,
                    repro_stem: repro_stem.as_deref(),
                    sarif: sarif.as_ref(),
                    write_sarif: emit_sarif && position + 1 == files.len(),
                    cert_output: output.as_deref(),
                    report_dir: report_dir.as_deref(),
                    json_output: json,
                    strict_imports,
                    allow_lean_verified,
                    enable_cross_spec_verification: enable_cross_spec,
                    cross_spec_files: &per_file_cross_spec_files,
                    enable_spurious_detection: enable_spurious,
                    property_based_test,
                    warn_fragment,
                    ieee754_f64,
                    bitvec_i64,
                    check_i64_overflow,
                    warn_untyped_arrays,
                    strict_array_types,
                    property_based_test_count,
                    property_based_test_seed,
                    property_based_test_max_shrink_steps,
                    harness_contract: harness_contract.clone(),
                    intent_fidelity: intent_fidelity.clone(),
                    artifact_paths: artifact_paths.clone(),
                    budget_policy_fingerprint: budget_policy_fingerprint.clone(),
                    emit_contract_manifest,
                    enable_vacuity_check,
                    detect_loops,
                    // Only the first file may discard report.json: a later
                    // file's early exit must not delete a report this run
                    // already produced.
                    discard_stale_report_on_early_exit: position == 0,
                    suggest_cegis,
                })
            })) {
                Ok(outcome) => outcome,
                Err(_) => {
                    eprintln!("  ❌ '{}': internal error (panic)", file_str);
                    if let Some(sarif) = &sarif {
                        sarif.borrow_mut().push_panic_notification(&file_str);
                    }
                    VerifyOutcome::InternalError
                }
            };
            worst = worst.combine(outcome);
            if let Some(sarif) = &sarif {
                sarif.borrow_mut().prior_outcome = worst;
            }
            if outcome.is_failure() {
                total_fail += 1;
            } else {
                total_ok += 1;
            }
        }
        println!(
            "\n🗡️  Directory verify summary: {} passed, {} failed",
            total_ok, total_fail
        );
        if let Some(sarif) = &sarif {
            write_sarif_fallback(sarif, report_dir.as_deref(), worst, json);
        }
        warn_phase_artifact_write_failures();
        if worst.is_failure() {
            std::process::exit(worst.exit_code());
        }
    } else {
        let repro_stem = emit_repro.then(|| repro_stem(input_path, None));
        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cmd_verify(VerifyOptions {
                input: &input,
                manifest_config: manifest_config.clone(),
                runtime_capture: runtime_verify_capture.clone(),
                proof_store,
                disable_execution_log,
                task_id: task_id.as_deref(),
                solver_timeout,
                verifier_resource_limit,
                cache_scope: &cache_scope,
                generate_proof_cert: proof_cert,
                escalate_lean,
                emit_escalation_bundle,
                emit_escalation_metrics,
                emit_decidable_metrics,
                emit_reconstruction_loss,
                emit_loss_vector,
                emit_structured_feedback,
                emit_human_review_queue,
                emit_proof_graph,
                repro_stem: repro_stem.as_deref(),
                sarif: sarif.as_ref(),
                write_sarif: emit_sarif,
                cert_output: output.as_deref(),
                report_dir: report_dir.as_deref(),
                json_output: json,
                strict_imports,
                allow_lean_verified,
                enable_cross_spec_verification: enable_cross_spec,
                cross_spec_files: &cross_spec_files,
                enable_spurious_detection: enable_spurious,
                property_based_test,
                warn_fragment,
                ieee754_f64,
                bitvec_i64,
                check_i64_overflow,
                warn_untyped_arrays,
                strict_array_types,
                property_based_test_count,
                property_based_test_seed,
                property_based_test_max_shrink_steps,
                harness_contract,
                intent_fidelity,
                artifact_paths,
                budget_policy_fingerprint,
                emit_contract_manifest,
                enable_vacuity_check,
                detect_loops,
                discard_stale_report_on_early_exit: true,
                suggest_cegis,
            })
        })) {
            Ok(outcome) => outcome,
            Err(_) => {
                eprintln!("  ❌ '{}': internal error (panic)", input);
                if let Some(sarif) = &sarif {
                    sarif.borrow_mut().push_panic_notification(&input);
                }
                VerifyOutcome::InternalError
            }
        };
        if let Some(sarif) = &sarif {
            sarif.borrow_mut().prior_outcome = outcome;
            write_sarif_fallback(sarif, report_dir.as_deref(), outcome, json);
        }
        // --detect-spec-drift: compare old cert with newly generated cert
        if let Some(ref old_cert_path) = detect_spec_drift {
            let old_cert_file = std::fs::read_to_string(old_cert_path);
            match old_cert_file {
                Ok(old_json) => {
                    let old_cert_parsed: Result<proof_cert::ProofCertificate, _> =
                        serde_json::from_str(&old_json);
                    match old_cert_parsed {
                        Ok(old_cert) => {
                            // Determine the path to the new cert
                            let new_cert_path = if let Some(ref out) = output {
                                PathBuf::from(out)
                            } else {
                                // Consistent with the LSP and escalation
                                // bundle paths: the default cert lives
                                // beside the source file, not in cwd.
                                Path::new(&input).with_extension("proof.json")
                            };
                            if let Ok(new_json) = std::fs::read_to_string(&new_cert_path) {
                                if let Ok(new_cert) =
                                    serde_json::from_str::<proof_cert::ProofCertificate>(&new_json)
                                {
                                    let drift_report =
                                        cross_spec::drift_detector::detect_spec_drift(
                                            &old_cert, &new_cert,
                                        );
                                    if drift_report.drift_detected {
                                        eprintln!("⚠️  Spec drift detected:");
                                        if !drift_report.changed_atoms.is_empty() {
                                            eprintln!(
                                                "  Changed: {:?}",
                                                drift_report.changed_atoms
                                            );
                                        }
                                        if !drift_report.new_atoms.is_empty() {
                                            eprintln!("  New: {:?}", drift_report.new_atoms);
                                        }
                                        if !drift_report.removed_atoms.is_empty() {
                                            eprintln!(
                                                "  Removed: {:?}",
                                                drift_report.removed_atoms
                                            );
                                        }
                                        let drift_json =
                                            serde_json::to_string_pretty(&drift_report)
                                                .unwrap_or_default();
                                        eprintln!("{}", drift_json);
                                    } else {
                                        eprintln!("✅ No spec drift detected.");
                                    }
                                } else {
                                    eprintln!("⚠️  --detect-spec-drift: could not parse new proof certificate at {:?}", new_cert_path);
                                }
                            } else {
                                eprintln!("⚠️  --detect-spec-drift: no new proof certificate found at {:?}. Use --proof-cert to generate one.", new_cert_path);
                            }
                        }
                        Err(e) => {
                            eprintln!(
                                "⚠️  --detect-spec-drift: failed to parse old certificate: {}",
                                e
                            );
                        }
                    }
                }
                Err(e) => {
                    eprintln!(
                        "⚠️  --detect-spec-drift: failed to read old certificate {}: {}",
                        old_cert_path, e
                    );
                }
            }
        }
        warn_phase_artifact_write_failures();
        if outcome.is_failure() {
            std::process::exit(outcome.exit_code());
        }
    }
}

#[derive(Clone)]
pub(crate) struct RuntimeVerifyCapture {
    input_capture: crate::cli::RuntimeInputCapture,
    pre_profile_flags: ProfileFlags,
    resolved_profile: Option<(VerifyProfile, ProfileSource)>,
}

pub(crate) struct VerifyOptions<'a> {
    pub(crate) input: &'a str,
    pub(crate) manifest_config: Option<(PathBuf, manifest::Manifest)>,
    pub(crate) runtime_capture: RuntimeVerifyCapture,
    pub(crate) proof_store: bool,
    pub(crate) disable_execution_log: bool,
    pub(crate) task_id: Option<&'a str>,
    pub(crate) solver_timeout: Option<u64>,
    pub(crate) verifier_resource_limit: Option<NonZeroU32>,
    pub(crate) cache_scope: &'a str,
    pub(crate) generate_proof_cert: bool,
    pub(crate) escalate_lean: bool,
    pub(crate) emit_escalation_bundle: bool,
    pub(crate) emit_escalation_metrics: bool,
    pub(crate) emit_decidable_metrics: bool,
    pub(crate) emit_reconstruction_loss: bool,
    pub(crate) emit_loss_vector: bool,
    pub(crate) emit_structured_feedback: bool,
    pub(crate) emit_human_review_queue: bool,
    pub(crate) emit_proof_graph: bool,
    pub(crate) repro_stem: Option<&'a str>,
    pub(crate) sarif: Option<&'a RefCell<super::verify_sarif::SarifCollector>>,
    pub(crate) write_sarif: bool,
    pub(crate) cert_output: Option<&'a str>,
    pub(crate) report_dir: Option<&'a str>,
    pub(crate) json_output: bool,
    pub(crate) strict_imports: bool,
    pub(crate) allow_lean_verified: bool,
    pub(crate) enable_cross_spec_verification: bool,
    pub(crate) cross_spec_files: &'a [String],
    pub(crate) enable_spurious_detection: bool,
    pub(crate) property_based_test: bool,
    pub(crate) warn_fragment: bool,
    pub(crate) ieee754_f64: bool,
    pub(crate) bitvec_i64: bool,
    pub(crate) check_i64_overflow: bool,
    pub(crate) warn_untyped_arrays: bool,
    pub(crate) strict_array_types: bool,
    pub(crate) property_based_test_count: usize,
    pub(crate) property_based_test_seed: Option<u64>,
    pub(crate) property_based_test_max_shrink_steps: usize,
    pub(crate) harness_contract: Option<String>,
    pub(crate) intent_fidelity: Option<proof_cert::IntentFidelity>,
    pub(crate) artifact_paths: Option<Vec<String>>,
    pub(crate) budget_policy_fingerprint: Option<String>,
    pub(crate) emit_contract_manifest: bool,
    pub(crate) enable_vacuity_check: bool,
    pub(crate) detect_loops: bool,
    pub(crate) discard_stale_report_on_early_exit: bool,
    suggest_cegis: bool,
}

#[derive(Clone)]
struct LaneRuntimeObservation {
    applicability_state: &'static str,
    execution_state: &'static str,
    outcome: &'static str,
    detail: &'static str,
}

impl LaneRuntimeObservation {
    fn not_evaluated() -> Self {
        Self {
            applicability_state: "not_evaluated",
            execution_state: "not_evaluated",
            outcome: "unknown",
            detail: "lane_outcome_not_evaluated",
        }
    }

    fn reused(detail: &'static str) -> Self {
        Self {
            applicability_state: "applicable",
            execution_state: "resolved",
            outcome: "reused",
            detail,
        }
    }

    fn miss(detail: &'static str) -> Self {
        Self {
            applicability_state: "applicable",
            execution_state: "resolved",
            outcome: "miss",
            detail,
        }
    }

    fn disabled(detail: &'static str) -> Self {
        Self {
            applicability_state: "not_applicable",
            execution_state: "not_applicable",
            outcome: "disabled",
            detail,
        }
    }
}

struct AtomRuntimeObservation {
    solver_timeout: Option<verification::SolverRuntimeRecord>,
    verifier_resource: Option<verification::VerifierResourceReport>,
    execution_state: &'static str,
    fresh_solver_invocation: bool,
    reuse_kind: &'static str,
    solver_detail: &'static str,
    project_cache: LaneRuntimeObservation,
    proof_store: LaneRuntimeObservation,
    query_cache: LaneRuntimeObservation,
    import_reuse: LaneRuntimeObservation,
    property_execution_state: &'static str,
}

impl AtomRuntimeObservation {
    fn new(query_cache_enabled: bool) -> Self {
        Self {
            solver_timeout: None,
            verifier_resource: None,
            execution_state: "not_evaluated",
            fresh_solver_invocation: false,
            reuse_kind: "unknown",
            solver_detail: "solver_execution_not_evaluated",
            project_cache: LaneRuntimeObservation::not_evaluated(),
            proof_store: LaneRuntimeObservation::not_evaluated(),
            query_cache: if query_cache_enabled {
                LaneRuntimeObservation::not_evaluated()
            } else {
                LaneRuntimeObservation::disabled("query_cache_disabled")
            },
            import_reuse: LaneRuntimeObservation::miss("import_reuse_not_used"),
            property_execution_state: "not_evaluated",
        }
    }
}

struct VerifyContext<'a> {
    verifier_resource_limit: Option<NonZeroU32>,
    prior_rejection_report: &'a mut Option<serde_json::Value>,
    module_env: &'a mut verification::ModuleEnv,
    verification_cache: &'a mut std::collections::HashMap<String, resolver::VerificationCacheEntry>,
    error_cover_results: &'a mut std::collections::HashMap<String, Vec<serde_json::Value>>,
    proof_store: Option<&'a resolver::ProofStore>,
    reused_atoms: &'a mut std::collections::HashSet<String>,
    verification_reuse: &'a mut std::collections::HashMap<String, proof_cert::VerificationReuse>,
    runtime_observations: &'a mut std::collections::HashMap<String, AtomRuntimeObservation>,
    verification_config: &'a verification::VerificationConfig,
    output_dir: &'a Path,
    source: &'a str,
    json_output: bool,
    quiet_output: bool,
    emit_structured_feedback: bool,
    repros: Option<&'a mut Vec<(CounterexampleRepro, Option<String>)>>,
    emit_lean_artifacts: bool,
    enable_spurious_detection: bool,
    warn_fragment: bool,
    warn_untyped_arrays: bool,
    strict_array_types: bool,
    strict_imports: bool,
    diagnostics: &'a mut Vec<verification::Diagnostic>,
    failure_diagnostics: &'a mut Vec<verification::Diagnostic>,
    loss_vectors: &'a mut Vec<serde_json::Value>,
    structured_feedbacks: &'a mut Vec<VerifyFeedback>,
    reconstruction_losses: &'a mut std::collections::HashMap<String, ReconstructionLoss>,
    inferred_invariants: &'a mut std::collections::HashMap<
        String,
        Vec<verification::invariant_inference::InferredInvariant>,
    >,
    cert_results: &'a mut std::collections::HashMap<String, (String, String)>,
    sarif: Option<&'a RefCell<super::verify_sarif::SarifCollector>>,
    verified: &'a mut usize,
    failed: &'a mut usize,
    unverifiable: &'a mut usize,
    solver_inconclusive: &'a mut usize,
    skipped: &'a mut usize,
    skipped_clause_details: &'a mut Vec<serde_json::Value>,
    escalated: &'a mut usize,
}

/// Condense a rendered verification error into a single-line diagnostic message.
fn first_error_line(error_text: &str) -> String {
    error_text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("verification failed")
        .to_string()
}

struct AssuranceRefreshInputs<'a> {
    atom_refs: &'a [&'a parser::Atom],
    module_env: &'a verification::ModuleEnv,
    verification_cache: &'a std::collections::HashMap<String, resolver::VerificationCacheEntry>,
    error_cover_results: &'a std::collections::HashMap<String, Vec<serde_json::Value>>,
    diagnostics: &'a [verification::Diagnostic],
    failure_diagnostics: &'a [verification::Diagnostic],
    vacuity_check_enabled: bool,
}

fn refresh_assurance_classification(
    cert: &mut proof_cert::ProofCertificate,
    inputs: AssuranceRefreshInputs<'_>,
) {
    let AssuranceRefreshInputs {
        atom_refs,
        module_env,
        verification_cache,
        error_cover_results,
        diagnostics,
        failure_diagnostics,
        vacuity_check_enabled,
    } = inputs;
    for atom_cert in &mut cert.atoms {
        let Some(source_atom) = atom_refs
            .iter()
            .copied()
            .find(|atom| atom.name == atom_cert.name)
        else {
            continue;
        };
        let cache_entry = verification_cache.get(&atom_cert.name);
        let empty_cover_results: &[serde_json::Value] = &[];
        let cover_results = error_cover_results
            .get(&atom_cert.name)
            .map(Vec::as_slice)
            .or_else(|| cache_entry.map(|entry| entry.cover_results.as_slice()))
            .unwrap_or(empty_cover_results);
        let failure_type = failure_diagnostics
            .iter()
            .chain(diagnostics.iter())
            .filter(|diagnostic| diagnostic.atom == atom_cert.name)
            .find_map(|diagnostic| diagnostic.failure_type.as_deref());
        let messages = failure_diagnostics
            .iter()
            .chain(diagnostics.iter())
            .filter(|diagnostic| diagnostic.atom == atom_cert.name)
            .map(|diagnostic| diagnostic.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        atom_cert.assurance_classification = Some(mumei_core::assurance::classify_atom_assurance(
            mumei_core::assurance::AssuranceSubject {
                atom: source_atom,
                module_env,
                content_hash: &atom_cert.content_hash,
                proof_hash: &atom_cert.proof_hash,
                z3_result: &atom_cert.z3_check_result,
                verification_status: &atom_cert.status,
                spec_validation: atom_cert.spec_validation_result.as_ref(),
            },
            mumei_core::assurance::AssuranceEvidence {
                cover_results,
                verification_metadata: cache_entry.and_then(|entry| entry.assurance.as_ref()),
                failure_message: (!messages.is_empty()).then_some(messages.as_str()),
                failure_type,
                vacuity_check_enabled: Some(vacuity_check_enabled),
            },
        ));
    }
}

fn failure_classification_for_diagnostic(
    report: Option<&serde_json::Value>,
    error: &verification::MumeiError,
    error_text: &str,
    is_encoding_error: bool,
) -> (Option<String>, Option<String>) {
    if is_encoding_error {
        return (Some(verification::FAILURE_ENCODING_ERROR.to_string()), None);
    }
    let failure_type = report
        .and_then(|report| report["failure_type"].as_str())
        .map(str::to_string)
        .or_else(|| infer_failure_type_from_error(error, error_text).map(str::to_string));
    let violation_type = report
        .and_then(|report| report["violation_type"].as_str())
        .map(str::to_string);
    (failure_type, violation_type)
}

fn common_failed_diagnostic_field<'a>(
    diagnostics: &'a [verification::Diagnostic],
    outcome: VerifyOutcome,
    field: impl Fn(&'a verification::Diagnostic) -> Option<&'a str>,
) -> Option<&'a str> {
    if !matches!(
        outcome,
        VerifyOutcome::Rejected | VerifyOutcome::Inconclusive
    ) {
        return None;
    }
    let mut values = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == "error")
        .filter(|diagnostic| {
            outcome != VerifyOutcome::Rejected
                || !diagnostic
                    .tags
                    .iter()
                    .any(|tag| tag.strip_prefix("z3_").is_some_and(is_solver_inconclusive))
        })
        .filter_map(field)
        .filter(|value| {
            outcome != VerifyOutcome::Inconclusive || is_inconclusive_failure_type(value)
        });
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

fn is_inconclusive_failure_type(failure_type: &str) -> bool {
    is_solver_inconclusive(failure_type)
        || matches!(
            failure_type,
            "constraint_budget_exceeded" | "unverifiable" | "unsupported_fragment"
        )
}

fn read_fresh_impl_report(
    output_dir: &Path,
    label: &str,
    started_at: std::time::SystemTime,
) -> Option<serde_json::Value> {
    let path = output_dir.join("report.json");
    let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    if modified < started_at {
        return None;
    }
    read_atom_report(output_dir, label)
}

fn read_atom_report(output_dir: &Path, label: &str) -> Option<serde_json::Value> {
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output_dir.join("report.json")).ok()?).ok()?;
    (report["atom"].as_str() == Some(label)).then_some(report)
}

fn write_cached_atom_report(
    output_dir: &Path,
    atom: &parser::Atom,
    cover_results: &[serde_json::Value],
) {
    if verification::write_body_skip_report(atom, output_dir, &[]) {
        return;
    }
    let mut structured = StructuredFeedback::verification_passed();
    structured.location = Location::from_span(&atom.span);
    let mut report = serde_json::json!({
        "status": "success",
        "atom": &atom.name,
        "z3_version": verification::linked_z3_version_string(),
        "input_a": "N/A",
        "input_b": "N/A",
        "reason": "Verified (cached, unchanged)",
        "span": {
            "file": &atom.span.file,
            "line": atom.span.line,
            "col": atom.span.col,
            "len": atom.span.len,
        },
        "structured_feedback": structured,
        "suggestion": structured.feedback_instruction,
        "diagnostics": [],
        "skipped_clauses": 0,
    });
    StructuredFeedback::attach_to_report(&mut report);
    if !cover_results.is_empty() {
        report["cover_results"] = serde_json::json!(cover_results);
    }
    let _ = std::fs::create_dir_all(output_dir);
    let _ = std::fs::write(
        output_dir.join("report.json"),
        serde_json::to_string(&report).unwrap_or_else(|_| report.to_string()),
    );
}

fn collect_unchecked_trusted_cover(atom: &parser::Atom, ctx: &mut VerifyContext<'_>) {
    if let Some(message) = verification::unchecked_trusted_cover_warning(atom) {
        ctx.diagnostics.push(verification::Diagnostic {
            code: "trusted_cover_not_checked".to_string(),
            severity: "warning".to_string(),
            atom: atom.name.clone(),
            message,
            failure_type: None,
            violation_type: None,
            tags: Vec::new(),
            escalation_reason: None,
        });
    }
}

fn verify_single_atom(atom: &parser::Atom, name: &str, ctx: &mut VerifyContext<'_>) {
    let Some(sarif) = ctx.sarif else {
        verify_single_atom_inner(atom, name, ctx);
        return;
    };
    let failure_start = ctx.failure_diagnostics.len();
    let diagnostic_start = ctx.diagnostics.len();
    let imported_contract_trusted = ctx.module_env.is_verified(name);
    verify_single_atom_inner(atom, name, ctx);
    let cert_result = ctx.cert_results.get(name);
    let report = std::fs::read_to_string(ctx.output_dir.join("report.json"))
        .ok()
        .and_then(|contents| serde_json::from_str::<serde_json::Value>(&contents).ok())
        .filter(|report| {
            report["atom"].as_str() == Some(name)
                && !(is_postcondition_refutation_report(report)
                    && cert_result.is_some_and(|(result, _)| is_solver_inconclusive(result)))
        });
    let failure_diagnostics = ctx.failure_diagnostics[failure_start..].to_vec();
    let diagnostics = ctx.diagnostics[diagnostic_start..].to_vec();
    sarif
        .borrow_mut()
        .collect_atom(super::verify_sarif::AtomFindings {
            atom,
            name,
            report: report.as_ref(),
            cert_result,
            failure_diagnostics: &failure_diagnostics,
            diagnostics: &diagnostics,
            imported_contract_trusted,
        });
}

fn verify_single_atom_inner(atom: &parser::Atom, name: &str, ctx: &mut VerifyContext<'_>) {
    // report.json describes the most recent atom only. Atoms rejected before Z3
    // runs (type/unit errors) write none, so a file left by a previous run or a
    // previous atom must not be mistaken for this atom's result.
    let report_cleared = match std::fs::remove_file(ctx.output_dir.join("report.json")) {
        Ok(()) => true,
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    };
    *ctx.prior_rejection_report = None;
    let unproven_imports = verification::unproven_import_dependencies(atom, ctx.module_env);
    ctx.runtime_observations.insert(
        name.to_string(),
        AtomRuntimeObservation::new(
            ctx.verifier_resource_limit.is_none() && verification::query_cache::enabled(),
        ),
    );
    // An atom that uses `&`/`|`/`^`/`<<`/`>>`, or opts in with
    // `semantics: bitvec;`, is verified with the `BV(64)` encoding even without
    // `--bitvec-i64`: the `Int` encoding cannot express its contract. Every
    // other atom keeps the default encoding, so existing certificates are
    // unchanged. The config flag stays the whole-run opt-in; only the cache key
    // records the effective mode.
    let atom_effective_bitvec = ctx.verification_config.bitvec_i64
        || verification::atom_requires_bitvector_semantics_in_module(atom, ctx.module_env);
    let atom_scope = verify_human::atom_scope(
        atom,
        atom_effective_bitvec,
        ctx.verification_config.ieee754_f64,
    );
    let atom_verification_config = ctx.verification_config;
    let fragment_tags = verification::detect_logic_fragment_tags(atom, ctx.module_env);
    let has_finite_field_semantics = fragment_tags.iter().any(|tag| tag == "finite_field");
    let has_fragment_warning = verification::is_outside_decidable_fragment(&fragment_tags);
    if ctx.warn_fragment {
        let _ = collect_decidable_fragment_diagnostic(atom, ctx.module_env, ctx.json_output)
            .inspect(|d| ctx.diagnostics.push(d.clone()))
            .is_some();
    }
    if let Some(diagnostic) =
        collect_recursive_contract_diagnostic(atom, ctx.module_env, ctx.json_output)
    {
        ctx.diagnostics.push(diagnostic);
    }
    if let Some(ffi_calls) =
        mumei_core::noreturn_ffi::unconditional_noreturn_ffi_call(atom, ctx.module_env)
    {
        let alternatives = ffi_calls
            .split(" or ")
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(" or ");
        let message = format!(
            "all paths to the atom's return point would have to pass a known no-return extern call ({alternatives}), so its return point is unreachable and ensures/covers are vacuous"
        );
        if !ctx.quiet_output {
            eprintln!("  ❌  '{name}': {message}");
        }
        *ctx.failed += 1;
        ctx.verification_cache.remove(name);
        if ctx.emit_structured_feedback || ctx.json_output {
            let mut feedback = StructuredFeedback::verification_failed(
                Some("unconditional_noreturn_ffi_call".to_string()),
                Location::from_span(&atom.span),
                None,
                None,
            );
            feedback.set_outcome_class(OutcomeClass::Vacuous);
            feedback.raw_reason = Some(message.clone());
            ctx.structured_feedbacks.push(feedback.into());
        }
        ctx.diagnostics.push(verification::Diagnostic {
            code: "unconditional_noreturn_ffi_call".to_string(),
            severity: "error".to_string(),
            atom: name.to_string(),
            message,
            failure_type: Some("unconditional_noreturn_ffi_call".to_string()),
            violation_type: None,
            tags: vec!["vacuous".to_string()],
            escalation_reason: None,
        });
        return;
    }
    let noreturn_ffi_names =
        mumei_core::noreturn_ffi::noreturn_ffi_in_closure(atom, ctx.module_env);
    if !noreturn_ffi_names.is_empty() {
        let message = format!(
            "known no-return extern call(s) in the atom closure: {}; extern contracts cannot express non-return",
            noreturn_ffi_names.join(", ")
        );
        if !ctx.quiet_output {
            eprintln!("  ⚠️  '{name}': {message}");
        }
        ctx.diagnostics.push(verification::Diagnostic {
            code: "noreturn_ffi_call".to_string(),
            severity: "warning".to_string(),
            atom: name.to_string(),
            message,
            failure_type: None,
            violation_type: None,
            tags: Vec::new(),
            escalation_reason: None,
        });
    }
    if (ctx.warn_untyped_arrays || ctx.strict_array_types) && !ctx.module_env.is_verified(name) {
        if let Some(diagnostic) =
            collect_untyped_array_access_diagnostic(atom, ctx.strict_array_types, ctx.json_output)
        {
            if ctx.strict_array_types {
                *ctx.failed += 1;
                ctx.verification_cache.remove(name);
                if ctx.emit_structured_feedback || ctx.json_output {
                    let mut feedback = StructuredFeedback::verification_failed(
                        None,
                        Location::from_span(&atom.span),
                        None,
                        None,
                    );
                    feedback.set_outcome_class(OutcomeClass::EncodingError);
                    feedback.raw_reason = Some(diagnostic.message.clone());
                    ctx.structured_feedbacks.push(feedback.into());
                }
                ctx.diagnostics.push(diagnostic);
                return;
            }
            ctx.diagnostics.push(diagnostic);
        }
    }
    let promote_outside_fragment = ctx.emit_lean_artifacts && has_fragment_warning;
    if has_finite_field_semantics {
        if !ctx.quiet_output {
            println!(
                "  Z3 returned unknown for atom '{}', finite-field semantics require Lean bridge.",
                name
            );
        }
        ctx.cert_results.insert(
            name.to_string(),
            ("unknown".to_string(), "unknown".to_string()),
        );
        *ctx.escalated += 1;
        if ctx.emit_structured_feedback || ctx.json_output {
            ctx.structured_feedbacks.push(VerifyFeedback::FiniteField {
                name: name.to_string(),
                location: Location::from_span(&atom.span),
            });
        }
        ctx.verification_cache.remove(name);
        return;
    }
    if unproven_imports.is_empty() && ctx.module_env.is_verified(name) {
        ctx.verification_reuse
            .insert(name.to_string(), proof_cert::VerificationReuse::Import);
        if !ctx.quiet_output {
            println!(
                "  ⚖️  '{}': skipped (imported, contract-trusted) [scope: contract boundary reused; no fresh solver evidence in this run]",
                name
            );
        }
        print_clause_mode_boundaries(atom, ctx.quiet_output);
        if ctx.emit_structured_feedback {
            ctx.structured_feedbacks
                .push(structured_feedback_for_passed_atom(atom).into());
        }
        if let Some(observation) = ctx.runtime_observations.get_mut(name) {
            observation.execution_state = "feature_not_executed";
            observation.fresh_solver_invocation = false;
            observation.reuse_kind = "import";
            observation.solver_detail = "import_reuse_no_fresh_solver";
            observation.project_cache =
                LaneRuntimeObservation::disabled("import_reuse_before_project_cache");
            observation.proof_store =
                LaneRuntimeObservation::disabled("import_reuse_before_proof_store");
            observation.import_reuse = LaneRuntimeObservation::reused("import_contract_reused");
        }
        if promote_outside_fragment {
            let (z3_result, status) = if atom.trust_level == parser::TrustLevel::Trusted {
                (
                    proof_cert::status::Z3_SKIPPED.to_string(),
                    proof_cert::status::TRUSTED.to_string(),
                )
            } else {
                (
                    proof_cert::status::Z3_SKIPPED.to_string(),
                    proof_cert::status::ESCALATION_CANDIDATE.to_string(),
                )
            };
            ctx.cert_results
                .insert(name.to_string(), (z3_result, status));
            *ctx.escalated += 1;
        }
        return;
    }

    // Proof flags that alter the verification outcome must participate in the
    // incremental-cache key, otherwise switching modes reuses a stale result.
    let mut proof_flags: Vec<&str> = Vec::new();
    if atom_verification_config.enable_vacuity_check {
        proof_flags.push("enable_vacuity_check");
    }
    if atom_verification_config.ieee754_f64 {
        proof_flags.push("ieee754_f64");
    }
    if atom_verification_config.check_i64_overflow {
        proof_flags.push("check_i64_overflow");
    }
    // The BV encoding changes the semantics of the obligation, so a proof
    // produced in Int mode must not be reused for a `--bitvec-i64` run (and
    // vice versa).
    if atom_effective_bitvec {
        proof_flags.push("bitvec_i64");
    }
    let proof_hash = resolver::compute_proof_hash_with_flags(atom, ctx.module_env, &proof_flags);

    let project_cache_entry = ctx
        .verification_cache
        .get(name)
        .filter(|entry| {
            ctx.verifier_resource_limit.is_none()
                && unproven_imports.is_empty()
                && entry.reusable_for(&proof_hash)
        })
        .cloned();
    let cached_entry = project_cache_entry.or_else(|| {
        if !unproven_imports.is_empty()
            || matches!(
                atom.trust_level,
                parser::TrustLevel::Trusted | parser::TrustLevel::Unverified
            )
            || promote_outside_fragment
        {
            return None;
        }
        let store = ctx.proof_store?;
        let z3_version = proof_cert::get_z3_version();
        let key = resolver::ProofStore::key(&proof_hash, &z3_version);
        match store.lookup(&key, &proof_hash, &z3_version) {
            resolver::StoreLookup::Hit(entry) => {
                let entry = *entry;
                ctx.verification_cache
                    .insert(name.to_string(), entry.clone());
                ctx.reused_atoms.insert(name.to_string());
                Some(entry)
            }
            resolver::StoreLookup::Invalid(reason) => {
                eprintln!("proof store entry for '{name}' ignored: {reason}");
                None
            }
            resolver::StoreLookup::Miss => None,
        }
    });
    if let Some(cached_entry) = cached_entry {
        let proof_store_hit = ctx.reused_atoms.contains(name);
        if let Some(observation) = ctx.runtime_observations.get_mut(name) {
            observation.execution_state = "feature_not_executed";
            observation.fresh_solver_invocation = false;
            observation.reuse_kind = if proof_store_hit {
                "proof_store"
            } else {
                "project_cache"
            };
            observation.solver_detail = "cache_reuse_no_fresh_solver";
            observation.project_cache = if proof_store_hit {
                LaneRuntimeObservation::miss("project_cache_lookup_miss")
            } else {
                LaneRuntimeObservation::reused("project_cache_hit")
            };
            observation.proof_store = if proof_store_hit {
                LaneRuntimeObservation::reused("proof_store_hit")
            } else if ctx.proof_store.is_some() {
                LaneRuntimeObservation::not_evaluated()
            } else {
                LaneRuntimeObservation::disabled("proof_store_disabled")
            };
        }
        if !ctx.reused_atoms.contains(name) {
            ctx.verification_reuse.insert(
                name.to_string(),
                proof_cert::VerificationReuse::ProjectCache,
            );
        }
        if !ctx.quiet_output {
            if ctx.reused_atoms.contains(name) {
                println!(
                    "  ⚖️  '{}': skipped (reused from proof store) ⏩ [scope: cached prior evidence; no fresh solver invocation]",
                    name
                );
            } else {
                println!(
                    "  ⚖️  '{}': skipped (unchanged, cached) ⏩ [scope: cached prior evidence; no fresh solver invocation]",
                    name
                );
            }
        }
        print_clause_mode_boundaries(atom, ctx.quiet_output);
        ctx.module_env.mark_verified(name);
        let (z3_result, status) = if atom.trust_level == parser::TrustLevel::Trusted {
            (
                proof_cert::status::Z3_SKIPPED.to_string(),
                proof_cert::status::TRUSTED.to_string(),
            )
        } else {
            (
                proof_cert::status::Z3_UNSAT.to_string(),
                if promote_outside_fragment {
                    proof_cert::status::ESCALATION_CANDIDATE.to_string()
                } else {
                    proof_cert::status::VERIFIED.to_string()
                },
            )
        };
        ctx.cert_results
            .insert(name.to_string(), (z3_result, status));
        if promote_outside_fragment {
            *ctx.escalated += 1;
        }
        if !cached_entry.inferred_invariants.is_empty() {
            ctx.inferred_invariants
                .insert(name.to_string(), cached_entry.inferred_invariants.clone());
            if !ctx.quiet_output {
                for item in &cached_entry.inferred_invariants {
                    println!(
                        "   💡 inferred loop invariant (line {}): {}",
                        item.line,
                        item.adopted.join(" && ")
                    );
                }
            }
        }
        verification::phase_artifacts::record_cached_atom(&atom.span.file, name);
        if ctx.emit_structured_feedback {
            ctx.structured_feedbacks
                .push(structured_feedback_for_passed_atom(atom).into());
        }
        write_cached_atom_report(ctx.output_dir, atom, &cached_entry.cover_results);
        collect_unchecked_trusted_cover(atom, ctx);
        *ctx.skipped += 1;
        return;
    }

    let deps: Vec<String> = ctx
        .module_env
        .dependency_graph
        .get(name)
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default();
    let type_deps: Vec<String> = atom
        .params
        .iter()
        .filter_map(|p| p.type_ref.as_ref().map(|tr| tr.name.clone()))
        .filter(|tn| ctx.module_env.get_type(tn).is_some())
        .collect();

    let hir_atom = lower_atom_to_hir_with_env(atom, Some(ctx.module_env));
    let mir_body = mir::lower_hir_to_mir(&hir_atom);
    match mir_body.check_analysis_budget() {
        Ok(()) => {
            let liveness = mir_analysis::compute_liveness(&mir_body);
            let mut mir_body_mut = mir_body;
            mir_analysis::insert_drops(&mut mir_body_mut, &liveness);
        }
        Err(msg) => {
            eprintln!("  ⚠️  {}", msg);
        }
    }

    if let Some(observation) = ctx.runtime_observations.get_mut(name) {
        observation.project_cache = if ctx.verifier_resource_limit.is_some() {
            LaneRuntimeObservation::disabled("verifier_resource_limit")
        } else {
            LaneRuntimeObservation::miss("project_cache_lookup_miss")
        };
        if atom.trust_level == parser::TrustLevel::Trusted {
            observation.execution_state = "not_applicable";
            observation.fresh_solver_invocation = false;
            observation.reuse_kind = "none";
            observation.solver_detail = "trusted_atom_body_unverified";
            observation.proof_store =
                LaneRuntimeObservation::disabled("trusted_atom_no_proof_store");
            observation.property_execution_state =
                if ctx.verification_config.property_based_test.is_some() {
                    "resolved"
                } else {
                    "feature_not_executed"
                };
        } else {
            observation.execution_state = "resolved";
            observation.fresh_solver_invocation = true;
            observation.reuse_kind = "none";
            observation.solver_detail = "solver_invocation_observed";
            observation.proof_store = if ctx.proof_store.is_some() {
                LaneRuntimeObservation::miss("proof_store_lookup_miss")
            } else {
                LaneRuntimeObservation::disabled("proof_store_disabled")
            };
            observation.property_execution_state =
                if ctx.verification_config.property_based_test.is_some() {
                    "resolved"
                } else {
                    "feature_not_executed"
                };
        }
    }
    let ((result, resource), captured_report) =
        verification::with_visualizer_report_capture(ctx.verifier_resource_limit.is_some(), || {
            verification::with_verifier_resource_limit(ctx.verifier_resource_limit, || {
                verification::verify_with_verification_config(
                    &hir_atom,
                    ctx.output_dir,
                    ctx.module_env,
                    atom_verification_config,
                )
            })
        });
    if let Some(observation) = ctx.runtime_observations.get_mut(name) {
        observation.verifier_resource = resource;
    }
    match result {
        Ok((inferred, cover_results, assurance_metadata)) => {
            if let Some(record) = verification::take_solver_runtime(name) {
                if let Some(observation) = ctx.runtime_observations.get_mut(name) {
                    observation.solver_timeout = Some(record);
                }
            }
            collect_unchecked_trusted_cover(atom, ctx);
            if !unproven_imports.is_empty() {
                let strict_prelude = ctx.strict_imports
                    && unproven_imports
                        .values()
                        .any(|kind| *kind == verification::UnprovenImport::Prelude);
                let dependencies = unproven_imports.into_keys().collect::<Vec<_>>().join(", ");
                let (code, severity, message) = if strict_prelude {
                    (
                        "unproven_prelude",
                        "error",
                        format!("Strict imports: unproven prelude contract(s): {dependencies}"),
                    )
                } else {
                    (
                        "unproven_import",
                        "warning",
                        format!("Unverifiable: unproven import contract(s): {dependencies}"),
                    )
                };
                if !ctx.quiet_output {
                    eprintln!("  ⚠️  '{name}': {message}");
                }
                *ctx.unverifiable += 1;
                ctx.failure_diagnostics.push(verification::Diagnostic {
                    code: code.into(),
                    severity: severity.into(),
                    atom: name.into(),
                    message,
                    failure_type: Some(code.into()),
                    violation_type: None,
                    tags: vec!["unverifiable".into()],
                    escalation_reason: None,
                });
                ctx.cert_results
                    .insert(name.into(), ("skipped".into(), "unverifiable".into()));
                ctx.verification_cache.remove(name);
                let _ = std::fs::remove_file(ctx.output_dir.join("report.json"));
                return;
            }
            if !inferred.is_empty() {
                if !ctx.quiet_output {
                    for item in &inferred {
                        println!(
                            "   💡 inferred loop invariant (line {}): {}",
                            item.line,
                            item.adopted.join(" && ")
                        );
                    }
                }
                ctx.inferred_invariants
                    .insert(name.to_string(), inferred.clone());
            }
            if !ctx.quiet_output {
                match &atom.trust_level {
                    parser::TrustLevel::Trusted => println!(
                        "  ⚖️  '{}': trusted ✅ [scope: contract trusted; body not established]",
                        name
                    ),
                    parser::TrustLevel::Unverified => {
                        let detail = if atom.requires.trim() == "true"
                            && atom.ensures.trim() == "true"
                            && atom.covers.is_empty()
                        {
                            "no nontrivial contract/body obligation checked".to_string()
                        } else {
                            format!(
                                "{atom_scope}; solver-checked evidence is not accepted as caller trust"
                            )
                        };
                        println!(
                            "  ⚖️  '{}': unverified ⚠️ [scope: declared unverified; {detail}]",
                            name
                        );
                    }
                    parser::TrustLevel::Verified if promote_outside_fragment => println!(
                        "  ⚖️  '{}': verified ✅ [scope: {atom_scope}; outside decidable fragment, Lean candidate]",
                        name
                    ),
                    parser::TrustLevel::Verified => println!(
                        "  ⚖️  '{}': verified ✅ [scope: {atom_scope}]",
                        name
                    ),
                }
            }
            print_clause_mode_boundaries(atom, ctx.quiet_output);
            ctx.module_env.mark_verified(name);
            let (z3_result, status) = if atom.trust_level == parser::TrustLevel::Trusted {
                (
                    proof_cert::status::Z3_SKIPPED.to_string(),
                    proof_cert::status::TRUSTED.to_string(),
                )
            } else {
                (
                    proof_cert::status::Z3_UNSAT.to_string(),
                    if promote_outside_fragment {
                        proof_cert::status::ESCALATION_CANDIDATE.to_string()
                    } else {
                        proof_cert::status::VERIFIED.to_string()
                    },
                )
            };
            ctx.cert_results
                .insert(name.to_string(), (z3_result, status));
            if promote_outside_fragment {
                *ctx.escalated += 1;
            }
            if ctx.emit_structured_feedback {
                ctx.structured_feedbacks
                    .push(structured_feedback_for_passed_atom(atom).into());
            }
            ctx.verification_cache.insert(
                name.to_string(),
                resolver::VerificationCacheEntry {
                    proof_hash: proof_hash.clone(),
                    z3_version: verification::linked_z3_version_string(),
                    result: "verified".to_string(),
                    dependencies: deps,
                    type_deps,
                    timestamp: format!(
                        "{}s",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs()
                    ),
                    skipped_clauses: 0,
                    inferred_invariants: inferred,
                    cover_results,
                    assurance: Some(assurance_metadata),
                },
            );
            if !matches!(
                atom.trust_level,
                parser::TrustLevel::Trusted | parser::TrustLevel::Unverified
            ) && !promote_outside_fragment
            {
                if let (Some(store), Some(entry)) =
                    (ctx.proof_store, ctx.verification_cache.get(name))
                {
                    let z3_version = proof_cert::get_z3_version();
                    if let Err(error) = store.record(name, &proof_hash, &z3_version, entry) {
                        eprintln!("proof store write for '{name}' failed: {error}");
                    }
                }
            }
            *ctx.verified += 1;
        }
        Err(e) => {
            if let Some(record) = verification::take_solver_runtime(name) {
                if let Some(observation) = ctx.runtime_observations.get_mut(name) {
                    observation.solver_timeout = Some(record);
                }
            }
            let error_text = format!("{e}");
            let is_type_error = matches!(e, verification::MumeiError::TypeError { .. });
            let is_encoding_error = e.is_encoding_error();
            let counterexample_model = counterexample_model_from_error(&e);
            let (counterexample_value, error_counterexample_provenance) =
                if let verification::MumeiError::VerificationError {
                    counterexample,
                    counterexample_provenance,
                    ..
                } = &e
                {
                    (
                        counterexample.clone(),
                        counterexample_provenance.as_deref().cloned(),
                    )
                } else {
                    (None, None)
                };
            let reconstruction_loss = reconstruction_loss_from_error(&e, &atom.ensures);
            let is_unverifiable =
                !is_encoding_error && verification::is_unverifiable_error_message(&error_text);
            let z3_result = if is_unverifiable || is_type_error || is_encoding_error {
                "skipped".to_string()
            } else {
                verification::z3_result_from_error_message(&error_text)
                    .unwrap_or("sat")
                    .to_string()
            };
            let classification = verification::classify_atom_for_lean_escalation(
                atom,
                ctx.module_env,
                &z3_result,
                if is_unverifiable {
                    "unverifiable"
                } else {
                    "failed"
                },
            );
            let escalation_reason = classification
                .escalation_reason
                .as_ref()
                .map(|reason| reason.as_str().to_string());
            let status = if is_unverifiable {
                *ctx.unverifiable += 1;
                if !ctx.quiet_output {
                    println!(
                        "  ⚖️  '{}': unverifiable ⚠️ [scope: {atom_scope}; unsupported or unavailable evidence]",
                        name
                    );
                }
                proof_cert::status::UNVERIFIABLE
            } else if ctx.emit_lean_artifacts && classification.should_escalate {
                if !ctx.quiet_output {
                    if z3_result == "unknown" {
                        println!(
                            "  Z3 returned unknown for atom '{}', escalating to Lean 4...",
                            name
                        );
                    } else {
                        println!(
                            "  [lean] '{}': marked for escalation ({})",
                            name,
                            escalation_reason.as_deref().unwrap_or("lean_escalation")
                        );
                    }
                }
                *ctx.escalated += 1;
                "escalation_candidate"
            } else {
                *ctx.failed += 1;
                if is_solver_inconclusive(&z3_result) {
                    *ctx.solver_inconclusive += 1;
                }
                "failed"
            };
            let mut counterexample_validation_status = None;
            if ctx.enable_spurious_detection && z3_result == "sat" {
                let body_stmt = parser::parse_atom_body(atom);
                let validation = verification::validate_counterexample(
                    atom,
                    &body_stmt,
                    &counterexample_model,
                    ctx.module_env,
                );
                counterexample_validation_status = Some(validation.validation_status.clone());
                emit_spurious_counterexample_diagnostic(&validation, name, ctx.json_output);
            }
            if z3_result == "sat" {
                if let Some(loss) = reconstruction_loss {
                    ctx.reconstruction_losses.insert(name.to_string(), loss);
                }
            }
            if z3_result == "sat" {
                let loss_vector = verification::build_loss_vector(
                    atom,
                    verification::FAILURE_POSTCONDITION_VIOLATED,
                    counterexample_value.as_ref(),
                    &atom.span,
                );
                if !verification::is_reconstruction_loss_empty(&loss_vector) {
                    ctx.loss_vectors.push(loss_vector);
                }
            }
            let report = if ctx.verifier_resource_limit.is_some() {
                captured_report.filter(|report| report["atom"].as_str() == Some(name))
            } else {
                report_cleared
                    .then(|| read_atom_report(ctx.output_dir, name))
                    .flatten()
            }
            .filter(|report| report_matches_error(report, &e, &z3_result));
            let (failure_type, violation_type) = if status == "failed" {
                failure_classification_for_diagnostic(
                    report.as_ref(),
                    &e,
                    &error_text,
                    is_encoding_error,
                )
            } else {
                (None, None)
            };
            let cover_unknown = z3_result == verification::COVER_SOLVER_UNKNOWN;
            let temporal_merge_skipped = z3_result == verification::TEMPORAL_MERGE_BUDGET_EXCEEDED;
            let temporal_state_limit_skipped =
                z3_result == verification::TEMPORAL_STATE_LIMIT_EXCEEDED;
            let diagnostic = verification::Diagnostic {
                code: if cover_unknown {
                    verification::COVER_SOLVER_UNKNOWN
                } else if temporal_merge_skipped {
                    verification::TEMPORAL_MERGE_BUDGET_EXCEEDED
                } else if temporal_state_limit_skipped {
                    verification::TEMPORAL_STATE_LIMIT_EXCEEDED
                } else {
                    status
                }
                .into(),
                severity: if status == "failed"
                    && !cover_unknown
                    && !temporal_merge_skipped
                    && !temporal_state_limit_skipped
                {
                    "error"
                } else {
                    "warning"
                }
                .to_string(),
                atom: name.to_string(),
                message: first_error_line(&error_text),
                failure_type,
                violation_type,
                tags: vec![status.to_string(), format!("z3_{z3_result}")],
                escalation_reason: if status == "escalation_candidate" {
                    escalation_reason
                } else {
                    None
                },
            };
            if cover_unknown || temporal_merge_skipped || temporal_state_limit_skipped {
                ctx.diagnostics.push(diagnostic);
            } else {
                ctx.failure_diagnostics.push(diagnostic);
            }
            let definite_rejection = status == "failed" && !is_solver_inconclusive(&z3_result);
            ctx.cert_results
                .insert(name.to_string(), (z3_result.clone(), status.to_string()));
            if let Some(results) = report
                .as_ref()
                .and_then(|report| report.get("cover_results"))
                .and_then(serde_json::Value::as_array)
            {
                ctx.error_cover_results
                    .insert(name.to_string(), results.clone());
            }
            let mut feedback = structured_feedback_for_error(
                report.as_ref(),
                &atom.span,
                if is_encoding_error {
                    Some(verification::FAILURE_ENCODING_ERROR)
                } else {
                    infer_failure_type_from_error(&e, &error_text)
                },
                &e,
            );
            let repair_counterexample = counterexample_value
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .or_else(|| report.as_ref()?.get("counterexample")?.as_object());
            verification::with_verifier_resource_limit(ctx.verifier_resource_limit, || {
                mumei_core::repair_candidates::search(
                    &mut feedback,
                    atom,
                    repair_counterexample,
                    ctx.module_env,
                    atom_verification_config,
                );
            });
            let mut triage_report = report.clone();
            if counterexample_value.is_some() || error_counterexample_provenance.is_some() {
                let mut synthesized = triage_report
                    .take()
                    .filter(|report| report.is_object())
                    .unwrap_or_else(|| serde_json::json!({}));
                if let Some(fields) = synthesized.as_object_mut() {
                    if let Some(counterexample) = &counterexample_value {
                        fields
                            .entry("counterexample".to_string())
                            .or_insert_with(|| counterexample.clone());
                    }
                    if let Some(provenance) = &error_counterexample_provenance {
                        fields
                            .entry("counterexample_provenance".to_string())
                            .or_insert_with(|| provenance.clone());
                    }
                    if let Some(validation_status) = &counterexample_validation_status {
                        let semantic_feedback = fields
                            .entry("semantic_feedback".to_string())
                            .or_insert_with(|| serde_json::json!({}));
                        if let Some(semantic_feedback) = semantic_feedback.as_object_mut() {
                            semantic_feedback
                                .entry("counterexample_validation_status".to_string())
                                .or_insert_with(|| validation_status.clone().into());
                        }
                    }
                }
                triage_report = Some(synthesized);
            }
            if let (Some(repros), Some(report)) =
                (ctx.repros.as_deref_mut(), triage_report.as_ref())
            {
                if let Some(repro) = CounterexampleRepro::from_refutation(
                    atom,
                    feedback.outcome_class,
                    report,
                    ReplayModelProfile {
                        bitvec_i64: atom_effective_bitvec,
                        ieee754_f64: atom_verification_config.ieee754_f64,
                    },
                ) {
                    repros.push(repro);
                }
            }
            let triage_lines = verify_human::failure_triage_lines(
                name,
                &atom_scope,
                &feedback,
                triage_report.as_ref(),
                &z3_result,
            );
            if let Some(mut report) = report {
                if !temporal_merge_skipped {
                    ctx.diagnostics.extend(
                        report["diagnostics"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|entry| entry.as_str()?.strip_prefix("warning: "))
                            .filter(|entry| {
                                entry.starts_with(verification::TEMPORAL_MERGE_BUDGET_MESSAGE)
                            })
                            .map(|message| verification::Diagnostic {
                                code: verification::TEMPORAL_MERGE_BUDGET_EXCEEDED.into(),
                                severity: "warning".into(),
                                atom: name.to_string(),
                                message: message.into(),
                                failure_type: Some("constraint_budget_exceeded".into()),
                                violation_type: None,
                                tags: Vec::new(),
                                escalation_reason: None,
                            }),
                    );
                }
                if !temporal_state_limit_skipped {
                    ctx.diagnostics.extend(
                        report["diagnostics"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|entry| entry.as_str()?.strip_prefix("warning: "))
                            .filter(|entry| {
                                entry.starts_with(verification::TEMPORAL_STATE_LIMIT_MESSAGE)
                            })
                            .map(|message| verification::Diagnostic {
                                code: verification::TEMPORAL_STATE_LIMIT_EXCEEDED.into(),
                                severity: "warning".into(),
                                atom: name.to_string(),
                                message: message.into(),
                                failure_type: Some(
                                    verification::TEMPORAL_STATE_LIMIT_EXCEEDED.into(),
                                ),
                                violation_type: None,
                                tags: Vec::new(),
                                escalation_reason: None,
                            }),
                    );
                }
                feedback.attach_outcome(&mut report);
                if report["status"] == "inconclusive" && report.get("failure_type").is_none() {
                    report["structured_feedback"] = serde_json::json!(&feedback);
                } else if let Some(envelope) = report.get_mut("structured_feedback") {
                    feedback.attach_outcome(envelope);
                    if let Some(triage) = &feedback.failure_triage {
                        envelope["failure_triage"] = serde_json::json!(triage);
                    }
                }
                let _ = std::fs::write(ctx.output_dir.join("report.json"), report.to_string());
                if let Some(details) = report["skipped_clause_details"].as_array() {
                    ctx.skipped_clause_details.extend(details.iter().cloned());
                }
                if ctx.verifier_resource_limit.is_some()
                    && definite_rejection
                    && report["status"] == "failed"
                {
                    *ctx.prior_rejection_report = Some(report);
                }
            }
            if ctx.emit_structured_feedback || ctx.json_output {
                ctx.structured_feedbacks.push(feedback.into());
            }
            if !ctx.quiet_output {
                print_clause_mode_boundaries(atom, false);
                for line in triage_lines {
                    println!("{line}");
                }
                let resolved = resolve_source_for_span(ctx.source, &atom.span);
                let e = e.with_source(&resolved, &atom.span);
                eprintln!("{:?}", miette::Report::new(e));
            }
            ctx.verification_cache.remove(name);
        }
    }
}

pub(crate) fn verify_escalation_bundle_path(input: &str, output: Option<&str>) -> PathBuf {
    if let Some(output) = output {
        PathBuf::from(output)
    } else {
        Path::new(input).with_extension("escalation-bundle.json")
    }
}

pub(crate) fn verify_human_review_queue_path(output_dir: &Path, output: Option<&str>) -> PathBuf {
    if let Some(output) = output {
        PathBuf::from(output).with_extension("human-review-queue.json")
    } else {
        output_dir.join("human_review_queue.json")
    }
}

#[derive(Debug, Default)]
struct LeanBridgeApplyStats {
    lean_verified: usize,
    newly_proven: usize,
    lean_verified_atoms: Vec<String>,
    axiom_rejected_atoms: Vec<(String, Option<Vec<String>>)>,
}

enum VerifyFeedback {
    Ready(Box<StructuredFeedback>),
    FiniteField {
        name: String,
        location: Option<Location>,
    },
}

impl From<StructuredFeedback> for VerifyFeedback {
    fn from(feedback: StructuredFeedback) -> Self {
        Self::Ready(Box::new(feedback))
    }
}

impl VerifyFeedback {
    fn finalize(self, lean_verified_atoms: &[String]) -> StructuredFeedback {
        match self {
            Self::Ready(feedback) => *feedback,
            Self::FiniteField { name, location } if lean_verified_atoms.contains(&name) => {
                StructuredFeedback {
                    location,
                    ..StructuredFeedback::verification_passed()
                }
            }
            Self::FiniteField { location, .. } => {
                let mut feedback =
                    StructuredFeedback::verification_failed(None, location, None, None);
                feedback.set_outcome_class(classify_outcome(OutcomeEvidence::UnsupportedFragment));
                feedback.raw_reason =
                    Some("Finite-field semantics require the Lean bridge.".into());
                feedback.feedback_instruction =
                    "Verify this obligation with the Lean bridge; Z3 did not prove it.".into();
                feedback
            }
        }
    }
}

fn format_count_map(map: &std::collections::BTreeMap<String, usize>) -> String {
    if map.is_empty() {
        return String::new();
    }
    map.iter()
        .map(|(key, count)| format!("{key}: {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_escalation_bundle_summary(bundle: &proof_cert::EscalationBundle) {
    println!(
        "  Lean escalation bundle summary: candidates={}, by_reason={{{}}}",
        bundle.summary.candidate_count,
        format_count_map(&bundle.summary.by_reason)
    );
    println!(
        "  Lean escalation z3_result_class: {{{}}}",
        format_count_map(&bundle.summary.by_z3_result_class)
    );
}

fn resolve_escalation_bridge(
    backend: &mumei_core::escalation::EscalationBackend,
) -> Result<(PathBuf, PathBuf), String> {
    let script_relpath: PathBuf = backend.bridge_script_relpath.split('/').collect();
    if let Ok(raw) = std::env::var(backend.discovery_env_var) {
        let configured = PathBuf::from(raw);
        let script = if configured.is_file() {
            configured.clone()
        } else {
            configured.join(&script_relpath)
        };
        if script.exists() {
            let repo_dir = script
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .unwrap_or(configured);
            return Ok((repo_dir, script));
        }
        return Err(format!(
            "{} is set but {} was not found at {}",
            backend.discovery_env_var,
            backend.bridge_script_relpath,
            script.display()
        ));
    }

    let mut candidates = Vec::new();
    if let Ok(current_dir) = std::env::current_dir() {
        if let Some(parent) = current_dir.parent() {
            candidates.push(parent.join(backend.discovery_sibling_dir));
        }
        candidates.push(current_dir.join(backend.discovery_sibling_dir));
    }
    candidates.push(PathBuf::from(
        "../".to_string() + backend.discovery_sibling_dir,
    ));
    // Sibling checkout under ~/repos (the common multi-repo layout).
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("repos").join(backend.discovery_sibling_dir));
    }

    for repo_dir in candidates {
        let script = repo_dir.join(&script_relpath);
        if script.exists() {
            return Ok((repo_dir, script));
        }
    }

    Err(format!(
        "{} {} not found. Set {} to the {} repository.",
        backend.discovery_sibling_dir,
        backend
            .bridge_script_relpath
            .rsplit('/')
            .next()
            .unwrap_or(backend.bridge_script_relpath),
        backend.discovery_env_var,
        backend.discovery_sibling_dir,
    ))
}

fn lean_escalation_temp_path(prefix: &str, extension: &str) -> PathBuf {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    std::env::temp_dir().join(format!(
        "mumei-{prefix}-{}-{timestamp}.{extension}",
        std::process::id()
    ))
}

fn apply_escalation_cert_to_proof_certificate(
    backend: &mumei_core::escalation::EscalationBackend,
    cert: &mut proof_cert::ProofCertificate,
    lean_bundle: &proof_cert::EscalationBundle,
) -> LeanBridgeApplyStats {
    let candidates: std::collections::HashMap<_, _> = lean_bundle
        .candidates
        .iter()
        .map(|candidate| (candidate.name.as_str(), candidate))
        .collect();
    let mut stats = LeanBridgeApplyStats::default();
    for atom in &mut cert.atoms {
        let Some(candidate) = candidates.get(atom.name.as_str()) else {
            continue;
        };
        let lean_metadata = candidate
            .lean_result_metadata
            .clone()
            .or_else(|| candidate.lean_metadata.clone());
        // W2 dual-write: record the same evidence under the generic
        // per-backend key so consumers can iterate escalation evidence
        // without knowing backend names. Legacy fields stay authoritative
        // for freshness gates in this step.
        if let Some(metadata) = &lean_metadata {
            if let Ok(value) = serde_json::to_value(metadata) {
                atom.escalation_evidence
                    .insert(backend.id.to_string(), value);
            }
        }
        atom.lean_metadata = lean_metadata.clone();
        atom.lean_result_metadata = lean_metadata;
        if candidate.z3_check_result == backend.verdict_marker
            && backend_candidate_metadata_is_current(backend, candidate)
        {
            match proof_cert::lean_axiom_audit(atom) {
                proof_cert::LeanAxiomAudit::Passed { .. }
                | proof_cert::LeanAxiomAudit::Unaudited => {
                    let was_already_proven =
                        atom.z3_check_result == "unsat" && atom.status == "verified";
                    atom.z3_check_result = backend.verdict_marker.to_string();
                    atom.status = "verified".to_string();
                    atom.reused_from_store = false;
                    atom.verification_reuse = None;
                    atom.acceptance_path = Some(if !atom.assumed_clauses.is_empty() {
                        proof_cert::AcceptancePath::Assumed
                    } else {
                        proof_cert::AcceptancePath::FreshLean
                    });
                    atom.translator_version = candidate.translator_version.clone();
                    atom.bridge_lemma_hash = candidate.bridge_lemma_hash.clone();
                    stats.lean_verified += 1;
                    stats.lean_verified_atoms.push(atom.name.clone());
                    if !was_already_proven {
                        stats.newly_proven += 1;
                    }
                }
                proof_cert::LeanAxiomAudit::Rejected { disallowed } => {
                    stats
                        .axiom_rejected_atoms
                        .push((atom.name.clone(), Some(disallowed)));
                }
                proof_cert::LeanAxiomAudit::Error => {
                    stats.axiom_rejected_atoms.push((atom.name.clone(), None));
                }
            }
        }
    }
    proof_cert::refresh_certificate_integrity(cert);
    stats
}

fn backend_candidate_metadata_is_current(
    backend: &mumei_core::escalation::EscalationBackend,
    candidate: &proof_cert::EscalationCandidate,
) -> bool {
    // Evidence is accepted only under the backend's current translator contract.
    if candidate.translator_version != backend.translator_version
        || candidate.bridge_lemma_hash != backend.bridge_lemma_hash
    {
        return false;
    }
    let Some(metadata) = candidate
        .lean_result_metadata
        .as_ref()
        .or(candidate.lean_metadata.as_ref())
    else {
        return false;
    };
    metadata.status == backend.verdict_marker
        && !metadata.theorem_name.is_empty()
        && metadata.translator_version == backend.translator_version
        && metadata.bridge_lemma_hash == backend.bridge_lemma_hash
}

fn run_escalation_bridge(
    backend: &mumei_core::escalation::EscalationBackend,
    bundle: &proof_cert::EscalationBundle,
    bundle_path: &Path,
    quiet_output: bool,
) -> Result<(PathBuf, proof_cert::EscalationBundle), String> {
    if bundle.summary.candidate_count == 0 {
        if !quiet_output {
            println!("  Lean escalation: no candidates; skipping mumei-lean bridge");
        }
        return Err("no Lean escalation candidates".to_string());
    }

    let (repo_dir, bridge_script) = resolve_escalation_bridge(backend)?;
    let lean_cert_path = lean_escalation_temp_path("lean-cert", "json");
    let generated_dir = lean_escalation_temp_path("lean-generated", "dir");
    let status = ProcessCommand::new(backend.interpreter)
        .arg(&bridge_script)
        .arg("--escalation-bundle")
        .arg(bundle_path)
        .arg("--lean-cert-out")
        .arg(&lean_cert_path)
        .arg("--out-dir")
        .arg(&generated_dir)
        .current_dir(&repo_dir)
        .output()
        .map_err(|err| {
            format!(
                "Failed to invoke mumei-lean bridge at {}: {}",
                bridge_script.display(),
                err
            )
        })?;

    if !quiet_output {
        let stdout = String::from_utf8_lossy(&status.stdout);
        if !stdout.trim().is_empty() {
            println!("  mumei-lean bridge stdout:\n{}", stdout.trim());
        }
        let stderr = String::from_utf8_lossy(&status.stderr);
        if !stderr.trim().is_empty() {
            eprintln!("  mumei-lean bridge stderr:\n{}", stderr.trim());
        }
    }

    if !status.status.success() {
        return Err(format!(
            "mumei-lean bridge exited with status {}",
            status.status
        ));
    }
    if !lean_cert_path.exists() {
        return Err(format!(
            "mumei-lean bridge did not write {}",
            lean_cert_path.display()
        ));
    }
    let lean_json = std::fs::read_to_string(&lean_cert_path)
        .map_err(|err| format!("Failed to read {}: {}", lean_cert_path.display(), err))?;
    let lean_bundle: proof_cert::EscalationBundle = serde_json::from_str(&lean_json)
        .map_err(|err| format!("Failed to parse {}: {}", lean_cert_path.display(), err))?;
    Ok((lean_cert_path, lean_bundle))
}

/// Stages per-atom report.json (and atom artifacts like `*_heatmap.json`) in
/// a private temp dir when no `--report-dir` was given. On drop — every
/// `cmd_verify` return path — publishes the finished reports to the original
/// output dir and removes the staging dir. Best effort throughout.
struct ReportStaging {
    staging: PathBuf,
    publish_to: PathBuf,
}

impl Drop for ReportStaging {
    fn drop(&mut self) {
        if let Ok(entries) = std::fs::read_dir(&self.staging) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                // temp_dir may live on another filesystem, so publish via a
                // copy to a dotfile in the target dir + atomic rename.
                let tmp = self
                    .publish_to
                    .join(format!(".{name}.{}.tmp", std::process::id()));
                if std::fs::copy(&path, &tmp).is_ok()
                    && std::fs::rename(&tmp, self.publish_to.join(&name)).is_ok()
                {
                    continue;
                }
                let _ = std::fs::remove_file(&tmp);
            }
        }
        // A run whose last atom wrote no report.json must not leave a stale
        // one behind (each atom removes report.json before writing its own).
        if !self.staging.join("report.json").exists() {
            let _ = std::fs::remove_file(self.publish_to.join("report.json"));
        }
        let _ = std::fs::remove_dir_all(&self.staging);
    }
}

/// An early exit verified no atom, so a report.json from an earlier run must
/// not survive as this run's result.
fn discard_stale_report(report_dir: Option<&str>) {
    let dir = report_dir.map_or(Path::new("."), Path::new);
    let _ = std::fs::remove_file(dir.join("report.json"));
}

/// Creates a fresh, process-private staging dir under temp_dir. The name is
/// unpredictable enough for collisions to be rare, but creation is still
/// exclusive (non-recursive `DirBuilder`, mode 0o700 on unix) so a pre-created
/// directory is never used — a planted report.json would be read back and
/// published as our own. Retries with a new name on AlreadyExists; returns
/// None when no private dir can be created, in which case the caller falls
/// back to writing reports directly into output_dir (pre-staging behavior).
fn create_private_staging_dir() -> Option<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    for attempt in 0..16 {
        let dir = std::env::temp_dir().join(format!(
            "mumei-verify-{}-{nanos}-{attempt}",
            std::process::id()
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Some(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

struct RuntimeBuildFacts<'a> {
    solver_timeout: Option<u64>,
    verifier_resource_limit: Option<NonZeroU32>,
    effective_timeout_ms: u64,
    cache_scope: &'a str,
    proof_store_flag: bool,
    proof_store_active: bool,
    proof_cfg: &'a manifest::ProofConfig,
    escalate_lean: bool,
    allow_lean_verified: bool,
    bitvec_i64: bool,
    ieee754_f64: bool,
    check_i64_overflow: bool,
    enable_vacuity_check: bool,
    detect_loops: bool,
    strict_imports: bool,
    property_based_test: bool,
    property_based_test_count: usize,
    property_based_test_seed: Option<u64>,
    property_based_test_max_shrink_steps: usize,
    observations: &'a std::collections::HashMap<String, AtomRuntimeObservation>,
}

fn runtime_env<'a>(capture: &'a RuntimeVerifyCapture, key: &str) -> Option<&'a str> {
    capture
        .input_capture
        .process_env
        .get(key)
        .map(String::as_str)
}

fn runtime_closed_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" => Some(true),
        "0" | "false" | "off" => Some(false),
        _ => None,
    }
}

fn runtime_orchestration_active(capture: &RuntimeVerifyCapture) -> bool {
    runtime_env(capture, "MUMEI_ORCHESTRATION_ACTIVE").and_then(runtime_closed_bool) == Some(true)
}

fn runtime_u64_value(raw: Option<&str>) -> (serde_json::Value, &'static str) {
    raw.and_then(|value| value.parse::<u64>().ok())
        .map_or_else(mumei_core::runtime_config::tagged_absent, |value| {
            if value == 0 {
                mumei_core::runtime_config::tagged_absent()
            } else {
                mumei_core::runtime_config::tagged_integer(value)
            }
        })
        .pipe(|value| {
            if value.get("kind").and_then(serde_json::Value::as_str) == Some("absent") {
                (value, "unknown")
            } else {
                (value, "resolved")
            }
        })
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl<T> Pipe for T {}

#[allow(clippy::too_many_arguments)]
fn runtime_surface_input(
    canonical_id: &str,
    surface_kind: &str,
    spelling: &str,
    value: serde_json::Value,
    provenance_kind: &str,
    capture_point: &str,
    resolution_state: &str,
    applicability_state: &str,
    source_detail: &str,
) -> serde_json::Value {
    json!({
        "canonical_id": canonical_id,
        "surface_kind": surface_kind,
        "spelling": spelling,
        "value": value,
        "provenance_kind": provenance_kind,
        "capture_point": capture_point,
        "resolution_state": resolution_state,
        "applicability_state": applicability_state,
        "secret_value_policy": "not_sensitive",
        "source_detail": source_detail,
    })
}

fn runtime_cli_provenance(
    capture: &RuntimeVerifyCapture,
    key: &str,
) -> (&'static str, &'static str) {
    match capture
        .input_capture
        .verify_value_sources
        .get(key)
        .map(String::as_str)
    {
        Some("command_line") => ("explicit_cli", "resolved"),
        Some("default_value") => ("default", "defaulted"),
        _ => ("unknown", "unknown"),
    }
}

fn runtime_cli_bool_input(
    capture: &RuntimeVerifyCapture,
    key: &str,
    canonical_id: &str,
    spelling: &str,
    explicit_or_default_value: bool,
) -> serde_json::Value {
    let (provenance, mut resolution) = runtime_cli_provenance(capture, key);
    if capture
        .input_capture
        .verify_value_sources
        .get(key)
        .map(String::as_str)
        == Some("command_line")
    {
        resolution = "resolved";
    }
    runtime_surface_input(
        canonical_id,
        "cli_option",
        spelling,
        mumei_core::runtime_config::tagged_bool(explicit_or_default_value),
        provenance,
        "argv_pre_profile",
        resolution,
        "applicable",
        "clap_value_source",
    )
}

fn raw_manifest_value(
    manifest_config: &Option<(PathBuf, manifest::Manifest)>,
    section: &str,
    key: &str,
) -> Option<toml::Value> {
    let (directory, _) = manifest_config.as_ref()?;
    let text = std::fs::read_to_string(directory.join("mumei.toml")).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    value.get(section)?.get(key).cloned()
}

fn runtime_manifest_input(
    manifest_config: &Option<(PathBuf, manifest::Manifest)>,
    section: &str,
    key: &str,
    canonical_id: &str,
    spelling: &str,
) -> serde_json::Value {
    let raw = raw_manifest_value(manifest_config, section, key);
    let (value, resolution) = match &raw {
        Some(toml::Value::Boolean(value)) => {
            (mumei_core::runtime_config::tagged_bool(*value), "resolved")
        }
        Some(toml::Value::Integer(value)) if *value >= 0 => (
            mumei_core::runtime_config::tagged_integer(*value as u64),
            "resolved",
        ),
        Some(toml::Value::String(value)) => {
            (mumei_core::runtime_config::tagged_string(value), "resolved")
        }
        Some(_) => (mumei_core::runtime_config::tagged_absent(), "unknown"),
        None => (mumei_core::runtime_config::tagged_absent(), "absent"),
    };
    runtime_surface_input(
        canonical_id,
        "config_key",
        spelling,
        value,
        if raw.is_some() {
            "config_file"
        } else {
            "default"
        },
        "manifest_parse",
        resolution,
        "applicable",
        "raw_manifest_key_presence",
    )
}

fn runtime_env_input(
    _capture: &RuntimeVerifyCapture,
    key: &str,
    value: serde_json::Value,
    provenance_kind: &str,
    resolution_state: &str,
    applicability_state: &str,
    source_detail: &str,
) -> serde_json::Value {
    runtime_surface_input(
        &format!("mumei.env.{key}"),
        "environment_variable",
        key,
        value,
        provenance_kind,
        "process_start",
        resolution_state,
        applicability_state,
        source_detail,
    )
}

#[allow(clippy::too_many_arguments)]
fn runtime_effective_setting(
    facet_id: &str,
    value: serde_json::Value,
    input_refs: &[&str],
    resolution_state: &str,
    provenance_kind: &str,
    applicability_state: &str,
    execution_state: &str,
    detail: &str,
) -> serde_json::Value {
    json!({
        "facet_id": facet_id,
        "value": value,
        "input_refs": input_refs,
        "resolution_state": resolution_state,
        "provenance_kind": provenance_kind,
        "applicability_state": applicability_state,
        "execution_state": execution_state,
        "detail": detail,
    })
}

fn runtime_lane_json(lane: &LaneRuntimeObservation) -> serde_json::Value {
    json!({
        "applicability_state": lane.applicability_state,
        "execution_state": lane.execution_state,
        "outcome": lane.outcome,
        "detail": lane.detail,
    })
}

fn runtime_atom_semantic_dimension(
    facet_id: &str,
    value: &str,
    input_refs: &[&str],
    provenance_kind: &str,
    crosscheck: &str,
) -> serde_json::Value {
    json!({
        "facet_id": facet_id,
        "value": mumei_core::runtime_config::tagged_string(value),
        "input_refs": input_refs,
        "resolution_state": "resolved",
        "provenance_kind": provenance_kind,
        "crosscheck": crosscheck,
    })
}

fn build_runtime_effective_configuration(
    cert: &proof_cert::ProofCertificate,
    capture: &RuntimeVerifyCapture,
    manifest_config: &Option<(PathBuf, manifest::Manifest)>,
    facts: RuntimeBuildFacts<'_>,
) -> serde_json::Value {
    use mumei_core::runtime_config as rc;
    let orchestration_active = runtime_orchestration_active(capture);
    let bounded_verification = facts.verifier_resource_limit.is_some();
    let query_cache_active = !bounded_verification && verification::query_cache::enabled();
    let mut surface_inputs = Vec::new();

    let (mut cli_timeout_provenance, cli_timeout_resolution) =
        runtime_cli_provenance(capture, "solver_timeout");
    let (cli_timeout_value, cli_timeout_resolution) = match facts.solver_timeout {
        Some(value) => (rc::tagged_integer(value), "resolved"),
        None if cli_timeout_resolution == "defaulted" => (rc::tagged_absent(), "absent"),
        None => {
            cli_timeout_provenance = "default";
            (rc::tagged_absent(), "absent")
        }
    };
    surface_inputs.push(runtime_surface_input(
        "mumei.cli.verify.solver_timeout",
        "cli_option",
        "--solver-timeout",
        cli_timeout_value,
        cli_timeout_provenance,
        "argv_pre_profile",
        cli_timeout_resolution,
        "applicable",
        "clap_value_source",
    ));
    if let Some(limit) = facts.verifier_resource_limit {
        let (provenance, resolution) = runtime_cli_provenance(capture, "verifier_resource_limit");
        surface_inputs.push(runtime_surface_input(
            "mumei.cli.verify.verifier_resource_limit",
            "cli_option",
            "--verifier-resource-limit",
            rc::tagged_integer(u64::from(limit.get())),
            provenance,
            "argv_pre_profile",
            resolution,
            "applicable",
            "clap_value_source",
        ));
    }
    surface_inputs.push(runtime_manifest_input(
        manifest_config,
        "proof",
        "timeout_ms",
        "mumei.config.proof.timeout_ms",
        "proof.timeout_ms",
    ));
    surface_inputs.push(runtime_manifest_input(
        manifest_config,
        "proof",
        "cache",
        "mumei.config.proof.cache",
        "proof.cache",
    ));
    surface_inputs.push(runtime_manifest_input(
        manifest_config,
        "proof",
        "store",
        "mumei.config.proof.store",
        "proof.store",
    ));
    surface_inputs.push(runtime_manifest_input(
        manifest_config,
        "verify",
        "profile",
        "mumei.config.verify.profile",
        "verify.profile",
    ));

    let verification_timeout_raw = runtime_env(capture, "MUMEI_VERIFICATION_TIMEOUT_MS");
    let orchestration_solver_raw = runtime_env(capture, "MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS");
    let (verification_timeout_value, mut verification_timeout_resolution) =
        runtime_u64_value(verification_timeout_raw);
    if verification_timeout_raw.is_none() {
        verification_timeout_resolution = "absent";
    }
    let orchestration_timeout_matches = orchestration_solver_raw
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|value| {
            Some(value.to_string()) == verification_timeout_raw.map(str::to_string)
        });
    let verification_timeout_provenance = if verification_timeout_raw.is_none() {
        "default"
    } else if orchestration_active && orchestration_timeout_matches {
        "integration_injection"
    } else {
        "environment"
    };
    surface_inputs.push(runtime_env_input(
        capture,
        "MUMEI_VERIFICATION_TIMEOUT_MS",
        verification_timeout_value,
        verification_timeout_provenance,
        verification_timeout_resolution,
        "applicable",
        "process_start_whitelist",
    ));
    surface_inputs.push(runtime_surface_input(
        "mumei.env.MUMEI_VERIFICATION_TIMEOUT_MS",
        "environment_variable",
        "MUMEI_VERIFICATION_TIMEOUT_MS",
        rc::tagged_integer(facts.effective_timeout_ms),
        "internal_propagation",
        "pre_internal_propagation",
        "resolved",
        "applicable",
        "verify_set_var_propagation",
    ));

    let query_cache_raw = runtime_env(capture, "MUMEI_QUERY_CACHE");
    let query_cache_value = query_cache_raw
        .and_then(runtime_closed_bool)
        .map_or_else(rc::tagged_absent, rc::tagged_bool);
    surface_inputs.push(runtime_env_input(
        capture,
        "MUMEI_QUERY_CACHE",
        query_cache_value,
        if query_cache_raw.is_some() {
            "environment"
        } else {
            "default"
        },
        if query_cache_raw.is_some() {
            "resolved"
        } else {
            "absent"
        },
        "applicable",
        "process_start_whitelist",
    ));

    let vacuity_env_raw = runtime_env(capture, "MUMEI_ENABLE_VACUITY_CHECK");
    let vacuity_env_value = vacuity_env_raw
        .and_then(runtime_closed_bool)
        .map_or_else(rc::tagged_absent, rc::tagged_bool);
    surface_inputs.push(runtime_env_input(
        capture,
        "MUMEI_ENABLE_VACUITY_CHECK",
        vacuity_env_value,
        if vacuity_env_raw.is_some() {
            "environment"
        } else {
            "default"
        },
        if vacuity_env_raw.is_some() {
            "resolved"
        } else {
            "absent"
        },
        "not_applicable",
        "verify_lane_non_applicable",
    ));

    let worker_stack_raw = runtime_env(capture, "MUMEI_WORKER_STACK_SIZE");
    let (worker_stack_value, mut worker_stack_resolution) = runtime_u64_value(worker_stack_raw);
    if worker_stack_raw.is_none() {
        worker_stack_resolution = "absent";
    }
    surface_inputs.push(runtime_env_input(
        capture,
        "MUMEI_WORKER_STACK_SIZE",
        worker_stack_value,
        if worker_stack_raw.is_some() {
            "environment"
        } else {
            "default"
        },
        worker_stack_resolution,
        "applicable",
        "process_start_whitelist",
    ));

    for key in [
        "MUMEI_ORCHESTRATION_ACTIVE",
        "MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS",
        "MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS",
        "MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB",
        "MUMEI_ORCHESTRATION_CACHE_POLICY",
        "MUMEI_ORCHESTRATION_TASK_ID_SOURCE",
    ] {
        let raw = runtime_env(capture, key);
        let (value, resolution) = match key {
            "MUMEI_ORCHESTRATION_ACTIVE" => raw
                .and_then(runtime_closed_bool)
                .map_or((rc::tagged_absent(), "unknown"), |value| {
                    (rc::tagged_bool(value), "resolved")
                }),
            "MUMEI_ORCHESTRATION_CACHE_POLICY" => raw
                .and_then(|value| match value {
                    "disabled" | "miss" => Some(value),
                    _ => None,
                })
                .map_or((rc::tagged_absent(), "unknown"), |value| {
                    (rc::tagged_string(value), "resolved")
                }),
            "MUMEI_ORCHESTRATION_TASK_ID_SOURCE" => raw
                .and_then(|value| match value {
                    "caller_supplied" | "generated" => Some(value),
                    _ => None,
                })
                .map_or((rc::tagged_absent(), "unknown"), |value| {
                    (rc::tagged_string(value), "resolved")
                }),
            _ => runtime_u64_value(raw),
        };
        let resolution = if raw.is_none() { "absent" } else { resolution };
        surface_inputs.push(runtime_env_input(
            capture,
            key,
            value,
            if raw.is_some() && orchestration_active {
                "integration_injection"
            } else if raw.is_some() {
                "environment"
            } else {
                "default"
            },
            resolution,
            "applicable",
            "explicit_orchestration_handoff",
        ));
    }

    if orchestration_active {
        let (solver_timeout_value, _) = runtime_u64_value(orchestration_solver_raw);
        surface_inputs.push(runtime_surface_input(
            "mumei.mcp.verify_with_orchestration.timeout_ms",
            "mcp_parameter",
            "timeout_ms",
            solver_timeout_value,
            "integration_injection",
            "mcp_tool_input",
            "resolved",
            "applicable",
            "explicit_orchestration_handoff",
        ));
        let cache_policy = runtime_env(capture, "MUMEI_ORCHESTRATION_CACHE_POLICY");
        let cache_value = match cache_policy {
            Some("disabled") => rc::tagged_bool(false),
            Some("miss") => rc::tagged_bool(true),
            _ => rc::tagged_absent(),
        };
        surface_inputs.push(runtime_surface_input(
            "mumei.mcp.verify_with_orchestration.enable_cache",
            "mcp_parameter",
            "enable_cache",
            cache_value,
            "integration_injection",
            "mcp_tool_input",
            if matches!(cache_policy, Some("disabled" | "miss")) {
                "resolved"
            } else {
                "unknown"
            },
            "applicable",
            "explicit_orchestration_handoff",
        ));
        let task_source = runtime_env(capture, "MUMEI_ORCHESTRATION_TASK_ID_SOURCE");
        let task_value = match task_source {
            Some("caller_supplied") => rc::tagged_string("caller_supplied"),
            Some("generated") | None => rc::tagged_string("generated"),
            Some(_) => rc::tagged_absent(),
        };
        surface_inputs.push(runtime_surface_input(
            "mumei.mcp.verify_with_orchestration.task_id",
            "mcp_parameter",
            "task_id",
            task_value,
            "integration_injection",
            "mcp_tool_input",
            if matches!(task_source, Some("caller_supplied" | "generated") | None) {
                "resolved"
            } else {
                "unknown"
            },
            "applicable",
            "closed_task_identity_provenance",
        ));
    }

    let (cache_scope_provenance, cache_scope_resolution) =
        runtime_cli_provenance(capture, "cache_scope");
    surface_inputs.push(runtime_surface_input(
        "mumei.cli.verify.cache_scope",
        "cli_option",
        "--cache-scope",
        rc::tagged_string(facts.cache_scope),
        cache_scope_provenance,
        "argv_pre_profile",
        cache_scope_resolution,
        "applicable",
        "clap_value_source",
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "proof_store",
        "mumei.cli.verify.proof_store",
        "--proof-store",
        facts.proof_store_flag,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "escalate_lean",
        "mumei.cli.verify.escalate_lean",
        "--escalate-lean",
        facts.escalate_lean,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "allow_lean_verified",
        "mumei.cli.verify.allow_lean_verified",
        "--allow-lean-verified",
        capture
            .input_capture
            .verify_value_sources
            .get("allow_lean_verified")
            .map(String::as_str)
            == Some("command_line"),
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "bitvec_i64",
        "mumei.cli.verify.bitvec_i64",
        "--bitvec-i64",
        facts.bitvec_i64,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "ieee754_f64",
        "mumei.cli.verify.ieee754_f64",
        "--ieee754-f64",
        facts.ieee754_f64,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "check_i64_overflow",
        "mumei.cli.verify.check_i64_overflow",
        "--check-i64-overflow",
        facts.check_i64_overflow,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "enable_vacuity_check",
        "mumei.cli.verify.enable_vacuity_check",
        "--enable-vacuity-check",
        capture.pre_profile_flags.enable_vacuity_check,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "detect_loops",
        "mumei.cli.verify.detect_loops",
        "--detect-loops",
        capture.pre_profile_flags.detect_loops,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "strict_imports",
        "mumei.cli.verify.strict_imports",
        "--strict-imports",
        capture.pre_profile_flags.strict_imports,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "strict_array_types",
        "mumei.cli.verify.strict_array_types",
        "--strict-array-types",
        capture.pre_profile_flags.strict_array_types,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "warn_fragment",
        "mumei.cli.verify.warn_fragment",
        "--warn-fragment",
        capture.pre_profile_flags.warn_fragment,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "warn_untyped_arrays",
        "mumei.cli.verify.warn_untyped_arrays",
        "--warn-untyped-arrays",
        capture.pre_profile_flags.warn_untyped_arrays,
    ));
    surface_inputs.push(runtime_cli_bool_input(
        capture,
        "property_based_test",
        "mumei.cli.verify.property_based_test",
        "--property-based-test",
        facts.property_based_test,
    ));

    for (key, canonical, spelling, value) in [
        (
            "property_based_test_count",
            "mumei.cli.verify.property_based_test_count",
            "--property-based-test-count",
            rc::tagged_integer(facts.property_based_test_count as u64),
        ),
        (
            "property_based_test_max_shrink_steps",
            "mumei.cli.verify.property_based_test_max_shrink_steps",
            "--property-based-test-max-shrink-steps",
            rc::tagged_integer(facts.property_based_test_max_shrink_steps as u64),
        ),
    ] {
        let (provenance, resolution) = runtime_cli_provenance(capture, key);
        surface_inputs.push(runtime_surface_input(
            canonical,
            "cli_option",
            spelling,
            value,
            provenance,
            "argv_pre_profile",
            resolution,
            "applicable",
            "clap_value_source",
        ));
    }
    let (seed_provenance, _) = runtime_cli_provenance(capture, "property_based_test_seed");
    surface_inputs.push(runtime_surface_input(
        "mumei.cli.verify.property_based_test_seed",
        "cli_option",
        "--property-based-test-seed",
        facts
            .property_based_test_seed
            .map_or_else(rc::tagged_absent, rc::tagged_integer),
        seed_provenance,
        "argv_pre_profile",
        if facts.property_based_test_seed.is_some() {
            "resolved"
        } else {
            "absent"
        },
        "applicable",
        "clap_value_source",
    ));
    let (profile_provenance, _) = runtime_cli_provenance(capture, "profile");
    let cli_profile_present = capture
        .resolved_profile
        .is_some_and(|(_, source)| source == ProfileSource::Cli);
    surface_inputs.push(runtime_surface_input(
        "mumei.cli.verify.profile",
        "cli_option",
        "--profile",
        capture
            .resolved_profile
            .and_then(|(profile, source)| {
                (source == ProfileSource::Cli).then(|| rc::tagged_string(profile.name()))
            })
            .unwrap_or_else(rc::tagged_absent),
        if cli_profile_present {
            profile_provenance
        } else {
            "default"
        },
        "argv_pre_profile",
        if cli_profile_present {
            "resolved"
        } else {
            "absent"
        },
        "applicable",
        "clap_value_source",
    ));

    let timeout_provenance = if facts.solver_timeout.is_some() {
        "explicit_cli"
    } else if orchestration_active
        && runtime_env(capture, "MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS")
            .and_then(|value| value.parse::<u64>().ok())
            == Some(facts.effective_timeout_ms)
    {
        "integration_injection"
    } else if raw_manifest_value(manifest_config, "proof", "timeout_ms").is_some() {
        "config_file"
    } else {
        "default"
    };
    let timeout_resolution = if timeout_provenance == "default" {
        "defaulted"
    } else {
        "resolved"
    };
    let mut effective_settings = vec![
        runtime_effective_setting(
            "solver_resource.timeout",
            rc::tagged_integer(facts.effective_timeout_ms),
            &[
                "mumei.cli.verify.solver_timeout",
                "mumei.config.proof.timeout_ms",
                "mumei.env.MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS",
                "mumei.env.MUMEI_VERIFICATION_TIMEOUT_MS",
            ],
            timeout_resolution,
            timeout_provenance,
            "applicable",
            "resolved",
            "solver_base_timeout_ms",
        ),
        runtime_effective_setting(
            "cache_reuse.proof_cache",
            rc::tagged_bool(facts.proof_cfg.cache),
            &["mumei.config.proof.cache"],
            if raw_manifest_value(manifest_config, "proof", "cache").is_some() {
                "resolved"
            } else {
                "defaulted"
            },
            if raw_manifest_value(manifest_config, "proof", "cache").is_some() {
                "config_file"
            } else {
                "default"
            },
            "not_applicable",
            "not_applicable",
            "verify_lane_does_not_consult_proof_cache_key",
        ),
        runtime_effective_setting(
            "cache_reuse.verification_cache_scope",
            rc::tagged_string(facts.cache_scope),
            &["mumei.cli.verify.cache_scope"],
            cache_scope_resolution,
            cache_scope_provenance,
            "applicable",
            if bounded_verification {
                "feature_not_executed"
            } else {
                "resolved"
            },
            if bounded_verification {
                "verifier_resource_limit"
            } else {
                "project_cache_scope_selection"
            },
        ),
        runtime_effective_setting(
            "cache_reuse.proof_store",
            rc::tagged_bool(facts.proof_store_active),
            &["mumei.cli.verify.proof_store", "mumei.config.proof.store"],
            if facts.proof_store_flag || facts.proof_cfg.store {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.proof_store_flag {
                "explicit_cli"
            } else if facts.proof_cfg.store {
                "config_file"
            } else {
                "default"
            },
            "applicable",
            if facts.proof_store_active {
                "resolved"
            } else {
                "feature_not_executed"
            },
            "proof_store_lane_enablement",
        ),
        runtime_effective_setting(
            "cache_reuse.query_cache",
            rc::tagged_bool(query_cache_active),
            &["mumei.env.MUMEI_QUERY_CACHE"],
            if runtime_env(capture, "MUMEI_QUERY_CACHE").is_some() {
                "resolved"
            } else {
                "defaulted"
            },
            if runtime_env(capture, "MUMEI_QUERY_CACHE").is_some() {
                "environment"
            } else {
                "default"
            },
            "applicable",
            if query_cache_active {
                "resolved"
            } else {
                "feature_not_executed"
            },
            "query_cache_lane_enablement",
        ),
        runtime_effective_setting(
            "semantic_model.integer_encoding",
            rc::tagged_string(if facts.bitvec_i64 { "bv64" } else { "int" }),
            &["mumei.cli.verify.bitvec_i64"],
            if facts.bitvec_i64 {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.bitvec_i64 {
                "explicit_cli"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "whole_run_integer_encoding_opt_in",
        ),
        runtime_effective_setting(
            "semantic_model.f64_model",
            rc::tagged_string(if facts.ieee754_f64 {
                "ieee754"
            } else {
                "exact_rational"
            }),
            &["mumei.cli.verify.ieee754_f64"],
            if facts.ieee754_f64 {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.ieee754_f64 {
                "explicit_cli"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "whole_run_f64_model_selection",
        ),
        runtime_effective_setting(
            "additional_assurance.fixed_width_overflow_check",
            rc::tagged_bool(facts.check_i64_overflow),
            &["mumei.cli.verify.check_i64_overflow"],
            if facts.check_i64_overflow {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.check_i64_overflow {
                "explicit_cli"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "fixed_width_overflow_check_enablement",
        ),
        runtime_effective_setting(
            "additional_assurance.vacuity_check",
            rc::tagged_bool(facts.enable_vacuity_check),
            &[
                "mumei.cli.verify.enable_vacuity_check",
                "mumei.cli.verify.profile",
                "mumei.config.verify.profile",
            ],
            if facts.enable_vacuity_check {
                "resolved"
            } else {
                "defaulted"
            },
            if capture.pre_profile_flags.enable_vacuity_check {
                "explicit_cli"
            } else if facts.enable_vacuity_check && capture.resolved_profile.is_some() {
                "profile_expansion"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "vacuity_check_enablement",
        ),
        runtime_effective_setting(
            "additional_assurance.loop_detection",
            rc::tagged_bool(facts.detect_loops),
            &[
                "mumei.cli.verify.detect_loops",
                "mumei.cli.verify.profile",
                "mumei.config.verify.profile",
            ],
            if facts.detect_loops {
                "resolved"
            } else {
                "defaulted"
            },
            if capture.pre_profile_flags.detect_loops {
                "explicit_cli"
            } else if facts.detect_loops && capture.resolved_profile.is_some() {
                "profile_expansion"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "loop_detection_enablement",
        ),
        runtime_effective_setting(
            "trust_admission.strict_imports",
            rc::tagged_bool(facts.strict_imports),
            &[
                "mumei.cli.verify.strict_imports",
                "mumei.cli.verify.profile",
                "mumei.config.verify.profile",
            ],
            if facts.strict_imports {
                "resolved"
            } else {
                "defaulted"
            },
            if capture.pre_profile_flags.strict_imports {
                "explicit_cli"
            } else if facts.strict_imports && capture.resolved_profile.is_some() {
                "profile_expansion"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "strict_imports_enablement",
        ),
        runtime_effective_setting(
            "trust_admission.lean_verified_acceptance",
            rc::tagged_bool(facts.allow_lean_verified),
            &[
                "mumei.cli.verify.allow_lean_verified",
                "mumei.cli.verify.escalate_lean",
            ],
            if facts.allow_lean_verified {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.allow_lean_verified {
                "explicit_cli"
            } else {
                "default"
            },
            "applicable",
            "resolved",
            "lean_verified_acceptance_enablement",
        ),
        runtime_effective_setting(
            "trust_admission.external_proof_bridge",
            rc::tagged_bool(facts.escalate_lean),
            &["mumei.cli.verify.escalate_lean"],
            if facts.escalate_lean {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.escalate_lean {
                "explicit_cli"
            } else {
                "default"
            },
            "applicable",
            if facts.escalate_lean {
                "resolved"
            } else {
                "feature_not_executed"
            },
            "external_proof_bridge_enablement",
        ),
        runtime_effective_setting(
            "solver_resource.property_test_budget",
            json!({"kind":"absent"}),
            &[
                "mumei.cli.verify.property_based_test",
                "mumei.cli.verify.property_based_test_count",
                "mumei.cli.verify.property_based_test_seed",
                "mumei.cli.verify.property_based_test_max_shrink_steps",
            ],
            if facts.property_based_test {
                "resolved"
            } else {
                "defaulted"
            },
            if facts.property_based_test {
                "explicit_cli"
            } else {
                "default"
            },
            "applicable",
            if facts.property_based_test {
                "resolved"
            } else {
                "feature_not_executed"
            },
            "property_test_budget_enablement",
        ),
    ];

    if let Some(limit) = facts.verifier_resource_limit {
        effective_settings.push(runtime_effective_setting(
            "solver_resource.resource_limit",
            rc::tagged_integer(u64::from(limit.get())),
            &["mumei.cli.verify.verifier_resource_limit"],
            "resolved",
            "explicit_cli",
            "applicable",
            "resolved",
            "verifier_per_query_rlimit",
        ));
    }

    let wall_clock_raw = runtime_env(capture, "MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS");
    let (wall_clock_value, wall_clock_resolution) = runtime_u64_value(wall_clock_raw);
    effective_settings.push(runtime_effective_setting(
        "solver_resource.external_tool_timeout",
        wall_clock_value,
        &["mumei.env.MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS"],
        if wall_clock_raw.is_some() {
            wall_clock_resolution
        } else {
            "absent"
        },
        if wall_clock_raw.is_some() && orchestration_active {
            "integration_injection"
        } else if wall_clock_raw.is_some() {
            "environment"
        } else {
            "default"
        },
        if orchestration_active {
            "applicable"
        } else {
            "not_applicable"
        },
        if orchestration_active {
            "resolved"
        } else {
            "not_applicable"
        },
        "parent_wall_clock_cancellation_timeout",
    ));
    let memory_raw = runtime_env(capture, "MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB");
    let (memory_value, memory_resolution) = runtime_u64_value(memory_raw);
    effective_settings.push(runtime_effective_setting(
        "solver_resource.worker_memory",
        memory_value,
        &["mumei.env.MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB"],
        if memory_raw.is_some() {
            memory_resolution
        } else {
            "absent"
        },
        if memory_raw.is_some() && orchestration_active {
            "integration_injection"
        } else if memory_raw.is_some() {
            "environment"
        } else {
            "default"
        },
        if orchestration_active {
            "applicable"
        } else {
            "not_applicable"
        },
        if orchestration_active {
            "resolved"
        } else {
            "not_applicable"
        },
        "parent_worker_memory_limit",
    ));
    let cache_policy = runtime_env(capture, "MUMEI_ORCHESTRATION_CACHE_POLICY");
    effective_settings.push(runtime_effective_setting(
        "cache_reuse.orchestration_result_cache",
        match cache_policy {
            Some("disabled") => rc::tagged_string("disabled"),
            Some("miss") => rc::tagged_string("miss"),
            _ => rc::tagged_absent(),
        },
        &[
            "mumei.env.MUMEI_ORCHESTRATION_CACHE_POLICY",
            "mumei.mcp.verify_with_orchestration.enable_cache",
        ],
        if matches!(cache_policy, Some("disabled" | "miss")) {
            "resolved"
        } else {
            "absent"
        },
        if cache_policy.is_some() && orchestration_active {
            "integration_injection"
        } else if cache_policy.is_some() {
            "environment"
        } else {
            "default"
        },
        if orchestration_active {
            "applicable"
        } else {
            "not_applicable"
        },
        if orchestration_active {
            "resolved"
        } else {
            "not_applicable"
        },
        "parent_cache_lookup_outcome",
    ));

    let mut atoms = Vec::new();
    let mut crosschecks = Vec::new();
    for (atom_index, cert_atom) in cert.atoms.iter().enumerate() {
        let default_observation;
        let observation = if let Some(observation) = facts.observations.get(&cert_atom.name) {
            observation
        } else {
            default_observation = AtomRuntimeObservation::new(query_cache_active);
            &default_observation
        };
        let evidence = cert_atom.evidence_generation.as_ref();
        let integer_encoding = cert_atom.encoding.as_str();
        let f64_model = evidence.map_or(
            if facts.ieee754_f64 {
                "ieee754"
            } else {
                "exact_rational"
            },
            |metadata| metadata.semantic_model.f64_model.as_str(),
        );
        let integer_crosscheck = evidence.map_or("not_evaluated", |metadata| {
            if metadata.semantic_model.integer_encoding.as_str() == integer_encoding {
                "consistent"
            } else {
                "contradictory"
            }
        });
        let f64_crosscheck = evidence.map_or("not_evaluated", |metadata| {
            if metadata.semantic_model.f64_model.as_str() == f64_model {
                "consistent"
            } else {
                "contradictory"
            }
        });
        let integer_provenance = if facts.bitvec_i64 {
            "explicit_cli"
        } else if integer_encoding == "bv64" {
            "derived"
        } else {
            "default"
        };
        let timeout = observation.solver_timeout.as_ref();
        let multiplier_reasons = timeout.map_or_else(Vec::new, |record| {
            let mut reasons = Vec::new();
            if record.string_constraints {
                reasons.push("string_constraints");
            }
            if record.array_forall {
                reasons.push("array_forall");
            }
            reasons
        });
        atoms.push(json!({
            "atom_index": atom_index,
            "semantic_model": {
                "integer_encoding": runtime_atom_semantic_dimension(
                    "semantic_model.integer_encoding",
                    integer_encoding,
                    &["mumei.cli.verify.bitvec_i64"],
                    integer_provenance,
                    integer_crosscheck,
                ),
                "f64_model": runtime_atom_semantic_dimension(
                    "semantic_model.f64_model",
                    f64_model,
                    &["mumei.cli.verify.ieee754_f64"],
                    if facts.ieee754_f64 { "explicit_cli" } else { "default" },
                    f64_crosscheck,
                ),
            },
            "solver_timeout": {
                "base_ms": timeout.map_or(facts.effective_timeout_ms, |record| record.base_ms),
                "multiplier": timeout.map_or(1, |record| record.multiplier),
                "multiplier_reasons": multiplier_reasons,
                "effective_ms": timeout.map_or(facts.effective_timeout_ms, |record| record.effective_ms),
                "resolution_state": if timeout.is_some() { "resolved" } else { "unknown" },
            },
            "solver_execution": {
                "execution_state": observation.execution_state,
                "fresh_solver_invocation": observation.fresh_solver_invocation,
                "reuse_kind": observation.reuse_kind,
                "detail": observation.solver_detail,
            },
            "cache_reuse": {
                "project_cache": runtime_lane_json(&observation.project_cache),
                "proof_store": runtime_lane_json(&observation.proof_store),
                "query_cache": runtime_lane_json(&observation.query_cache),
                "import_reuse": runtime_lane_json(&observation.import_reuse),
            },
            "property_based_test": {
                "configured": facts.property_based_test,
                "count": rc::tagged_integer(facts.property_based_test_count as u64),
                "seed": facts.property_based_test_seed.map_or_else(
                    || {
                        if facts.property_based_test {
                            rc::tagged_integer(verification::PropertyBasedTestConfig::default().seed)
                        } else {
                            rc::tagged_absent()
                        }
                    },
                    rc::tagged_integer,
                ),
                "max_shrink_steps": rc::tagged_integer(facts.property_based_test_max_shrink_steps as u64),
                "execution_state": observation.property_execution_state,
            },
            "assurance_checks": {
                "vacuity_check": rc::tagged_bool(facts.enable_vacuity_check),
                "fixed_width_overflow_check": rc::tagged_bool(facts.check_i64_overflow),
                "loop_detection": rc::tagged_bool(facts.detect_loops),
            },
        }));
        for (dimension, state) in [
            ("integer_encoding", integer_crosscheck),
            ("f64_model", f64_crosscheck),
        ] {
            crosschecks.push(json!({
                "atom_index": atom_index,
                "dimension": dimension,
                "state": state,
            }));
        }
    }
    let crosscheck_state = if crosschecks.iter().any(|check| {
        check.get("state").and_then(serde_json::Value::as_str) == Some("contradictory")
    }) {
        "contradictory"
    } else if crosschecks.iter().all(|check| {
        check.get("state").and_then(serde_json::Value::as_str) == Some("not_evaluated")
    }) {
        "not_evaluated"
    } else {
        "consistent"
    };

    json!({
        "schema": rc::RUNTIME_SCHEMA,
        "taxonomy": rc::taxonomy_reference(),
        "static_mapping": rc::static_mapping_reference(),
        "producer": {
            "name": "mumei",
            "version": env!("CARGO_PKG_VERSION"),
            "producer_schema_revision": rc::PRODUCER_SCHEMA_REVISION,
        },
        "lane_binding": {
            "capability_id": "verify_contract",
            "execution_lane_instance_id": "verify-main",
            "invocation_surface": "mumei.cli.verify",
        },
        "surface_inputs": surface_inputs,
        "effective_settings": effective_settings,
        "lanes": [
            {
                "execution_lane_instance_id": "verify-main",
                "capability_id": "verify_contract",
                "execution_state": "resolved",
                "applicability_state": "applicable",
                "detail": "primary_verify_lane",
            },
            {
                "execution_lane_instance_id": "verify-project-cache",
                "capability_id": "verify_contract",
                "execution_state": if bounded_verification { "feature_not_executed" } else { "resolved" },
                "applicability_state": "applicable",
                "detail": if bounded_verification { "verifier_resource_limit" } else { "project_cache_lane_executed" },
            },
            {
                "execution_lane_instance_id": "verify-proof-store",
                "capability_id": "verify_contract",
                "execution_state": if facts.proof_store_active { "resolved" } else { "feature_not_executed" },
                "applicability_state": "applicable",
                "detail": if facts.proof_store_active { "proof_store_lane_executed" } else { "proof_store_lane_not_executed" },
            },
            {
                "execution_lane_instance_id": "verify-query-cache",
                "capability_id": "verify_contract",
                "execution_state": if query_cache_active
                    && atoms.iter().any(|atom| {
                        atom["solver_execution"]["fresh_solver_invocation"]
                            .as_bool()
                            .unwrap_or(false)
                    })
                {
                    "resolved"
                } else {
                    "feature_not_executed"
                },
                "applicability_state": "applicable",
                "detail": if query_cache_active
                    && atoms.iter().any(|atom| {
                        atom["solver_execution"]["fresh_solver_invocation"]
                            .as_bool()
                            .unwrap_or(false)
                    })
                {
                    "query_cache_lane_executed"
                } else {
                    "query_cache_lane_not_executed"
                },
            },
            {
                "execution_lane_instance_id": "verify-import-reuse",
                "capability_id": "verify_contract",
                "execution_state": if cert.atoms.iter().any(|atom| atom.verification_reuse == Some(proof_cert::VerificationReuse::Import)) { "resolved" } else { "feature_not_executed" },
                "applicability_state": "applicable",
                "detail": "import_reuse_lane_observation",
            },
            {
                "execution_lane_instance_id": "mcp-orchestration-parent",
                "capability_id": "verify_contract",
                "execution_state": if orchestration_active { "resolved" } else { "not_applicable" },
                "applicability_state": if orchestration_active { "applicable" } else { "not_applicable" },
                "detail": if orchestration_active { "explicit_orchestration_handoff" } else { "orchestration_handoff_absent" },
            },
        ],
        "atoms": atoms,
        "coverage": {
            "complete_for_slice": true,
            "unmapped_evidence_affecting_surfaces": [],
            "notes": [
                "solver_cache_scope_dead_write",
                "runtime_facts_producer_declared",
                "mcp_compatibility_env_not_inferred",
            ],
        },
        "semantic_crosscheck": {
            "state": crosscheck_state,
            "checks": crosschecks,
        },
    })
}

pub(crate) fn cmd_verify(options: VerifyOptions<'_>) -> VerifyOutcome {
    let VerifyOptions {
        input,
        manifest_config,
        runtime_capture,
        proof_store: proof_store_flag,
        disable_execution_log,
        task_id,
        solver_timeout,
        verifier_resource_limit,
        cache_scope,
        generate_proof_cert,
        escalate_lean,
        emit_escalation_bundle,
        emit_escalation_metrics,
        emit_decidable_metrics,
        emit_reconstruction_loss,
        emit_loss_vector,
        emit_structured_feedback,
        emit_human_review_queue,
        emit_proof_graph,
        repro_stem,
        sarif,
        write_sarif,
        cert_output,
        report_dir,
        json_output,
        strict_imports,
        allow_lean_verified,
        enable_cross_spec_verification,
        cross_spec_files,
        enable_spurious_detection,
        property_based_test,
        warn_fragment,
        ieee754_f64,
        bitvec_i64,
        check_i64_overflow,
        warn_untyped_arrays,
        strict_array_types,
        property_based_test_count,
        property_based_test_seed,
        property_based_test_max_shrink_steps,
        harness_contract,
        intent_fidelity,
        artifact_paths,
        budget_policy_fingerprint,
        emit_contract_manifest,
        enable_vacuity_check,
        detect_loops,
        discard_stale_report_on_early_exit,
        suggest_cegis,
    } = options;
    let sarif_result_start = sarif.map_or(0, |collector| collector.borrow().results.len());
    if emit_loss_vector {
        std::env::set_var(verification::ENABLE_RECONSTRUCTION_LOSS_ENV, "1");
    }
    let structured_feedback_stdout = emit_structured_feedback && cert_output.is_none();
    let loss_vector_stdout = emit_loss_vector && cert_output.is_none();
    let quiet_output = json_output || structured_feedback_stdout || loss_vector_stdout;
    let emit_early_outcome = |outcome: VerifyOutcome, message: &str| {
        if emit_structured_feedback {
            let mut feedback = StructuredFeedback::verification_failed(None, None, None, None);
            feedback.set_outcome_class(outcome.feedback_class(&[]));
            feedback.raw_reason = Some(message.to_string());
            if let Ok(payload) = feedback.to_json() {
                if let Some(output) = cert_output {
                    if let Err(err) = std::fs::write(output, payload) {
                        eprintln!("❌ Failed to write structured feedback: {err}");
                    }
                } else if !json_output {
                    println!("{payload}");
                }
            }
        }
        early_outcome(outcome, message, json_output, quiet_output)
    };
    if let Err(message) = z3_availability() {
        eprintln!("{message}");
        if discard_stale_report_on_early_exit {
            discard_stale_report(report_dir);
        }
        return emit_early_outcome(VerifyOutcome::InternalError, &message);
    }
    let (build_cfg, proof_cfg) = if let Some((_, ref m)) = manifest_config {
        (m.build.clone(), m.proof.clone())
    } else {
        (
            manifest::BuildConfig::default(),
            manifest::ProofConfig::default(),
        )
    };
    let proof_store = if verifier_resource_limit.is_none() && (proof_store_flag || proof_cfg.store)
    {
        match resolver::ProofStore::open(None) {
            Ok(store) => Some(store),
            Err(error) => {
                eprintln!("⚠️  proof store unavailable: {error}");
                None
            }
        }
    } else {
        None
    };
    let enable_cross_spec_verification = enable_cross_spec_verification
        || proof_cfg.cross_spec_verify
        || !cross_spec_files.is_empty();
    let orchestration_solver_timeout_ms = (runtime_orchestration_active(&runtime_capture))
        .then(|| runtime_env(&runtime_capture, "MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS"))
        .flatten()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0);
    let effective_timeout_ms = solver_timeout
        .or(orchestration_solver_timeout_ms)
        .unwrap_or(proof_cfg.timeout_ms);
    let property_based_config =
        property_based_test.then(|| verification::PropertyBasedTestConfig {
            test_count: property_based_test_count,
            max_shrink_steps: property_based_test_max_shrink_steps,
            seed: property_based_test_seed
                .unwrap_or(verification::PropertyBasedTestConfig::default().seed),
            ..verification::PropertyBasedTestConfig::default()
        });
    // Capture the input digest before verification starts: hashing the file
    // after the pass would bind the verdict to whatever content an editor
    // saved mid-run instead of the content that was actually verified.
    let execution_log_input_digest = std::fs::read(input)
        .ok()
        .map(|bytes| mumei_core::execution_log::input_digest_of(&bytes));
    let (mut items, mut module_env, mut imports, source) =
        match try_load_and_prepare_for_verify(input, strict_imports, allow_lean_verified) {
            Ok(result) => result,
            Err(e) => {
                eprintln!("  ❌ {e}");
                if discard_stale_report_on_early_exit {
                    discard_stale_report(report_dir);
                }
                return emit_early_outcome(VerifyOutcome::InputError, &e);
            }
        };
    if let Err(e) = load_cross_spec_files(
        cross_spec_files,
        strict_imports,
        allow_lean_verified,
        &mut items,
        &mut module_env,
        &mut imports,
        !quiet_output,
    ) {
        eprintln!("  ❌ {e}");
        if discard_stale_report_on_early_exit {
            discard_stale_report(report_dir);
        }
        return emit_early_outcome(VerifyOutcome::InputError, &e);
    }

    if !quiet_output {
        println!("🗡️  Mumei verify: verifying '{}'...", input);
        if let Some(config) = &property_based_config {
            println!(
                "  🎲 Property-based validation: {} generated input(s), seed {}",
                config.test_count, config.seed
            );
        }
    }

    let output_dir = match report_dir {
        Some(dir) => Path::new(dir),
        None => Path::new("."),
    };
    // Ensure report directory exists when explicitly specified
    if report_dir.is_some() {
        let _ = std::fs::create_dir_all(output_dir);
    }
    // Without --report-dir the per-atom report.json is staged in a private
    // temp dir so two concurrent `mumei verify` runs in the same cwd can't
    // overwrite each other's intermediate reports; the guard publishes the
    // finished reports back to output_dir (cwd) when cmd_verify returns.
    let staging_dir = report_dir
        .is_none()
        .then(create_private_staging_dir)
        .flatten();
    let _report_staging = staging_dir.as_ref().map(|dir| ReportStaging {
        staging: dir.clone(),
        publish_to: output_dir.to_path_buf(),
    });
    let atom_report_dir = staging_dir.as_deref().unwrap_or(output_dir);
    let verification_config = verification::VerificationConfig {
        timeout_ms: effective_timeout_ms,
        global_max_unroll: build_cfg.max_unroll,
        enable_cross_spec_verification,
        collect_decidable_fragment_metrics: emit_decidable_metrics,
        enable_spurious_detection,
        enable_vacuity_check,
        detect_loops,
        suggest_cegis,
        ieee754_f64,
        bitvec_i64,
        check_i64_overflow,
        property_based_test: property_based_config,
        ignore_ambient_verification_timeout: false,
    };
    let input_path = Path::new(input);
    let base_dir = input_path.parent().unwrap_or(Path::new("."));
    let cache_base_dir = if cache_scope == "global" {
        Path::new(".")
    } else {
        base_dir
    };
    if let Some(task_id) = task_id {
        std::env::set_var("MUMEI_TASK_ID", task_id);
    }
    std::env::set_var(
        "MUMEI_VERIFICATION_TIMEOUT_MS",
        effective_timeout_ms.to_string(),
    );
    std::env::set_var("MUMEI_SOLVER_CACHE_SCOPE", cache_scope);
    let mut verified = 0;
    let mut failed = 0;
    let mut unverifiable = 0;
    let mut solver_inconclusive = 0;
    let mut infra_errors = 0;
    let mut skipped = 0;
    let mut skipped_clause_details = Vec::new();
    let mut escalated = 0;
    let mut loop_suggestions: Vec<serde_json::Value> = Vec::new();
    let mut reconstruction_losses: std::collections::HashMap<String, ReconstructionLoss> =
        std::collections::HashMap::new();
    let mut inferred_invariants: std::collections::HashMap<
        String,
        Vec<verification::invariant_inference::InferredInvariant>,
    > = std::collections::HashMap::new();
    let mut loss_vectors: Vec<serde_json::Value> = Vec::new();
    let mut structured_feedbacks = Vec::new();
    let mut repros = repro_stem.map(|_| Vec::new());
    let mut diagnostics: Vec<verification::Diagnostic> = Vec::new();
    let mut failure_diagnostics: Vec<verification::Diagnostic> = Vec::new();
    let emit_lean_artifacts = escalate_lean || emit_escalation_bundle || emit_escalation_metrics;

    // Plan 11B: Track per-atom verification results for proof certificates
    let mut cert_results: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    let mut reused_from_store = std::collections::HashSet::new();
    let mut verification_reuse = std::collections::HashMap::new();
    let mut runtime_observations = std::collections::HashMap::new();
    let mut lean_escalation_metrics_json: Option<serde_json::Value> = None;
    let mut proof_graph_cross_spec: Option<cross_spec::CrossSpecResult> = None;
    let mut session_analysis_skips = Vec::new();
    let mut lean_verified_atoms: Vec<String> = Vec::new();

    if emit_contract_manifest {
        let manifest = verification::generate_contract_manifest(&module_env);
        let manifest_path = if let (Some(output), false) = (
            cert_output,
            generate_proof_cert
                || escalate_lean
                || emit_escalation_bundle
                || emit_escalation_metrics,
        ) {
            PathBuf::from(output)
        } else {
            output_dir.join("contract-manifest.json")
        };
        match serde_json::to_string_pretty(&manifest)
            .map_err(|e| e.to_string())
            .and_then(|json| std::fs::write(&manifest_path, json).map_err(|e| e.to_string()))
        {
            Ok(()) => {
                if !quiet_output {
                    println!(
                        "  📜 Contract manifest written to: {}",
                        manifest_path.display()
                    );
                }
            }
            Err(e) => {
                if !quiet_output {
                    eprintln!("  ⚠️  Failed to write contract manifest: {}", e);
                }
                infra_errors += 1;
            }
        }
    }

    // Feature 2: Register dependencies for all atoms before verification
    for item in &items {
        match item {
            Item::Atom(atom) => {
                if verification_config.detect_loops {
                    let loops = verification::detect_loops_needing_invariants(atom);
                    if !loops.is_empty() {
                        if !quiet_output {
                            println!(
                                "  🔁 '{}': {} loop(s) may need invariant strengthening",
                                atom.name,
                                loops.len()
                            );
                        }
                        if verification_config.suggest_cegis {
                            loop_suggestions.push(serde_json::json!({
                                "atom": atom.name,
                                "loops": loops,
                            }));
                        }
                    }
                }
                let callees = resolver::collect_callees_from_atom(atom);
                module_env.register_dependencies(&atom.name, callees);
            }
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
                    if verification_config.detect_loops {
                        let loops = verification::detect_loops_needing_invariants(method);
                        if !loops.is_empty() {
                            if !quiet_output {
                                println!(
                                    "  🔁 '{}': {} loop(s) may need invariant strengthening",
                                    qualified_name,
                                    loops.len()
                                );
                            }
                            if verification_config.suggest_cegis {
                                loop_suggestions.push(serde_json::json!({
                                    "atom": qualified_name,
                                    "loops": loops,
                                }));
                            }
                        }
                    }
                    let callees = resolver::collect_callees_from_atom(method);
                    module_env.register_dependencies(&qualified_name, callees);
                }
            }
            _ => {}
        }
    }

    // Feature 2: Migrate old cache and load enhanced verification cache
    let mut verification_cache = if verifier_resource_limit.is_some() {
        Default::default()
    } else {
        resolver::migrate_old_cache(cache_base_dir);
        resolver::load_verification_cache(cache_base_dir)
    };
    let mut law_resource_observations = std::collections::BTreeMap::new();
    let mut prior_rejection_report: Option<serde_json::Value> = None;
    let mut error_cover_results: std::collections::HashMap<String, Vec<serde_json::Value>> =
        std::collections::HashMap::new();

    for item in &items {
        match item {
            Item::ImplDef(impl_def) => {
                if !quiet_output {
                    println!(
                        "  🔧 Verifying impl {} for {}...",
                        impl_def.trait_name, impl_def.target_type
                    );
                }
                let label = format!("impl {} for {}", impl_def.trait_name, impl_def.target_type);
                let started_at = std::time::SystemTime::now();
                let ((result, resource), captured_report) =
                    verification::with_visualizer_report_capture(
                        verifier_resource_limit.is_some(),
                        || {
                            verification::with_verifier_resource_limit(
                                verifier_resource_limit,
                                || {
                                    verification::verify_impl_with_options(
                                        impl_def,
                                        &module_env,
                                        atom_report_dir,
                                        verification_config.ieee754_f64,
                                        verification_config.bitvec_i64,
                                    )
                                },
                            )
                        },
                    );
                if let Some(resource) = resource {
                    law_resource_observations.insert(label.clone(), resource);
                }
                match result {
                    Ok(_) => {
                        if !quiet_output {
                            println!(
                                "    ✅ Laws verified [scope: solver-checked trait laws under the recorded solver semantics]"
                            );
                        }
                        verified += 1;
                    }
                    Err(e) => {
                        // Same classification as the atom path: a law Z3 could
                        // neither prove nor refute is inconclusive, not a rejection.
                        let error_message = e.to_string();
                        let z3_result = verification::z3_result_from_error_message(&error_message);
                        if z3_result.is_some_and(is_solver_inconclusive) {
                            solver_inconclusive += 1;
                        }
                        let report = if verifier_resource_limit.is_some() {
                            captured_report
                                .filter(|report| report["atom"].as_str() == Some(label.as_str()))
                        } else {
                            read_fresh_impl_report(atom_report_dir, &label, started_at)
                        };
                        if let Some(sarif) = sarif {
                            sarif.borrow_mut().push_trait_law_failure(
                                &label,
                                &error_message,
                                z3_result,
                                report.as_ref(),
                                &impl_def.span,
                            );
                        }
                        if emit_structured_feedback || json_output {
                            structured_feedbacks.push(
                                structured_feedback_for_error(
                                    report.as_ref(),
                                    &impl_def.span,
                                    None,
                                    &e,
                                )
                                .into(),
                            );
                        }
                        if z3_result == Some("resource_limit") {
                            if let Some(prior) = &prior_rejection_report {
                                let _ = std::fs::write(
                                    atom_report_dir.join("report.json"),
                                    prior.to_string(),
                                );
                            }
                        } else if verifier_resource_limit.is_some()
                            && !z3_result.is_some_and(is_solver_inconclusive)
                        {
                            if let Some(report) =
                                report.filter(|report| report["status"] == "failed")
                            {
                                prior_rejection_report = Some(report);
                            }
                        }
                        if !quiet_output {
                            let resolved = resolve_source_for_span(&source, &impl_def.span);
                            let e = e.with_source(&resolved, &impl_def.span);
                            eprintln!("{:?}", miette::Report::new(e));
                        }
                        failed += 1;
                    }
                }
            }
            Item::Atom(atom) => {
                let mut ctx = VerifyContext {
                    verifier_resource_limit,
                    prior_rejection_report: &mut prior_rejection_report,
                    module_env: &mut module_env,
                    verification_cache: &mut verification_cache,
                    error_cover_results: &mut error_cover_results,
                    proof_store: proof_store.as_ref(),
                    reused_atoms: &mut reused_from_store,
                    verification_reuse: &mut verification_reuse,
                    runtime_observations: &mut runtime_observations,
                    verification_config: &verification_config,
                    output_dir: atom_report_dir,
                    source: &source,
                    json_output,
                    quiet_output,
                    emit_structured_feedback,
                    repros: repros.as_mut(),
                    emit_lean_artifacts,
                    enable_spurious_detection,
                    warn_fragment,
                    warn_untyped_arrays,
                    strict_array_types,
                    strict_imports,
                    diagnostics: &mut diagnostics,
                    failure_diagnostics: &mut failure_diagnostics,
                    loss_vectors: &mut loss_vectors,
                    structured_feedbacks: &mut structured_feedbacks,
                    reconstruction_losses: &mut reconstruction_losses,
                    inferred_invariants: &mut inferred_invariants,
                    cert_results: &mut cert_results,
                    sarif,
                    verified: &mut verified,
                    failed: &mut failed,
                    unverifiable: &mut unverifiable,
                    solver_inconclusive: &mut solver_inconclusive,
                    skipped: &mut skipped,
                    skipped_clause_details: &mut skipped_clause_details,
                    escalated: &mut escalated,
                };
                verify_single_atom(atom, &atom.name, &mut ctx);
            }
            Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    let qualified_name = format!("{}::{}", impl_block.struct_name, method.name);
                    let mut qualified_method = method.clone();
                    qualified_method.name = qualified_name.clone();
                    let mut ctx = VerifyContext {
                        verifier_resource_limit,
                        prior_rejection_report: &mut prior_rejection_report,
                        module_env: &mut module_env,
                        verification_cache: &mut verification_cache,
                        error_cover_results: &mut error_cover_results,
                        proof_store: proof_store.as_ref(),
                        reused_atoms: &mut reused_from_store,
                        verification_reuse: &mut verification_reuse,
                        runtime_observations: &mut runtime_observations,
                        verification_config: &verification_config,
                        output_dir: atom_report_dir,
                        source: &source,
                        json_output,
                        quiet_output,
                        emit_structured_feedback,
                        repros: repros.as_mut(),
                        emit_lean_artifacts,
                        enable_spurious_detection,
                        warn_fragment,
                        warn_untyped_arrays,
                        strict_array_types,
                        strict_imports,
                        diagnostics: &mut diagnostics,
                        failure_diagnostics: &mut failure_diagnostics,
                        loss_vectors: &mut loss_vectors,
                        structured_feedbacks: &mut structured_feedbacks,
                        reconstruction_losses: &mut reconstruction_losses,
                        inferred_invariants: &mut inferred_invariants,
                        cert_results: &mut cert_results,
                        sarif,
                        verified: &mut verified,
                        failed: &mut failed,
                        unverifiable: &mut unverifiable,
                        solver_inconclusive: &mut solver_inconclusive,
                        skipped: &mut skipped,
                        skipped_clause_details: &mut skipped_clause_details,
                        escalated: &mut escalated,
                    };
                    verify_single_atom(&qualified_method, &qualified_name, &mut ctx);
                }
            }
            _ => {}
        }
    }

    // Feature 2: Save enhanced verification cache
    // Note: invalidate_dependents is not needed here because compute_proof_hash
    // already includes callee signatures (requires/ensures) in the hash.
    // If a callee's contract changes, all callers will have different proof hashes
    // and be re-verified automatically.
    if verifier_resource_limit.is_none() {
        resolver::save_verification_cache(cache_base_dir, &verification_cache);
    }

    if let (Some(stem), Some(repros)) = (repro_stem, repros) {
        if let Err(error) = write_counterexample_repros(output_dir, stem, &repros) {
            eprintln!(
                "Failed to write counterexample repro in '{}': {error}",
                output_dir.display()
            );
            infra_errors += 1;
        }
    }

    if emit_decidable_metrics {
        let metrics_path = cert_output
            .filter(|_| !generate_proof_cert)
            .map(PathBuf::from)
            .unwrap_or_else(|| output_dir.join("decidable_metrics.json"));
        match save_decidable_fragment_metrics(&module_env, &metrics_path, !quiet_output) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("❌ {err}");
                infra_errors += 1;
            }
        }
    }

    if emit_reconstruction_loss {
        let loss_path = cert_output
            .filter(|_| !generate_proof_cert && !emit_escalation_bundle && !emit_escalation_metrics)
            .map(PathBuf::from)
            .unwrap_or_else(|| output_dir.join("reconstruction_loss.json"));
        match save_reconstruction_losses(&reconstruction_losses, &loss_path, !quiet_output) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("❌ {err}");
                infra_errors += 1;
            }
        }
    }

    if enable_cross_spec_verification {
        match save_cross_spec_report(&module_env, output_dir, !quiet_output) {
            Ok(cross_spec_result) => {
                if emit_proof_graph {
                    // The graph is written after Lean escalation, so atoms the
                    // bridge discharges are not reported as unresolved.
                    proof_graph_cross_spec = Some(cross_spec_result.clone());
                }
                if cross_spec_result.summary.inconsistent_calls > 0 && !quiet_output {
                    eprintln!(
                        "Warning: {} inconsistent contract calls detected",
                        cross_spec_result.summary.inconsistent_calls
                    );
                }
                if cross_spec_result.summary.circular_dependency_count > 0 && !quiet_output {
                    eprintln!(
                        "Warning: {} circular dependencies detected",
                        cross_spec_result.summary.circular_dependency_count
                    );
                }
                if cross_spec_result.summary.global_invariant_conflict_count > 0 && !quiet_output {
                    eprintln!(
                        "Warning: {} global invariant conflicts detected",
                        cross_spec_result.summary.global_invariant_conflict_count
                    );
                }
                session_analysis_skips = cross_spec_result.session_analysis_skips;
                for skip in &session_analysis_skips {
                    if !quiet_output {
                        eprintln!("Warning: session protocol not checked: {}", skip.message);
                    }
                    diagnostics.push(verification::Diagnostic {
                        code: "session_analysis_skipped".into(),
                        severity: "warning".into(),
                        atom: String::new(),
                        message: skip.message.clone(),
                        failure_type: None,
                        violation_type: None,
                        tags: Vec::new(),
                        escalation_reason: None,
                    });
                }
                // Session protocol violations are syntactically decided from
                // effect_pre/effect_post contracts, so they are hard errors.
                for violation in &cross_spec_result.session_protocol_violations {
                    if !quiet_output {
                        eprintln!(
                            "  ❌ Session protocol violation ({}): {}\n     Suggested fix: {}",
                            violation.kind, violation.message, violation.suggested_fix
                        );
                    }
                    if let Some(sarif) = sarif {
                        sarif.borrow_mut().push_session_protocol_violation(
                            violation,
                            find_session_caller_span(
                                &items,
                                &violation.caller_atom,
                                &violation.caller_file,
                            ),
                        );
                    }
                    failed += 1;
                }
            }
            Err(e) => {
                if !quiet_output {
                    eprintln!("  ⚠️  Failed to write cross-spec report: {}", e);
                }
                infra_errors += 1;
            }
        }
    }

    let mut certificate_spec_resource = None;
    // Plan 11B: Generate proof certificate if requested
    if generate_proof_cert
        || escalate_lean
        || emit_escalation_bundle
        || emit_escalation_metrics
        || emit_human_review_queue
    {
        let mut atom_refs: Vec<&parser::Atom> = items
            .iter()
            .filter_map(|item| {
                if let Item::Atom(a) = item {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        // Also include ImplBlock methods in the certificate (with qualified names)
        let mut qualified_methods: Vec<parser::Atom> = Vec::new();
        for item in &items {
            if let Item::ImplBlock(ib) = item {
                for method in &ib.methods {
                    let mut qualified = method.clone();
                    qualified.name = format!("{}::{}", ib.struct_name, method.name);
                    qualified_methods.push(qualified);
                }
            }
        }
        for qm in &qualified_methods {
            atom_refs.push(qm);
        }
        let reuse_policy =
            proof_cert::ReusePolicy::new(true, proof_store.is_some(), true, allow_lean_verified);
        let mut acceptance_permits = std::collections::HashMap::with_capacity(atom_refs.len());
        for atom in &atom_refs {
            let (z3_result, status) = cert_results
                .get(&atom.name)
                .map(|(z, s)| (z.as_str(), s.as_str()))
                .unwrap_or((proof_cert::status::Z3_SKIPPED, proof_cert::status::SKIPPED));
            let permit = proof_cert::AcceptancePermit::from_verification_outcome(
                atom,
                z3_result,
                status,
                reused_from_store.contains(&atom.name),
                verification_reuse.get(&atom.name).copied(),
                &reuse_policy,
            )
            .unwrap_or_else(|err| {
                panic!("internal error: invalid verification acceptance permit: {err}")
            });
            acceptance_permits.insert(atom.name.clone(), permit);
        }
        let mint_authority = proof_cert::CertificateMintAuthority::for_policy(reuse_policy);
        let (certificate, resource) =
            verification::with_verifier_resource_limit(verifier_resource_limit, || {
                mint_authority.mint_certificate(
                    input,
                    &atom_refs,
                    &acceptance_permits,
                    &module_env,
                    None,
                    None,
                    Some(proof_cert::HarnessCertificateMetadata {
                        harness_contract: harness_contract.clone(),
                        intent_fidelity: intent_fidelity.clone(),
                        artifact_paths: artifact_paths.clone(),
                        budget_policy_fingerprint: budget_policy_fingerprint.clone(),
                    }),
                    Some(&reconstruction_losses),
                )
            });
        certificate_spec_resource = resource;
        let mut cert = certificate.unwrap_or_else(|err| {
            panic!("internal error: certificate minting rejected by authority: {err}")
        });
        // `--bitvec-i64` is a whole-run opt-in: every obligation was encoded
        // as BV(64) even when the atom itself does not require bitvector
        // semantics, so the certificate must say so. Generation-time encoding
        // already covers atoms that semantically require it; this overrides
        // the rest for the run-wide flag.
        if verification_config.bitvec_i64 {
            for atom in &mut cert.atoms {
                atom.encoding = proof_cert::ProofEncoding::Bv64;
            }
        }
        proof_cert::apply_evidence_generation_metadata(
            &mut cert,
            verification_config.ieee754_f64,
            verification_config.check_i64_overflow,
            verification_config.enable_vacuity_check,
        );
        // Import reuse contract-trusts evidence produced by another certificate.
        // That certificate's generation metadata is not yet propagated through
        // ModuleEnv, so this run must not relabel it with its own solver modes.
        // Project-cache and proof-store reuse are safe to label because their
        // proof-cache keys include the effective semantic/checking-mode flags.
        for atom in &mut cert.atoms {
            if verification_reuse.get(&atom.name) == Some(&proof_cert::VerificationReuse::Import) {
                atom.evidence_generation = None;
            }
        }
        let mut details_by_atom = std::collections::HashMap::<_, Vec<_>>::new();
        for detail in &skipped_clause_details {
            if let (Some(atom), Some(message)) =
                (detail["atom"].as_str(), detail["message"].as_str())
            {
                details_by_atom
                    .entry(atom)
                    .or_default()
                    .push(message.to_owned());
            }
        }
        for atom in &mut cert.atoms {
            atom.reused_from_store = reused_from_store.contains(&atom.name);
            atom.verification_reuse = verification_reuse.get(&atom.name).copied();
            atom.skipped_clause_details = details_by_atom
                .remove(atom.name.as_str())
                .unwrap_or_default();
        }
        cert.runtime_effective_configuration = Some(build_runtime_effective_configuration(
            &cert,
            &runtime_capture,
            &manifest_config,
            RuntimeBuildFacts {
                solver_timeout,
                verifier_resource_limit,
                effective_timeout_ms,
                cache_scope,
                proof_store_flag,
                proof_store_active: proof_store.is_some(),
                proof_cfg: &proof_cfg,
                escalate_lean,
                allow_lean_verified,
                bitvec_i64,
                ieee754_f64,
                check_i64_overflow,
                enable_vacuity_check,
                detect_loops,
                strict_imports,
                property_based_test,
                property_based_test_count,
                property_based_test_seed,
                property_based_test_max_shrink_steps,
                observations: &runtime_observations,
            },
        ));
        super::source_cert_identity::record(&mut cert, input);
        proof_cert::refresh_certificate_integrity(&mut cert);
        let cert_path = proof_certificate_path(input, cert_output);

        if escalate_lean || emit_escalation_bundle || emit_escalation_metrics {
            let bundle = proof_cert::generate_escalation_bundle(&cert);
            if escalate_lean {
                let mut metrics = resolver::LeanEscalationMetrics::default();
                for candidate in &bundle.candidates {
                    metrics.record_candidate(candidate);
                }
                lean_escalation_metrics_json = Some(metrics.to_summary_json());
            }
            if emit_escalation_bundle {
                let bundle_path = verify_escalation_bundle_path(input, cert_output);
                match proof_cert::save_escalation_bundle(&bundle, &bundle_path) {
                    Ok(()) => {
                        if !quiet_output {
                            println!(
                                "  Lean escalation bundle written to: {}",
                                bundle_path.display()
                            );
                        }
                    }
                    Err(e) => {
                        if !quiet_output {
                            eprintln!("  ⚠️  Failed to write escalation bundle: {}", e);
                        }
                        infra_errors += 1;
                    }
                }
            }
            if escalate_lean {
                if bundle.summary.candidate_count == 0 {
                    if !quiet_output {
                        println!("  Lean escalation: no candidates; skipping mumei-lean bridge");
                    }
                } else {
                    let temp_bundle_path = lean_escalation_temp_path("escalation-bundle", "json");
                    match proof_cert::save_escalation_bundle(&bundle, &temp_bundle_path).and_then(
                        |_| {
                            run_escalation_bridge(
                                mumei_core::escalation::escalation_backend("lean")
                                    .expect("lean backend registered"),
                                &bundle,
                                &temp_bundle_path,
                                quiet_output,
                            )
                        },
                    ) {
                        Ok((lean_cert_path, lean_bundle)) => {
                            let stats = apply_escalation_cert_to_proof_certificate(
                                mumei_core::escalation::escalation_backend("lean")
                                    .expect("lean backend registered"),
                                &mut cert,
                                &lean_bundle,
                            );
                            verified += stats.newly_proven;
                            escalated = escalated.saturating_sub(stats.lean_verified);
                            lean_verified_atoms.extend(stats.lean_verified_atoms.iter().cloned());
                            if let Some(sarif) = sarif {
                                for (atom_name, disallowed) in &stats.axiom_rejected_atoms {
                                    sarif.borrow_mut().push_axiom_rejected(
                                        atom_name,
                                        disallowed.as_deref(),
                                        find_atom_span(&items, atom_name),
                                    );
                                }
                            }
                            if !quiet_output {
                                for atom_name in &stats.lean_verified_atoms {
                                    println!("  lean_verified: {atom_name}");
                                }
                                for (atom_name, disallowed) in &stats.axiom_rejected_atoms {
                                    match disallowed {
                                        Some(disallowed) => eprintln!(
                                            "  ⚠️  axiom_rejected: {atom_name} (disallowed: {})",
                                            disallowed.join(", ")
                                        ),
                                        None => eprintln!(
                                            "  ⚠️  axiom_rejected: {atom_name} (axiom audit error)"
                                        ),
                                    }
                                }
                                println!(
                                    "  Lean bridge certificate applied: {} lean_verified atom(s) from {}",
                                    stats.lean_verified,
                                    lean_cert_path.display()
                                );
                            }
                        }
                        Err(e) => {
                            if !quiet_output {
                                eprintln!("  ⚠️  Lean escalation bridge failed: {}", e);
                            }
                            infra_errors += 1;
                        }
                    }
                }
            }
            if emit_escalation_metrics {
                let mut metrics = resolver::LeanEscalationMetrics::default();
                for candidate in &bundle.candidates {
                    metrics.record_candidate(candidate);
                }
                let metrics_path = cert_path.with_extension("escalation-metrics.json");
                let metrics_json = metrics.to_summary_json();
                match serde_json::to_string_pretty(&metrics_json)
                    .map_err(|e| e.to_string())
                    .and_then(|json| std::fs::write(&metrics_path, json).map_err(|e| e.to_string()))
                {
                    Ok(()) => {
                        if !quiet_output {
                            println!(
                                "  📊 Escalation metrics written to: {}",
                                metrics_path.display()
                            );
                        }
                    }
                    Err(e) => {
                        if !quiet_output {
                            eprintln!("  ⚠️  Failed to write escalation metrics: {}", e);
                        }
                        infra_errors += 1;
                    }
                }
            }
            if !quiet_output {
                print_escalation_bundle_summary(&bundle);
            }
        }

        refresh_assurance_classification(
            &mut cert,
            AssuranceRefreshInputs {
                atom_refs: &atom_refs,
                module_env: &module_env,
                verification_cache: &verification_cache,
                error_cover_results: &error_cover_results,
                diagnostics: &diagnostics,
                failure_diagnostics: &failure_diagnostics,
                vacuity_check_enabled: verification_config.enable_vacuity_check,
            },
        );
        proof_cert::refresh_certificate_integrity(&mut cert);

        if generate_proof_cert {
            match proof_cert::save_certificate(&cert, &cert_path) {
                Ok(()) => {
                    if !quiet_output {
                        println!("  📜 Proof certificate written to: {}", cert_path.display());
                    }
                }
                Err(e) => {
                    if !quiet_output {
                        eprintln!("  ⚠️  Failed to write proof certificate: {}", e);
                    }
                    infra_errors += 1;
                }
            }
        }

        if emit_human_review_queue {
            let queue = proof_cert::generate_human_review_queue(&cert);
            let queue_path = verify_human_review_queue_path(output_dir, cert_output);
            match proof_cert::save_human_review_queue(&queue, &queue_path) {
                Ok(()) => {
                    if !quiet_output {
                        println!(
                            "  👥 Human review queue written to: {}",
                            queue_path.display()
                        );
                    }
                }
                Err(e) => {
                    if !quiet_output {
                        eprintln!("  ⚠️  Failed to write human review queue: {}", e);
                    }
                    infra_errors += 1;
                }
            }
        }

        // Task 1-B: When `--proof-cert` is active, surface atoms whose Z3
        // check returned `unknown` so the user knows which lemmas might
        // benefit from being discharged externally (e.g. via mumei-lean).
        if !quiet_output {
            let unknown_count = cert
                .atoms
                .iter()
                .filter(|a| a.z3_check_result == "unknown" && !a.cover_solver_unknown)
                .count();
            if unknown_count > 0 {
                println!(
                    "ℹ️  {} atom(s) returned 'unknown' from Z3. Consider running mumei-lean to discharge them.",
                    unknown_count
                );
            }
        }
    }

    if let Some(sarif) = sarif {
        sarif
            .borrow_mut()
            .remove_lean_verified(sarif_result_start, &lean_verified_atoms);
    }

    if let Some(cross_spec_result) = proof_graph_cross_spec {
        let mut statuses = proof_graph_statuses(
            &cert_results,
            &diagnostics,
            &failure_diagnostics,
            &lean_verified_atoms,
        );
        let backfilled = proof_graph::backfill_verification_status_from_sibling_certificates(
            &module_env,
            &cross_spec_result,
            allow_lean_verified,
            &mut statuses,
        );
        if backfilled > 0 && !quiet_output {
            println!(
                "  🕸️  {} imported atom(s) took verification_status from a fresh sibling certificate",
                backfilled
            );
        }
        if let Err(err) = save_proof_graph_report(
            &module_env,
            &cross_spec_result,
            &statuses,
            output_dir,
            !quiet_output,
        ) {
            eprintln!("  ⚠️  Failed to write proof graph: {}", err);
            infra_errors += 1;
        }
    }

    let structured_feedbacks: Vec<_> = structured_feedbacks
        .into_iter()
        .map(|feedback| feedback.finalize(&lean_verified_atoms))
        .collect();
    if emit_structured_feedback {
        let payload = structured_feedback_payload(
            &structured_feedbacks,
            &diagnostics,
            verified,
            failed,
            unverifiable,
            skipped,
            escalated,
        );
        match serde_json::to_string_pretty(&payload) {
            Ok(serialized) => {
                if let Some(output) = cert_output {
                    if let Err(err) = std::fs::write(output, &serialized) {
                        eprintln!("❌ Failed to write structured feedback: {err}");
                        infra_errors += 1;
                    } else if !quiet_output {
                        println!("  🧾 Structured feedback written to: {output}");
                    }
                } else {
                    println!("{serialized}");
                }
            }
            Err(err) => {
                eprintln!("❌ Failed to serialize structured feedback: {err}");
                infra_errors += 1;
            }
        }
    }

    if emit_loss_vector {
        let definite_failed = failed.saturating_sub(solver_inconclusive);
        let payload = loss_vector_payload(
            &loss_vectors,
            definite_failed,
            unverifiable + solver_inconclusive,
            !session_analysis_skips.is_empty(),
        );
        match serde_json::to_string_pretty(&payload) {
            Ok(serialized) => {
                if let Some(output) = cert_output {
                    if let Err(err) = std::fs::write(output, &serialized) {
                        eprintln!("❌ Failed to write loss vector: {err}");
                        infra_errors += 1;
                    } else if !quiet_output {
                        println!("  🧭 Loss vector written to: {output}");
                    }
                } else {
                    println!("{serialized}");
                }
            }
            Err(err) => {
                eprintln!("❌ Failed to serialize loss vector: {err}");
                infra_errors += 1;
            }
        }
    }

    // Proposal B: --json outputs report.json content to stdout
    // Candidates promoted from a Z3 `unsat` (outside the decidable fragment,
    // or a contract-trusted import) already carry a verdict; only candidates
    // Z3 left inconclusive and Lean did not discharge are still open.
    let open_escalations = cert_results
        .iter()
        .filter(|(name, (z3_result, status))| {
            matches!(status.as_str(), "escalation_candidate" | "unknown")
                && is_solver_inconclusive(z3_result)
                && !lean_verified_atoms.iter().any(|a| a == *name)
        })
        .count();
    let incomplete_module_checks = open_escalations > 0 || !session_analysis_skips.is_empty();
    let mut outcome = VerifyOutcome::from_counts(
        failed,
        solver_inconclusive,
        unverifiable,
        incomplete_module_checks,
        infra_errors,
    );
    if outcome == VerifyOutcome::Inconclusive
        && failure_diagnostics
            .iter()
            .any(|d| d.code == "unproven_prelude")
    {
        outcome = VerifyOutcome::InputError;
    }
    if write_sarif {
        if let Some(sarif) = sarif {
            let path = output_dir.join("report.sarif");
            let write_result = std::fs::create_dir_all(output_dir).and_then(|()| {
                let document = sarif.borrow().document(outcome);
                serde_json::to_vec_pretty(&document)
                    .map_err(std::io::Error::other)
                    .and_then(|contents| std::fs::write(&path, contents))
            });
            match write_result {
                Ok(()) => {
                    sarif.borrow_mut().written = true;
                    if !quiet_output {
                        println!("  SARIF log written to: {}", path.display());
                    }
                }
                Err(error) => {
                    eprintln!("Failed to write SARIF log '{}': {error}", path.display());
                    infra_errors += 1;
                    outcome = VerifyOutcome::from_counts(
                        failed,
                        solver_inconclusive,
                        unverifiable,
                        incomplete_module_checks,
                        infra_errors,
                    );
                }
            }
        }
    }
    // Phase A execution log (issue #1556): append one chain entry per
    // completed verification pass, before the output branches diverge into
    // early returns. Best-effort substrate — a log write failure must never
    // fail or alter verification, so errors surface as a stderr note only.
    // Input-error early exits do not reach this point (documented v1
    // limitation).
    if !disable_execution_log {
        record_execution_log(
            execution_log_input_digest.as_deref(),
            outcome,
            OutcomeCounts {
                verified,
                failed,
                unverifiable,
                skipped,
                escalated,
            },
        );
    }
    if json_output {
        let query_cache_metrics = (verifier_resource_limit.is_none()
            && verification::query_cache::enabled())
        .then(|| {
            let stats = verification::query_cache::stats();
            serde_json::json!({
                "hits": stats.hits,
                "misses": stats.misses,
                "stores": stats.stores,
                "bypassed": stats.bypassed,
            })
        });
        let resource_summary = verifier_resource_limit.map(|limit| {
            let checks: std::collections::BTreeMap<_, _> = runtime_observations
                .iter()
                .filter_map(|(atom, observation)| {
                    observation.verifier_resource.map(|report| (atom, report))
                })
                .chain(
                    law_resource_observations
                        .iter()
                        .map(|(name, report)| (name, *report)),
                )
                .collect();
            let mut summary = json!({
                "limit": limit,
                "unknown_retry_fired": checks.values().any(|report| report.unknown_retry_fired),
                "exhausted": checks.values().any(|report| report.exhausted),
                "checks": checks,
            });
            if let Some(resource) = certificate_spec_resource {
                summary["certificate_spec_validation"] = json!(resource);
            }
            summary
        });
        let report_path = atom_report_dir.join("report.json");
        // report.json only reflects the last atom. Keep the legacy JSON shape
        // for other homogeneous statuses, even if the normalized classes differ.
        let mixed_results = (failed > 0 || unverifiable > 0) && (verified > 0 || skipped > 0)
            || (failed > 0 && unverifiable > 0);
        let multiple_inconclusive_atoms =
            outcome == VerifyOutcome::Inconclusive && failed + unverifiable > 1;
        let run_status = match outcome {
            VerifyOutcome::Inconclusive if failed == 0 && unverifiable > 0 => "unverifiable",
            other => other.json_status(),
        };
        let skipped_clauses = skipped_clause_details.len();
        // report.json describes a single atom's own result; it cannot express an
        // outcome decided elsewhere (open Lean candidates, infrastructure errors),
        // so those runs always report the aggregate summary instead.
        let outcome_beyond_atom_results = infra_errors > 0
            || !session_analysis_skips.is_empty()
            || outcome == VerifyOutcome::InputError
            || failure_diagnostics
                .iter()
                .any(|d| matches!(d.code.as_str(), "unproven_import" | "unproven_prelude"))
            || (outcome == VerifyOutcome::Inconclusive && failed == 0 && unverifiable == 0);
        // `diagnostics` carries advisory warnings; failure diagnostics carry the
        // reason each atom was rejected. Both surface under `diagnostics`, while
        // `warnings` stays advisory-only.
        let merged_diagnostics: Vec<&verification::Diagnostic> = diagnostics
            .iter()
            .chain(failure_diagnostics.iter())
            .collect();
        let report_content = (!mixed_results
            && !multiple_inconclusive_atoms
            && !outcome_beyond_atom_results
            && report_path.exists())
        .then(|| std::fs::read_to_string(&report_path));
        let report = report_content
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .and_then(|content| serde_json::from_str::<serde_json::Value>(content).ok());
        let report_conflicts_with_outcome = report.as_ref().is_some_and(|report| {
            (outcome == VerifyOutcome::Rejected || is_postcondition_refutation_report(report))
                && report["atom"].as_str().is_some_and(|name| {
                    cert_results
                        .get(name)
                        .is_some_and(|(z3_result, _)| is_solver_inconclusive(z3_result))
                        || law_resource_observations
                            .get(name)
                            .is_some_and(|report| report.exhausted)
                })
        });
        if report_content.is_none() || report_conflicts_with_outcome {
            let mut payload = serde_json::json!({
                "status": run_status,
                "z3_version": verification::linked_z3_version_string(),
                "verified": verified,
                "failed": failed,
                "unverifiable": unverifiable,
                "skipped": skipped,
                "skipped_clauses": skipped_clauses,
                "escalation_candidates": escalated,
                "infra_errors": infra_errors,
                "exit_code": outcome.exit_code(),
                "diagnostics": &merged_diagnostics,
                "warnings": &diagnostics,
                "inferred_invariants": &inferred_invariants,
                "outcome_class": outcome.feedback_class(&structured_feedbacks),
                "trust_boundaries": trust_boundaries_json(&items),
            });
            if !session_analysis_skips.is_empty() {
                payload["session_analysis_skips"] = serde_json::json!(session_analysis_skips);
            }
            if let [feedback] = structured_feedbacks.as_slice() {
                if let Some(reason) = &feedback.raw_reason {
                    payload["raw_reason"] = serde_json::json!(reason);
                }
            }
            if !structured_feedbacks.is_empty() {
                payload["structured_feedback"] = serde_json::json!(&structured_feedbacks);
            }
            if let Some(metrics) = &query_cache_metrics {
                payload["query_cache"] = metrics.clone();
            }
            if let Some(resource) = &resource_summary {
                payload["verifier_resource"] = resource.clone();
            }
            if let Some(failure_type) =
                common_failed_diagnostic_field(&failure_diagnostics, outcome, |diagnostic| {
                    diagnostic.failure_type.as_deref()
                })
            {
                payload["failure_type"] = serde_json::json!(failure_type);
            }
            if outcome == VerifyOutcome::Rejected {
                if let Some(violation_type) =
                    common_failed_diagnostic_field(&failure_diagnostics, outcome, |diagnostic| {
                        diagnostic.violation_type.as_deref()
                    })
                {
                    payload["violation_type"] = serde_json::json!(violation_type);
                }
            }
            if skipped_clauses > 0 {
                payload["partial"] = serde_json::json!(true);
                payload["skipped_clause_details"] = serde_json::json!(skipped_clause_details);
            }
            if let Some(ref metrics) = lean_escalation_metrics_json {
                payload["lean_escalation_metrics"] = metrics.clone();
            }
            if !loop_suggestions.is_empty() {
                payload["cegis_suggestions"] = serde_json::Value::Array(loop_suggestions.clone());
            }
            match serde_json::to_string_pretty(&payload) {
                Ok(json) => println!("{json}"),
                Err(_) => println!(
                    "{{\"status\":\"{}\",\"verified\":{},\"failed\":{},\"unverifiable\":{},\"skipped\":{},\"skipped_clauses\":{},\"escalation_candidates\":{}}}",
                    run_status, verified, failed, unverifiable, skipped, skipped_clauses, escalated
                ),
            }
        } else {
            match report_content {
                Some(Ok(content)) => match report {
                    Some(mut payload) => {
                        if let Some(notes) = payload["diagnostics"].as_array_mut() {
                            notes.retain(|note| {
                                !note.as_str().is_some_and(|message| {
                                    diagnostics.iter().any(|diagnostic| {
                                        diagnostic.code == "trusted_cover_not_checked"
                                            && diagnostic.message == message
                                    })
                                })
                            });
                        }
                        let mut payload = enrich_verify_json_payload(
                            payload,
                            &merged_diagnostics,
                            &diagnostics,
                            &loop_suggestions,
                        );
                        if payload.get("outcome_class").is_none() {
                            StructuredFeedback::from_report(&payload).attach_outcome(&mut payload);
                        }
                        if outcome != VerifyOutcome::Verified {
                            payload["status"] = serde_json::json!(run_status);
                        }
                        if outcome == VerifyOutcome::Inconclusive {
                            if let Some(report) = payload.as_object_mut() {
                                if !report
                                    .get("failure_type")
                                    .and_then(serde_json::Value::as_str)
                                    .is_some_and(is_inconclusive_failure_type)
                                {
                                    report.remove("failure_type");
                                }
                                report.remove("violation_type");
                            }
                        }
                        if structured_feedbacks.first().is_some_and(|first| {
                            structured_feedbacks
                                .iter()
                                .any(|entry| entry.outcome_class != first.outcome_class)
                        }) {
                            payload["outcome_class"] =
                                serde_json::json!(outcome.feedback_class(&structured_feedbacks));
                            if let Some(report) = payload.as_object_mut() {
                                report.remove("raw_reason");
                            }
                            payload["atom_feedback"] = serde_json::json!(&structured_feedbacks);
                        }
                        payload["z3_version"] =
                            serde_json::json!(verification::linked_z3_version_string());
                        payload["skipped_clauses"] = serde_json::json!(skipped_clauses);
                        payload["exit_code"] = serde_json::json!(outcome.exit_code());
                        payload["trust_boundaries"] = trust_boundaries_json(&items);
                        let atom_name = payload["atom"].as_str().unwrap_or_default();
                        payload["inferred_invariants"] = serde_json::json!(inferred_invariants
                            .get(atom_name)
                            .cloned()
                            .unwrap_or_default());
                        if let Some(metrics) = &query_cache_metrics {
                            payload["query_cache"] = metrics.clone();
                        }
                        if let Some(resource) = &resource_summary {
                            payload["verifier_resource"] = resource.clone();
                        }
                        if skipped_clauses > 0 {
                            payload["partial"] = serde_json::json!(true);
                            payload["skipped_clause_details"] =
                                serde_json::json!(skipped_clause_details);
                        }
                        if let Some(ref metrics) = lean_escalation_metrics_json {
                            payload["lean_escalation_metrics"] = metrics.clone();
                        }
                        match serde_json::to_string_pretty(&payload) {
                            Ok(json) => println!("{json}"),
                            Err(_) => println!("{}", content),
                        }
                    }
                    None => println!("{}", content),
                },
                Some(Err(e)) => {
                    eprintln!("Failed to read report.json: {}", e);
                    return VerifyOutcome::InternalError;
                }
                None => unreachable!(),
            }
        }
        return outcome;
    } else if structured_feedback_stdout || loss_vector_stdout {
        return outcome;
    } else {
        let trusted = cert_results
            .values()
            .filter(|(_, status)| status == proof_cert::status::TRUSTED)
            .count();
        let unverified_declared = cert_results
            .keys()
            .filter(|name| {
                find_atom_trust_level(&items, name)
                    .is_some_and(|trust| *trust == parser::TrustLevel::Unverified)
            })
            .count();
        let verification_breakdown = if trusted + unverified_declared > 0 {
            " (trusted/unverified atoms are explicit trust boundaries, not caller-trusted deductive evidence)"
        } else {
            ""
        };
        println!();
        if failed > 0 {
            let inconclusive_note = if solver_inconclusive > 0 {
                format!(
                    " (including {solver_inconclusive} solver-inconclusive, not counterexample evidence)"
                )
            } else {
                String::new()
            };
            eprintln!(
                "❌ Verification: {} passed{}, {} failed{}, {} unverifiable, {} skipped (cached), {} Lean escalation candidate(s)",
                verified, verification_breakdown, failed, inconclusive_note, unverifiable, skipped, escalated
            );
        } else if unverifiable > 0 {
            eprintln!(
                "⚠️  Verification: {} passed{}, {} unverifiable, {} skipped (cached), {} Lean escalation candidate(s)",
                verified, verification_breakdown, unverifiable, skipped, escalated
            );
        } else if !session_analysis_skips.is_empty() {
            eprintln!(
                "⚠️  Verification inconclusive: {} cross-file session protocol(s) not checked (exit {})",
                session_analysis_skips.len(), EXIT_INCONCLUSIVE
            );
        } else if open_escalations > 0 {
            eprintln!(
                "⚠️  Verification inconclusive: {} passed{}, {} skipped (cached), {} of {} Lean escalation candidate(s) still open (exit {})",
                verified, verification_breakdown, skipped, open_escalations, escalated, EXIT_INCONCLUSIVE
            );
        } else if skipped > 0 {
            println!(
                "✅ Verification passed: {} item(s) verified within the declared scope{}, {} skipped (unchanged), {} Lean escalation candidate(s) ⚡",
                verified, verification_breakdown, skipped, escalated
            );
        } else {
            println!(
                "✅ Verification passed: {} item(s) verified within the declared scope{}, {} Lean escalation candidate(s)",
                verified, verification_breakdown, escalated
            );
        }
        let imported_reuse = verification_reuse
            .values()
            .filter(|reuse| **reuse == proof_cert::VerificationReuse::Import)
            .count();
        for line in verify_human::final_scope_lines(
            output_dir,
            verify_human::BoundaryCounts {
                trusted,
                unverified_declared,
                imported_reuse,
                skipped_cached: skipped,
                unverifiable,
                solver_inconclusive,
                skipped_clauses: skipped_clause_details.len(),
                clause_mode_overrides: count_clause_mode_overrides(&items),
                session_skips: session_analysis_skips.len(),
                open_escalations,
            },
            outcome == VerifyOutcome::Verified,
        ) {
            println!("{line}");
        }
        if infra_errors > 0 {
            eprintln!(
                "  internal error: {} artifact/bridge step(s) could not be completed (exit {})",
                infra_errors, EXIT_INTERNAL_ERROR
            );
        }
    }
    outcome
}

/// Append one entry to the local append-only execution log. See
/// `mumei_core::execution_log` for the chain semantics and the witnessless
/// limit. Never fails the caller.
struct OutcomeCounts {
    verified: usize,
    failed: usize,
    unverifiable: usize,
    skipped: usize,
    escalated: usize,
}

fn record_execution_log(input_digest: Option<&str>, outcome: VerifyOutcome, counts: OutcomeCounts) {
    use mumei_core::execution_log as xlog;
    let Some(input_digest) = input_digest else {
        return;
    };
    let verdict_digest = xlog::verdict_digest_of(
        outcome.exit_code(),
        counts.verified,
        counts.failed,
        counts.unverifiable,
        counts.skipped,
        counts.escalated,
    );
    let declared_at = xlog::rfc3339_now();
    // The log lives in the working directory's `.mumei/` regardless of where
    // the source file sits: executions are ordered per project, and the
    // `execution-log verify-chain` default must see them.
    if let Err(error) =
        xlog::append_execution(Path::new("."), input_digest, &verdict_digest, &declared_at)
    {
        eprintln!("  note: execution log append failed (verification unaffected): {error}");
    }
}

pub(crate) fn proof_certificate_path(input: &str, output: Option<&str>) -> std::path::PathBuf {
    if let Some(output) = output {
        std::path::PathBuf::from(output)
    } else {
        // Default: `<input>.proof.json` beside the source file, the
        // same convention the LSP uses when it reads certificates.
        Path::new(input).with_extension("proof.json")
    }
}

pub(crate) fn save_decidable_fragment_metrics(
    module_env: &verification::ModuleEnv,
    metrics_path: &Path,
    print_path: bool,
) -> Result<(), String> {
    let config = verification::VerificationConfig {
        collect_decidable_fragment_metrics: true,
        ..verification::VerificationConfig::default()
    };
    let module_report = verification::verify_module(module_env, &config)
        .map_err(|err| format!("decidable-fragment metrics failed: {err}"))?;
    let metrics = module_report
        .decidable_fragment
        .ok_or_else(|| "decidable-fragment metrics were not collected".to_string())?;
    if let Some(parent) = metrics_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create metrics directory: {err}"))?;
    }
    let payload = serde_json::to_string_pretty(&metrics)
        .map_err(|err| format!("failed to serialize decidable-fragment metrics: {err}"))?;
    std::fs::write(metrics_path, payload)
        .map_err(|err| format!("failed to write {}: {err}", metrics_path.display()))?;
    if print_path {
        println!(
            "  📊 Decidable-fragment metrics written to: {}",
            metrics_path.display()
        );
    }
    Ok(())
}

fn loss_vector_payload(
    loss_vectors: &[serde_json::Value],
    failed: usize,
    unverifiable: usize,
    session_analysis_skipped: bool,
) -> serde_json::Value {
    if let Some(first) = loss_vectors.first() {
        first.clone()
    } else if failed > 0 {
        serde_json::json!({
            "status": "verification_failed",
            "error_type": null,
            "location": null,
            "reconstruction_loss": null,
            "feedback_instruction": "Verification failed before a counterexample loss vector could be produced."
        })
    } else if unverifiable > 0 || session_analysis_skipped {
        serde_json::json!({
            "status": "verification_unverifiable",
            "error_type": null,
            "location": null,
            "reconstruction_loss": null,
            "feedback_instruction": if session_analysis_skipped {
                "Verification was inconclusive because cross-file session analysis exceeded its limits."
            } else {
                "Verification was unverifiable before a counterexample loss vector could be produced."
            }
        })
    } else {
        serde_json::json!({
            "status": "verification_passed",
            "error_type": null,
            "location": null,
            "reconstruction_loss": null,
            "feedback_instruction": "Verification passed; no fix is required."
        })
    }
}

pub(crate) fn save_reconstruction_losses(
    losses: &std::collections::HashMap<String, ReconstructionLoss>,
    output_path: &Path,
    print_path: bool,
) -> Result<(), String> {
    let mut atoms: Vec<&String> = losses.keys().collect();
    atoms.sort();
    let entries: Vec<serde_json::Value> = atoms
        .into_iter()
        .filter_map(|atom| {
            losses.get(atom).map(|loss| {
                serde_json::json!({
                    "atom": atom,
                    "violated_property": loss.violated_property,
                    "counter_example": loss.counter_example,
                    "loss_set_size": loss.loss_set_size,
                    "is_zero_loss": loss.is_zero_loss,
                    "loss_vector": loss.loss_vector,
                })
            })
        })
        .collect();
    let payload = serde_json::json!({
        "version": "1.0",
        "reconstruction_loss_count": entries.len(),
        "reconstruction_losses": entries,
    });
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create reconstruction-loss directory: {err}"))?;
    }
    let json = serde_json::to_string_pretty(&payload)
        .map_err(|err| format!("failed to serialize reconstruction loss: {err}"))?;
    std::fs::write(output_path, json)
        .map_err(|err| format!("failed to write {}: {err}", output_path.display()))?;
    if print_path {
        println!(
            "  🧭 Reconstruction loss written to: {} ({} atom(s))",
            output_path.display(),
            entries.len()
        );
    }
    Ok(())
}

/// Per-atom statuses for the proof graph.
///
/// `cert_results` only holds atoms that reached the solver, so an atom rejected
/// earlier (an untyped array access under `--strict-array-types`, say) would
/// otherwise carry no status and be painted as proven. Every error diagnostic
/// therefore contributes a `failed` status, and atoms the Lean bridge discharged
/// are promoted to `verified`.
fn proof_graph_statuses(
    cert_results: &std::collections::HashMap<String, (String, String)>,
    diagnostics: &[verification::Diagnostic],
    failure_diagnostics: &[verification::Diagnostic],
    lean_verified_atoms: &[String],
) -> std::collections::BTreeMap<String, String> {
    let mut statuses: std::collections::BTreeMap<String, String> = cert_results
        .iter()
        .map(|(name, (_z3, status))| (name.clone(), status.clone()))
        .collect();
    for diagnostic in diagnostics.iter().chain(failure_diagnostics.iter()) {
        if diagnostic.severity == "error" && !diagnostic.atom.is_empty() {
            statuses.insert(diagnostic.atom.clone(), "failed".to_string());
        }
    }
    for atom_name in lean_verified_atoms {
        statuses.insert(atom_name.clone(), "verified".to_string());
    }
    statuses
}

/// Fold the cross-spec graph, atom contracts, trust boundaries and session
/// violations into `proof_graph.json` for the interactive viewer (P26).
pub(crate) fn save_proof_graph_report(
    module_env: &verification::ModuleEnv,
    cross_spec: &cross_spec::CrossSpecResult,
    verification_status: &std::collections::BTreeMap<String, String>,
    output_dir: &Path,
    print_path: bool,
) -> Result<proof_graph::ProofGraph, String> {
    let graph = proof_graph::build_proof_graph(module_env, cross_spec, verification_status);
    std::fs::create_dir_all(output_dir)
        .map_err(|err| format!("failed to create report directory: {err}"))?;
    let path = output_dir.join("proof_graph.json");
    let payload = serde_json::to_string_pretty(&graph)
        .map_err(|err| format!("failed to serialize proof graph: {err}"))?;
    std::fs::write(&path, payload)
        .map_err(|err| format!("failed to write {}: {err}", path.display()))?;
    if print_path {
        println!(
            "  🕸️  Proof graph written to: {} ({} node(s), {} edge(s))",
            path.display(),
            graph.summary.node_count,
            graph.summary.edge_count
        );
    }
    Ok(graph)
}

pub(crate) fn save_cross_spec_report(
    module_env: &verification::ModuleEnv,
    output_dir: &Path,
    print_path: bool,
) -> Result<cross_spec::CrossSpecResult, String> {
    let config = verification::VerificationConfig {
        enable_cross_spec_verification: true,
        ..verification::VerificationConfig::default()
    };
    let module_report = verification::verify_module(module_env, &config)
        .map_err(|err| format!("cross-spec verification failed: {err}"))?;
    let cross_spec_result = module_report
        .cross_spec
        .ok_or_else(|| "cross-spec verification was not enabled".to_string())?;
    std::fs::create_dir_all(output_dir)
        .map_err(|err| format!("failed to create report directory: {err}"))?;
    let cross_spec_path = output_dir.join("cross_spec.json");
    let payload = serde_json::to_string_pretty(&cross_spec_result)
        .map_err(|err| format!("failed to serialize cross-spec report: {err}"))?;
    std::fs::write(&cross_spec_path, payload)
        .map_err(|err| format!("failed to write {}: {err}", cross_spec_path.display()))?;
    if print_path {
        println!(
            "  🔗 Cross-spec report written to: {}",
            cross_spec_path.display()
        );
    }
    Ok(cross_spec_result)
}

// =============================================================================
// mumei init — generate project template
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_boundaries_count_unique_dropped_conjuncts_only() {
        let items = parser::parse_module(
            r#"
atom mixed(x: i64) -> i64
    requires: x != 0;
    requires assume: x != 0;
    requires assume: x > 0 && x < 10;
    requires assume: x > 0;
    ensures check: result == x;
    body: x;
"#,
        );
        let boundaries = trust_boundaries_json(&items);
        assert_eq!(
            boundaries["counts"],
            json!({
                "unverified_declared": 0,
                "trusted_atoms": 0,
                "clause_mode_overrides": 3,
                "assumed_requires": 2,
                "checked_requires": 0,
                "assumed_ensures": 0,
                "checked_ensures": 1,
            })
        );
        let clauses = boundaries["atoms"][0]["clause_boundaries"]
            .as_array()
            .unwrap();
        assert_eq!(
            clauses
                .iter()
                .map(|clause| &clause["clause"])
                .collect::<Vec<_>>(),
            [&json!("x > 0"), &json!("x < 10"), &json!("result == x")]
        );
    }

    #[test]
    fn atom_skip_report_survives_coarse_mtime() {
        use std::time::{Duration, UNIX_EPOCH};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let started_at = UNIX_EPOCH + Duration::from_millis(1_700_000_000_500);
        let file = std::fs::File::create(&path).unwrap();
        let details = serde_json::json!([{
            "atom": "demo",
            "message": "Skipped unsupported Z3 clause: requires clause 'no_such_fn(x)': Unknown function: no_such_fn"
        }]);
        serde_json::to_writer(
            &file,
            &serde_json::json!({"atom": "demo", "skipped_clause_details": details}),
        )
        .unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
        assert!(file.metadata().unwrap().modified().unwrap() < started_at);
        let report = read_atom_report(dir.path(), "demo")
            .expect("a report from this atom must be read even if mtime rounds down");
        assert_eq!(report["skipped_clause_details"], details);
    }

    #[test]
    fn verify_profile_resolution_accepts_cli_profile() {
        assert_eq!(
            resolve_verify_profile(Some("strict"), None),
            Ok(Some((VerifyProfile::Strict, ProfileSource::Cli)))
        );
    }

    #[test]
    fn verify_profile_resolution_accepts_manifest_profile() {
        assert_eq!(
            resolve_verify_profile(None, Some((Path::new("/project/mumei.toml"), "audit"))),
            Ok(Some((VerifyProfile::Audit, ProfileSource::Manifest)))
        );
    }

    #[test]
    fn cli_strict_profile_overrides_manifest_audit() {
        assert_eq!(
            resolve_verify_profile(
                Some("strict"),
                Some((Path::new("/project/mumei.toml"), "audit"))
            ),
            Ok(Some((VerifyProfile::Strict, ProfileSource::Cli)))
        );
    }

    #[test]
    fn cli_audit_profile_overrides_manifest_strict() {
        assert_eq!(
            resolve_verify_profile(
                Some("audit"),
                Some((Path::new("/project/mumei.toml"), "strict"))
            ),
            Ok(Some((VerifyProfile::Audit, ProfileSource::Cli)))
        );
    }

    #[test]
    fn verify_profile_resolution_returns_none_when_unset() {
        assert_eq!(resolve_verify_profile(None, None), Ok(None));
    }

    #[test]
    fn invalid_manifest_profile_error_names_path_value_and_choices() {
        let error =
            resolve_verify_profile(None, Some((Path::new("/project/mumei.toml"), "relaxed")))
                .expect_err("invalid manifest profile");

        assert!(error.contains("/project/mumei.toml"));
        assert!(error.contains("relaxed"));
        assert!(error.contains("strict, audit"));
    }

    #[test]
    fn strict_profile_applies_only_strict_flags() {
        let mut flags = ProfileFlags::default();

        VerifyProfile::Strict.apply(&mut flags);

        assert_eq!(
            flags,
            ProfileFlags {
                strict_imports: true,
                strict_array_types: true,
                warn_fragment: true,
                warn_untyped_arrays: false,
                enable_vacuity_check: false,
                detect_loops: false,
            }
        );
    }

    #[test]
    fn audit_profile_applies_all_audit_flags() {
        let mut flags = ProfileFlags::default();

        VerifyProfile::Audit.apply(&mut flags);

        assert_eq!(
            flags,
            ProfileFlags {
                strict_imports: true,
                strict_array_types: true,
                warn_fragment: true,
                warn_untyped_arrays: true,
                enable_vacuity_check: true,
                detect_loops: true,
            }
        );
    }

    #[test]
    fn profile_enabled_flags_match_every_flag_apply_enables() {
        for profile in [VerifyProfile::Strict, VerifyProfile::Audit] {
            let mut flags = ProfileFlags::default();
            profile.apply(&mut flags);
            let enabled = [
                ("--strict-imports", flags.strict_imports),
                ("--strict-array-types", flags.strict_array_types),
                ("--warn-fragment", flags.warn_fragment),
                ("--warn-untyped-arrays", flags.warn_untyped_arrays),
                ("--enable-vacuity-check", flags.enable_vacuity_check),
                ("--detect-loops", flags.detect_loops),
            ]
            .into_iter()
            .filter_map(|(name, enabled)| enabled.then_some(name))
            .collect::<Vec<_>>();

            assert_eq!(enabled, profile.enabled_flags());
        }
    }

    #[test]
    fn strict_profile_does_not_turn_off_explicit_flags() {
        let mut flags = ProfileFlags {
            warn_untyped_arrays: true,
            enable_vacuity_check: true,
            detect_loops: true,
            ..ProfileFlags::default()
        };

        VerifyProfile::Strict.apply(&mut flags);

        assert!(flags.warn_untyped_arrays);
        assert!(flags.enable_vacuity_check);
        assert!(flags.detect_loops);
    }

    fn atom_item(span_file: &str, source_file: Option<&str>) -> Item {
        atom_named_item("shared", span_file, source_file)
    }

    fn atom_named_item(name: &str, span_file: &str, source_file: Option<&str>) -> Item {
        let source =
            format!("atom {name}() -> i64\nrequires: true;\nensures: result == 0;\nbody: 0;\n");
        let mut atom = parser::parse_module(&source)
            .into_iter()
            .find_map(|item| match item {
                Item::Atom(atom) => Some(atom),
                _ => None,
            })
            .expect("parse test atom");
        atom.span.file = span_file.to_string();
        if let Some(source_file) = source_file {
            atom.spec_metadata
                .insert("source_file".to_string(), source_file.to_string());
        }
        Item::Atom(atom)
    }

    fn impl_block_item(span_file: &str) -> Item {
        let mut impl_block = parser::parse_module(
            r#"
impl S {
    atom m() -> i64
        requires: true;
        ensures: result == 0;
        body: 0;
}
"#,
        )
        .into_iter()
        .find_map(|item| match item {
            Item::ImplBlock(impl_block) => Some(impl_block),
            _ => None,
        })
        .expect("parse test impl block");
        impl_block.methods[0].span.file = span_file.to_string();
        Item::ImplBlock(impl_block)
    }

    #[test]
    fn session_caller_span_requires_matching_source_file() {
        let items = vec![
            atom_item("span-a.mm", Some("source-a.mm")),
            atom_item("span-b.mm", None),
        ];

        assert_eq!(
            find_session_caller_span(&items, "shared", "source-a.mm")
                .map(|span| span.file.as_str()),
            Some("span-a.mm")
        );
        assert_eq!(
            find_session_caller_span(&items, "shared", "span-b.mm").map(|span| span.file.as_str()),
            Some("span-b.mm")
        );
        assert!(find_session_caller_span(&items, "shared", "missing.mm").is_none());

        let impl_items = vec![
            impl_block_item("impl.mm"),
            atom_named_item("m", "plain.mm", None),
        ];
        assert_eq!(
            find_session_caller_span(&impl_items, "S::m", "impl.mm").map(|span| span.file.as_str()),
            Some("impl.mm")
        );
        assert!(find_session_caller_span(&impl_items, "S::m", "other.mm").is_none());

        let plain_atom = [atom_named_item("m", "plain.mm", None)];
        assert!(find_session_caller_span(&plain_atom, "S::m", "plain.mm").is_none());
    }

    fn test_certificate(name: &str) -> proof_cert::ProofCertificate {
        let atom = serde_json::from_value(serde_json::json!({
            "name": name,
            "z3_check_result": "unknown",
            "content_hash": "content-hash",
            "status": "unverified"
        }))
        .expect("deserialize minimal atom certificate");
        proof_cert::ProofCertificate {
            version: "1.1".to_string(),
            timestamp: "2025-01-01T00:00:00Z".to_string(),
            mumei_version: String::new(),
            z3_version: String::new(),
            file: "test.mm".to_string(),
            atoms: vec![atom],
            reconstruction_loss: None,
            self_correction_summary: None,
            package_name: None,
            package_version: None,
            certificate_hash: String::new(),
            all_verified: false,
            harness_contract: None,
            intent_fidelity: None,
            artifact_paths: None,
            budget_policy_fingerprint: None,
            verifier_policy_version: 0,
            core_build_identity: None,
            std_tree_digest: None,
            runtime_effective_configuration: None,
        }
    }

    fn test_bundle(
        name: &str,
        axiom_audit: Option<&str>,
        kernel_axioms: Option<Vec<&str>>,
    ) -> proof_cert::EscalationBundle {
        let metadata = proof_cert::LeanResultMetadata {
            status: "lean_verified".to_string(),
            theorem_name: "Test.atom".to_string(),
            translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
            bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
            axiom_audit: axiom_audit.map(str::to_string),
            kernel_axioms: kernel_axioms
                .map(|axioms| axioms.into_iter().map(str::to_string).collect()),
            ..proof_cert::LeanResultMetadata::default()
        };
        proof_cert::EscalationBundle {
            version: "1.0".to_string(),
            bundle_schema_version: proof_cert::ESCALATION_BUNDLE_SCHEMA_VERSION,
            timestamp: "2025-01-01T00:00:00Z".to_string(),
            file: "test.mm".to_string(),
            mumei_version: String::new(),
            package_name: None,
            package_version: None,
            summary: proof_cert::EscalationBundleSummary::default(),
            candidates: vec![proof_cert::EscalationCandidate {
                name: name.to_string(),
                z3_check_result: "lean_verified".to_string(),
                z3_result_class: "unknown".to_string(),
                status: "lean_verified".to_string(),
                content_hash: "content-hash".to_string(),
                proof_hash: "proof-hash".to_string(),
                dependencies: Vec::new(),
                effects: Vec::new(),
                requires: "true".to_string(),
                ensures: "result >= 0".to_string(),
                body_expr: "0".to_string(),
                body_summary: "0".to_string(),
                encoding: proof_cert::ProofEncoding::Int,
                evidence_generation: None,
                escalation_reason: proof_cert::EscalationReason::NonlinearArithmetic,
                logic_fragment_tag: None,
                logic_fragment_tags: Vec::new(),
                translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
                binder_mapping: Default::default(),
                bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
                manual_lemma_reason: None,
                translator_ir: verification::TranslatorIRMetadata::default(),
                lean_metadata: None,
                lean_result_metadata: Some(metadata),
                obligation_kind: "postcondition".to_string(),
                escalation_evidence: Default::default(),
            }],
        }
    }

    #[test]
    fn promotes_candidates_with_a_passed_kernel_axiom_audit() {
        let mut cert = test_certificate("atom");
        let bundle = test_bundle(
            "atom",
            Some("passed"),
            Some(vec!["propext", "Classical.choice", "Quot.sound"]),
        );

        let stats = apply_escalation_cert_to_proof_certificate(
            mumei_core::escalation::escalation_backend("lean").expect("lean backend registered"),
            &mut cert,
            &bundle,
        );

        assert_eq!(cert.atoms[0].z3_check_result, "lean_verified");
        assert_eq!(stats.lean_verified, 1);
        assert!(stats.axiom_rejected_atoms.is_empty());
        for (name, class) in [
            ("atom", OutcomeClass::Passed),
            ("other", OutcomeClass::UnsupportedFragment),
        ] {
            let feedback = VerifyFeedback::FiniteField {
                name: name.to_string(),
                location: None,
            }
            .finalize(&stats.lean_verified_atoms);
            assert_eq!(feedback.outcome_class, class);
            assert_eq!(
                feedback.status == "verification_passed",
                class == OutcomeClass::Passed
            );
        }
    }

    #[test]
    fn rejects_candidates_with_disallowed_kernel_axioms() {
        let mut cert = test_certificate("atom");
        let bundle = test_bundle("atom", Some("passed"), Some(vec!["sorryAx"]));

        let stats = apply_escalation_cert_to_proof_certificate(
            mumei_core::escalation::escalation_backend("lean").expect("lean backend registered"),
            &mut cert,
            &bundle,
        );

        assert_eq!(cert.atoms[0].z3_check_result, "unknown");
        assert_eq!(cert.atoms[0].status, "unverified");
        assert_eq!(stats.lean_verified, 0);
        assert_eq!(stats.newly_proven, 0);
        assert!(stats.lean_verified_atoms.is_empty());
        assert_eq!(
            stats.axiom_rejected_atoms,
            vec![("atom".to_string(), Some(vec!["sorryAx".to_string()]))]
        );
        assert_eq!(
            cert.atoms[0]
                .lean_result_metadata
                .as_ref()
                .and_then(|metadata| metadata.kernel_axioms.as_ref()),
            Some(&vec!["sorryAx".to_string()])
        );
    }

    #[test]
    fn records_axiom_audit_errors_without_promoting_candidates() {
        let mut cert = test_certificate("atom");
        let bundle = test_bundle("atom", Some("error"), None);

        let stats = apply_escalation_cert_to_proof_certificate(
            mumei_core::escalation::escalation_backend("lean").expect("lean backend registered"),
            &mut cert,
            &bundle,
        );

        assert_eq!(cert.atoms[0].z3_check_result, "unknown");
        assert_eq!(cert.atoms[0].status, "unverified");
        assert_eq!(stats.lean_verified, 0);
        assert_eq!(stats.newly_proven, 0);
        assert_eq!(stats.axiom_rejected_atoms, vec![("atom".to_string(), None)]);
    }

    #[test]
    fn promotes_legacy_candidates_without_audit_fields() {
        let mut cert = test_certificate("atom");
        let bundle = test_bundle("atom", None, None);

        let stats = apply_escalation_cert_to_proof_certificate(
            mumei_core::escalation::escalation_backend("lean").expect("lean backend registered"),
            &mut cert,
            &bundle,
        );

        assert_eq!(cert.atoms[0].z3_check_result, "lean_verified");
        assert_eq!(stats.lean_verified, 1);
        assert!(stats.axiom_rejected_atoms.is_empty());
    }

    #[test]
    fn private_staging_dir_is_new_and_owner_only() {
        let dir = create_private_staging_dir().expect("staging dir");
        assert!(dir.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
        // A second attempt over the same name must fail, not reuse it.
        assert!(std::fs::create_dir(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
